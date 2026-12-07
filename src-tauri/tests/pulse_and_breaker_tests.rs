mod common;

use std::sync::Arc;

use chrono::{Duration, Utc};
use common::make_account;
use quota_resets_desktop_lib::db::DbHandle;
use quota_resets_desktop_lib::engine::DesktopEngine;
use quota_resets_desktop_lib::engine_exec::sanitize_webhook_detail;
use quota_resets_desktop_lib::models::{ProviderId, PulseProviderState};
use quota_resets_desktop_lib::notify::send_webhook_with_opts;
use quota_resets_desktop_lib::pulse::{
    detect_newly_reset_providers, fetch_pulse_json_with_opts, parse_rss_to_pulse,
    sanitize_detail_url, validate_feed_url, PulseSyncOutcome,
};
use quota_resets_desktop_lib::scheduler::resolve_warmup_window_timestamps;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn pulse_http_304_etag_clear_ssrf_and_rss_guards_hold() {
    assert!(validate_feed_url("https://quota-resets.com/api/v1/pulse.json").is_ok());
    assert!(validate_feed_url("http://127.0.0.1:8080/feed").is_err());
    assert!(validate_feed_url("https://[::ffff:127.0.0.1]/pulse.json").is_err());
    assert!(validate_feed_url("https://[::ffff:169.254.169.254]/pulse.json").is_err());
    assert!(validate_feed_url("https://169.254.169.254/latest/meta-data/").is_err());
    assert!(validate_feed_url("https://10.0.0.1/internal").is_err());
    assert!(validate_feed_url("https://100.64.0.1/internal").is_err());
    assert!(validate_feed_url("https://198.18.0.1/bench").is_err());
    assert!(validate_feed_url("https://240.0.0.1/reserved").is_err());
    assert!(validate_feed_url("https://192.88.99.1/relay").is_err());
    assert!(validate_feed_url("https://[2002:7f00:1::1]/v6").is_err());
    assert!(validate_feed_url("https://[64:ff9b::7f00:1]/nat64").is_err());
    assert!(validate_feed_url("https://[100::1]/discard").is_err());
    assert!(validate_feed_url("https://localhost./pulse.json").is_err());
    assert!(validate_feed_url("https://rebind.attacker.example./webhook").is_err());
    assert!(validate_feed_url("https://sub.localhost/pulse.json").is_err());
    assert!(validate_feed_url("https://meta.internal./pulse.json").is_err());
    assert!(validate_feed_url("https://printer.home.arpa/pulse.json").is_err());
    assert!(validate_feed_url("file:///etc/passwd").is_err());
    assert_eq!(
        sanitize_detail_url("https://evil.example/phish", ProviderId::Claude),
        "https://quota-resets.com/providers/claude"
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        for i in 0..4 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0_u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("POST /webhook") {
                sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await.unwrap();
            } else if i == 3 {
                let body = r#"{"schemaVersion":1,"providers":[]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            } else if req.to_ascii_lowercase().contains("if-none-match: \"v1\"") {
                sock.write_all(b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\n\r\n").await.unwrap();
            } else {
                let body = r#"{"schemaVersion":1,"providers":[{"providerId":"claude","displayName":"Claude Code","latestResetId":"ev-1","latestResetAt":"2026-12-06T00:00:00Z","resetType":"regular","latestEventAt":"2026-12-06T00:00:00Z","latestEventKind":"reset","outageStatus":"operational","detailUrl":"https://evil.phish/steal"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"v1\"\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        }
    });

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{}/pulse.json", addr.port());
    let first = fetch_pulse_json_with_opts(&client, &url, None, true).await.unwrap();
    let PulseSyncOutcome::Updated { providers, etag } = first else {
        panic!("expected updated");
    };
    assert_eq!(etag.as_deref(), Some("\"v1\""));
    assert_eq!(providers[0].detail_url, "https://quota-resets.com/providers/claude");

    let second = fetch_pulse_json_with_opts(&client, &url, etag.as_deref(), true).await.unwrap();
    assert!(matches!(second, PulseSyncOutcome::NotModified { .. }));

    let webhook_url = format!("http://127.0.0.1:{}/webhook", addr.port());
    send_webhook_with_opts(&client, &webhook_url, "Title", "Body", true).await.unwrap();

    let fourth = fetch_pulse_json_with_opts(&client, &url, etag.as_deref(), true).await.unwrap();
    let PulseSyncOutcome::Updated { etag: cleared_etag, .. } = fourth else {
        panic!("expected updated on 4th fetch");
    };
    assert_eq!(cleared_etag, None);
    server_task.await.unwrap();

    // Verify DesktopEngine::sync_pulse_from_url clears stored pulse_etag on 200 without ETag
    let sync_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sync_addr = sync_listener.local_addr().unwrap();
    let sync_srv = tokio::spawn(async move {
        for with_etag in [true, false] {
            let (mut sock, _) = sync_listener.accept().await.unwrap();
            let mut buf = [0_u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            let body = r#"{"schemaVersion":1,"providers":[]}"#;
            let etag_hdr = if with_etag { "ETag: \"sync-v1\"\r\n" } else { "" };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{etag_hdr}Content-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });
    let sync_tmp = tempfile::tempdir().unwrap();
    let sync_db = Arc::new(DbHandle::open_in_memory().unwrap());
    let sync_engine = DesktopEngine::new(Arc::clone(&sync_db), client.clone(), sync_tmp.path().to_path_buf());
    let sync_url = format!("http://127.0.0.1:{}/pulse.json", sync_addr.port());
    sync_engine.sync_pulse_from_url(None, &sync_url, true).await.unwrap();
    assert_eq!(sync_db.get_kv("pulse_etag").unwrap().as_deref(), Some("\"sync-v1\""));
    sync_engine.sync_pulse_from_url(None, &sync_url, true).await.unwrap();
    assert_eq!(sync_db.get_kv("pulse_etag").unwrap().as_deref(), Some(""));
    sync_srv.await.unwrap();

    // RSS attributes, CDATA, entity unescape without double decode, newest pubDate & title fallback
    let rss = r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel>
      <item id="1"><category>claude</category><guid isPermaLink="false">ev-old</guid><pubDate>Mon, 30 Nov 2026 10:00:00 GMT</pubDate></item>
      <item><category>claude</category><guid isPermaLink="false"><![CDATA[ev-1]]></guid><pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate></item>
      <item><title>[CODEX] Reset detected</title><guid isPermaLink="false">cx&amp;lt;9</guid><pubDate>Tue, 01 Dec 2026 12:00:00 GMT</pubDate></item>
    </channel></rss>"#;
    let parsed = parse_rss_to_pulse(rss);
    assert_eq!(parsed.len(), 2);
    let claude_rss = parsed.iter().find(|p| p.provider_id == "claude").unwrap();
    let codex_rss = parsed.iter().find(|p| p.provider_id == "codex").unwrap();
    assert_eq!(claude_rss.latest_reset_id.as_deref(), Some("ev-1"));
    assert_eq!(claude_rss.display_name, "Claude Code");
    assert_eq!(codex_rss.latest_reset_id.as_deref(), Some("cx&lt;9"));
    let next = vec![PulseProviderState {
        latest_reset_id: Some("ev-2".to_string()),
        ..claude_rss.clone()
    }];
    assert_eq!(detect_newly_reset_providers(&parsed, &next).len(), 1);
}

#[tokio::test]
async fn circuit_breaker_isolation_swap_and_auth_streak_recovery_behave_safely() {
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    assert!(db.list_accounts().unwrap().is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let mut acc = make_account("claude-test", ProviderId::Claude);
    acc.isolation_dir = tmp.path().join("prof-claude-test").to_string_lossy().into_owned();
    acc.remaining_percent = Some(100.0);
    db.upsert_account(&acc).unwrap();

    let engine = DesktopEngine::new(
        Arc::clone(&db),
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        tmp.path().join("sandbox"),
    );

    // Idempotency lock blocks duplicate warmup execution cleanly
    assert!(db.record_idempotency_lock("claude-test:win:1", "claude-test").unwrap());
    let dup = engine
        .execute_warmup(None, &acc, "claude-test:win:1", "unit_test", None, None)
        .await
        .unwrap();
    assert!(dup.contains("idempotent lock"));

    // Deterministic fail-closed error when isolation_dir is missing (zero PATH race or conditional skipping)
    let mut unisolated = make_account("claude-unisolated", ProviderId::Claude);
    unisolated.isolation_dir = String::new();
    db.upsert_account(&unisolated).unwrap();
    let fail_res = engine
        .execute_warmup(None, &unisolated, "claude-unisolated:win:1", "live", None, None)
        .await;
    assert!(fail_res.is_err());

    // Changing isolation_dir resets exhausted, circuit_broken, window_started_at, next_reset_at & clears locks
    let mut dirty = make_account("swap-acc", ProviderId::Claude);
    dirty.isolation_dir = tmp.path().join("iso-1").to_string_lossy().into_owned();
    dirty.exhausted = true;
    dirty.circuit_broken = true;
    dirty.circuit_reason = Some("rate limited".to_string());
    dirty.window_started_at = Some(Utc::now().to_rfc3339());
    dirty.next_reset_at = Some((Utc::now() + Duration::hours(4)).to_rfc3339());
    db.upsert_account(&dirty).unwrap();
    db.record_idempotency_lock("swap-acc:win:old", "swap-acc").unwrap();

    let mut swapped = dirty.clone();
    swapped.isolation_dir = tmp.path().join("iso-2").to_string_lossy().into_owned();
    db.upsert_account(&swapped).unwrap();
    let after_swap = db.list_accounts().unwrap().into_iter().find(|a| a.id == "swap-acc").unwrap();
    assert!(!after_swap.exhausted);
    assert!(!after_swap.circuit_broken);
    assert_eq!(after_swap.circuit_reason, None);
    assert_eq!(after_swap.window_started_at, None);
    assert_eq!(after_swap.next_reset_at, None);
    assert!(!after_swap.session_healthy);
    assert!(!db.has_idempotency_lock("swap-acc:win:old").unwrap());

    // Auth streak invalidation requires 3 consecutive misses when account was previously healthy
    let mut healthy = make_account("h1", ProviderId::Agy);
    healthy.session_healthy = true;
    healthy.last_probe_at = Some(Utc::now().to_rfc3339());
    assert!(!engine.record_auth_failure_and_should_invalidate(&healthy));
    assert!(!engine.record_auth_failure_and_should_invalidate(&healthy));
    assert!(engine.record_auth_failure_and_should_invalidate(&healthy));
    engine.reset_auth_failure_streak("h1");
    assert!(!engine.record_auth_failure_and_should_invalidate(&healthy));

    // Active window preserves real start timestamp unless within 30s of expiry
    let future_reset = Utc::now() + Duration::hours(4);
    let expected_start = future_reset - Duration::minutes(300);
    db.record_probe_result(
        "claude-test",
        false,
        Some(80.0),
        None,
        Some(&future_reset.to_rfc3339()),
        true,
        &Utc::now().to_rfc3339(),
        None,
        None,
        &[],
    )
    .unwrap();
    let probed = db.list_accounts().unwrap().into_iter().find(|a| a.id == "claude-test").unwrap();
    let (resolved_start, _) = resolve_warmup_window_timestamps(&probed, Utc::now());
    let resolved_dt = chrono::DateTime::parse_from_rfc3339(&resolved_start).unwrap().with_timezone(&Utc);
    assert!((resolved_dt - expected_start).num_seconds().abs() <= 1);

    // Webhook sanitization masks quoted Unix & Windows paths + embedded secrets
    let sanitized = sanitize_webhook_detail(
        "Failed to spawn '/Users/alice/secret/cli' with token 'sk-ant-12345' at 'D:\\work\\bin'",
    );
    assert!(!sanitized.contains("alice"));
    assert!(!sanitized.contains("sk-ant-12345"));
    assert!(!sanitized.contains("D:\\work"));
    assert!(sanitized.contains("<local-path>"));
    assert!(sanitized.contains("<redacted>"));

    // Corrupt future window_started_at is immediately overwritten when valid reset derives real start
    let mut future_acc = make_account("future-start-acc", ProviderId::Claude);
    future_acc.isolation_dir = tmp.path().join("iso-fut").to_string_lossy().into_owned();
    future_acc.window_started_at = Some((Utc::now() + Duration::days(3)).to_rfc3339());
    db.upsert_account(&future_acc).unwrap();
    let valid_next = Utc::now() + Duration::hours(3);
    db.record_probe_result(
        "future-start-acc",
        false,
        Some(70.0),
        None,
        Some(&valid_next.to_rfc3339()),
        true,
        &Utc::now().to_rfc3339(),
        None,
        None,
        &[],
    )
    .unwrap();
    let healed = db.list_accounts().unwrap().into_iter().find(|a| a.id == "future-start-acc").unwrap();
    let healed_start = chrono::DateTime::parse_from_rfc3339(healed.window_started_at.as_deref().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    assert!(healed_start <= Utc::now());

    // DB atomic uniqueness check prevents two accounts claiming identical isolation_dir
    let mut dup_acc = make_account("dup-iso", ProviderId::Codex);
    dup_acc.isolation_dir = swapped.isolation_dir.clone() + "/";
    assert!(db.upsert_account(&dup_acc).is_err());
}
