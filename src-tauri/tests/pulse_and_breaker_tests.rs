mod common;

use std::sync::Arc;

use chrono::{Duration, Utc};
use common::make_account;
use quota_resets_desktop_lib::db::DbHandle;
use quota_resets_desktop_lib::engine::DesktopEngine;
use quota_resets_desktop_lib::engine_exec::sanitize_webhook_detail;
use quota_resets_desktop_lib::engine_pulse::PulseResetContext;
use quota_resets_desktop_lib::engine_reset_timer::{
    advance_reset_wave, collect_reset_targets, earliest_pending_reset_fire,
    is_reset_target_resolved, should_probe_readonly_on_exact_reset, sync_reset_waves,
    RESET_CATCHUP_MAX_AGE_SECS, RESET_PROBE_WAVE_OFFSETS_SECS,
};
use quota_resets_desktop_lib::models::{
    ModelQuotaGroup, ProviderId, PulseProviderState, QuotaBucketInfo, StrategyTemplate,
    TriggerMode,
};
use quota_resets_desktop_lib::notify::send_webhook_with_opts;
use quota_resets_desktop_lib::pulse::{
    detect_newly_reset_providers, fetch_pulse_json_with_opts, parse_rss_to_pulse,
    sanitize_detail_url, validate_feed_url, PulseSyncOutcome,
};
use quota_resets_desktop_lib::scheduler::resolve_warmup_window_timestamps;
use quota_resets_desktop_lib::telemetry::{
    plan_telemetry_events, report_telemetry_with_opts, KV_TELEMETRY_INSTALL_ID,
    KV_TELEMETRY_LAST_ACTIVE_DATE, KV_TELEMETRY_LAST_VERSION,
};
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
    let probed_at_str = Utc::now().to_rfc3339();
    let future_reset_str = future_reset.to_rfc3339();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "claude-test",
        remaining_percent: Some(80.0),
        next_reset_at: Some(&future_reset_str),
        session_healthy: true,
        probed_at: &probed_at_str,
        ..Default::default()
    })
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
    let valid_next_str = valid_next.to_rfc3339();
    let probed_at_fut = Utc::now().to_rfc3339();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "future-start-acc",
        remaining_percent: Some(70.0),
        next_reset_at: Some(&valid_next_str),
        session_healthy: true,
        probed_at: &probed_at_fut,
        ..Default::default()
    })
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

#[tokio::test]
async fn pulse_stream_guards_parsing_backoff_and_loopback_push_work() {
    use futures_util::SinkExt;
    use quota_resets_desktop_lib::pulse_stream::{
        compute_reconnect_delay_secs, parse_pulse_stream_message, run_pulse_stream_once,
        validate_stream_url_with_opts, STREAM_RECONNECT_BACKOFF_SECS,
    };
    use tokio_tungstenite::tungstenite::Message;

    assert!(validate_stream_url_with_opts("wss://quota-resets.com/api/v1/pulse/stream", false).is_ok());
    assert!(validate_stream_url_with_opts("ws://quota-resets.com/api/v1/pulse/stream", false).is_err());
    assert!(validate_stream_url_with_opts("wss://127.0.0.1/stream", false).is_err());
    assert!(validate_stream_url_with_opts("wss://localhost/stream", false).is_err());
    assert!(validate_stream_url_with_opts("wss://user:pass@quota-resets.com/stream", false).is_err());
    assert!(validate_stream_url_with_opts("wss://quota-resets.com./stream", false).is_err());
    assert!(validate_stream_url_with_opts("ws://127.0.0.1:9001/stream", true).is_ok());

    assert_eq!(parse_pulse_stream_message("pong"), None);
    assert_eq!(parse_pulse_stream_message("{bad"), None);
    assert_eq!(
        parse_pulse_stream_message(
            r#"{"type":"policy","providerId":"agy","resetId":"r1","announcedAt":"2026-12-26T12:00:00Z"}"#
        ),
        None
    );
    assert_eq!(
        parse_pulse_stream_message(
            r#"{"type":"reset","providerId":"unknown","resetId":"r1","announcedAt":"2026-12-26T12:00:00Z"}"#
        ),
        None
    );
    let parsed = parse_pulse_stream_message(
        r#"{"type":"reset","providerId":"agy","resetId":"agy:r1","announcedAt":"2026-12-26T12:00:00Z","resetType":"regular"}"#,
    )
    .expect("valid reset frame");
    assert_eq!(parsed.provider_id, "agy");
    assert_eq!(parsed.reset_id, "agy:r1");

    for (idx, expected) in STREAM_RECONNECT_BACKOFF_SECS.iter().enumerate() {
        assert_eq!(compute_reconnect_delay_secs(idx, 0), *expected);
        assert_eq!(compute_reconnect_delay_secs(idx, 5), *expected + 5);
    }
    assert_eq!(compute_reconnect_delay_secs(99, 3), 303);

    let now = Utc::now();
    let fresh_iso = (now - Duration::seconds(10)).to_rfc3339();
    let stale_iso = (now - Duration::hours(30)).to_rfc3339();
    let tmp = tempfile::tempdir().unwrap();
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    let mut agy_acc = make_account("agy-stream-test", ProviderId::Agy);
    agy_acc.isolation_dir = String::new(); // Deterministic fail before spawn (no PATH dependency)
    db.upsert_account(&agy_acc).unwrap();
    let engine = DesktopEngine::new(
        Arc::clone(&db),
        reqwest::Client::new(),
        tmp.path().join("sandbox"),
    );

    let stale_ev = parse_pulse_stream_message(&format!(
        r#"{{"type":"reset","providerId":"agy","resetId":"agy:stale","announcedAt":"{stale_iso}","resetType":"regular"}}"#
    ))
    .unwrap();
    assert!(!engine.apply_stream_reset_event(None, &stale_ev, now).await.unwrap());
    assert!(db.list_pulses().unwrap().is_empty());

    // Live loopback WebSocket pushes fresh agy reset + grok reset + duplicate agy reset
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let fresh_iso_srv = fresh_iso.clone();
    let srv = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let agy_msg = format!(
            r#"{{"type":"reset","providerId":"agy","resetId":"agy:ws-1","announcedAt":"{fresh_iso_srv}","resetType":"regular"}}"#
        );
        let grok_msg = format!(
            r#"{{"type":"reset","providerId":"grok","resetId":"grok:ws-1","announcedAt":"{fresh_iso_srv}","resetType":"regular"}}"#
        );
        ws.send(Message::Text("pong".into())).await.unwrap();
        ws.send(Message::Text(agy_msg.clone().into())).await.unwrap();
        ws.send(Message::Text(agy_msg.into())).await.unwrap();
        ws.send(Message::Text(grok_msg.into())).await.unwrap();
        let _ = ws.close(None).await;
    });

    let ws_url = format!("ws://127.0.0.1:{}/api/v1/pulse/stream", addr.port());
    run_pulse_stream_once(&engine, None, &ws_url, true, false)
        .await
        .unwrap();
    srv.await.unwrap();

    let pulses = db.list_pulses().unwrap();
    assert_eq!(pulses.len(), 2);
    let agy_pulse = pulses.iter().find(|p| p.provider_id == "agy").unwrap();
    assert_eq!(agy_pulse.latest_reset_id.as_deref(), Some("agy:ws-1"));
    let pending = engine.load_pending_pulse_resets();
    assert!(pending.contains_key("agy"), "pending retry waves must stay armed until rollout completes");
    assert_eq!(pending["agy"].next_wave_idx, 1, "wave 0 must execute immediately upon stream push");
    assert!(!pending.contains_key("grok"));
    let all_logs = db.list_logs(20).unwrap();
    let stream_logs: Vec<_> = all_logs.iter().filter(|l| l.action == "pulse_stream").collect();
    assert_eq!(stream_logs.len(), 2, "duplicate agy:ws-1 must be deduplicated");
    let probe_logs: Vec<_> = all_logs.iter().filter(|l| l.action == "pulse_probe").collect();
    assert_eq!(probe_logs.len(), 1, "stream push must immediately trigger agy pulse_probe (not grok)");
}

#[tokio::test]
async fn telemetry_planner_opt_out_and_loopback_delivery_work() {
    assert_eq!(
        plan_telemetry_events(false, None, "0.1.3", None, "2026-12-26"),
        vec!["install", "active"]
    );
    assert_eq!(
        plan_telemetry_events(true, Some("0.1.3"), "0.1.3", Some("2026-12-26"), "2026-12-26"),
        Vec::<&str>::new()
    );
    assert_eq!(
        plan_telemetry_events(true, Some("0.1.3"), "0.1.3", Some("2026-12-25"), "2026-12-26"),
        vec!["active"]
    );
    assert_eq!(
        plan_telemetry_events(true, Some("0.1.2"), "0.1.3", Some("2026-12-26"), "2026-12-26"),
        vec!["upgrade"]
    );
    assert_eq!(
        plan_telemetry_events(true, Some("0.1.2"), "0.1.3", Some("2026-12-25"), "2026-12-26"),
        vec!["upgrade", "active"]
    );

    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let sandbox = std::env::temp_dir().join("qr-telemetry-test");
    let engine = DesktopEngine::new(Arc::clone(&db), http, sandbox);

    // Default must be enabled for new and upgraded settings JSON missing the key
    assert!(db.get_settings().unwrap().telemetry_enabled);
    db.set_kv(
        "app_settings",
        r#"{"globalMode":"auto","probeIntervalSeconds":60,"osNotifications":true,"webhookUrl":"","locale":"zh","theme":"dark"}"#,
    )
    .unwrap();
    assert!(db.get_settings().unwrap().telemetry_enabled);

    // Opt-out skips HTTP and avoids creating an install ID
    let mut disabled = db.get_settings().unwrap();
    disabled.telemetry_enabled = false;
    db.save_settings(&disabled).unwrap();
    assert_eq!(
        report_telemetry_with_opts(&engine, "http://127.0.0.1:9/telemetry", "0.1.3", "2026-12-26", true)
            .await
            .unwrap(),
        0
    );
    assert_eq!(db.get_kv(KV_TELEMETRY_INSTALL_ID).unwrap(), None);

    // Re-enable and verify 500 leaves markers untouched, then 202 persists cleanly
    disabled.telemetry_enabled = true;
    db.save_settings(&disabled).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let mut bodies = Vec::new();
        for idx in 0..5 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0_u8; 4096];
            let body = loop {
                let n = sock.read(&mut buf).await.unwrap();
                if n == 0 {
                    break String::new();
                }
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw);
                if let Some((hdr, rest)) = text.split_once("\r\n\r\n") {
                    let expected_len = hdr
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    if rest.len() >= expected_len {
                        break rest[..expected_len].to_string();
                    }
                }
            };
            bodies.push(body);
            if idx == 0 {
                sock.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n")
                    .await
                    .unwrap();
            } else {
                sock.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 11\r\n\r\n{\"ok\":true}")
                    .await
                    .unwrap();
            }
        }
        bodies
    });

    let url = format!("http://127.0.0.1:{}/api/v1/desktop/telemetry", addr.port());
    assert!(
        report_telemetry_with_opts(&engine, &url, "0.1.3", "2026-12-26", true)
            .await
            .is_err()
    );
    assert_eq!(db.get_kv(KV_TELEMETRY_INSTALL_ID).unwrap(), None);

    assert_eq!(
        report_telemetry_with_opts(&engine, &url, "0.1.3", "2026-12-26", true)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        db.get_kv(KV_TELEMETRY_LAST_VERSION).unwrap().as_deref(),
        Some("0.1.3")
    );
    assert_eq!(
        db.get_kv(KV_TELEMETRY_LAST_ACTIVE_DATE).unwrap().as_deref(),
        Some("2026-12-26")
    );
    // Same day same version is a no-op
    assert_eq!(
        report_telemetry_with_opts(&engine, &url, "0.1.3", "2026-12-26", true)
            .await
            .unwrap(),
        0
    );
    // Next day sends active; version bump same day sends upgrade
    assert_eq!(
        report_telemetry_with_opts(&engine, &url, "0.1.3", "2026-12-27", true)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        report_telemetry_with_opts(&engine, &url, "0.1.4", "2026-12-27", true)
            .await
            .unwrap(),
        1
    );

    let bodies = srv.await.unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
    assert_eq!(parsed["eventType"], "install");
    assert_eq!(parsed["appVersion"], "0.1.3");
    assert!(parsed["installHash"].as_str().is_some_and(|s| s.len() == 32));
    assert_eq!(parsed.as_object().unwrap().len(), 5, "strict allowlist payload only");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&bodies[2]).unwrap()["eventType"], "active");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&bodies[3]).unwrap()["eventType"], "active");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&bodies[4]).unwrap()["eventType"], "upgrade");
}

#[tokio::test]
async fn exact_reset_timer_collects_waves_resolves_and_enforces_readonly_for_paused() {
    use std::collections::HashMap;

    let _ = std::any::type_name::<PulseResetContext>();
    let now = Utc::now();
    let due_5h = now - Duration::seconds(2);
    let future_wk = now + Duration::hours(5);

    let mut acc_auto = make_account("agy-exact", ProviderId::Agy);
    acc_auto.isolation_dir = String::new();
    acc_auto.trigger_mode = TriggerMode::Auto;
    acc_auto.exhausted = true;
    acc_auto.quota_groups = vec![ModelQuotaGroup {
        group_name: "Gemini Models".to_string(),
        models_summary: "Gemini".to_string(),
        warmup_model: None,
        five_hour: Some(QuotaBucketInfo {
            id: "0-5h".to_string(),
            label: "5h".to_string(),
            remaining_percent: 0.0,
            reset_at: Some(due_5h.to_rfc3339()),
            unstarted: false,
            window_duration_minutes: Some(300),
        }),
        weekly: Some(QuotaBucketInfo {
            id: "0-wk".to_string(),
            label: "weekly".to_string(),
            remaining_percent: 70.0,
            reset_at: Some(future_wk.to_rfc3339()),
            unstarted: false,
            window_duration_minutes: Some(10_080),
        }),
    }];

    let mut acc_unstarted = make_account("codex-unstarted", ProviderId::Codex);
    acc_unstarted.quota_groups = vec![ModelQuotaGroup {
        group_name: "Codex Models".to_string(),
        models_summary: "GPT".to_string(),
        warmup_model: None,
        five_hour: Some(QuotaBucketInfo {
            id: "c-5h".to_string(),
            label: "5h".to_string(),
            remaining_percent: 100.0,
            reset_at: Some(future_wk.to_rfc3339()),
            unstarted: true,
            window_duration_minutes: Some(300),
        }),
        weekly: None,
    }];

    let mut acc_paused = make_account("agy-paused", ProviderId::Agy);
    acc_paused.trigger_mode = TriggerMode::Paused;
    assert!(should_probe_readonly_on_exact_reset(&acc_paused, TriggerMode::Auto));
    assert!(should_probe_readonly_on_exact_reset(&acc_auto, TriggerMode::Manual));
    assert!(should_probe_readonly_on_exact_reset(&acc_auto, TriggerMode::Paused));
    assert!(!should_probe_readonly_on_exact_reset(&acc_auto, TriggerMode::Auto));
    let mut acc_notify = acc_auto.clone();
    acc_notify.template = StrategyTemplate::NotifyOnly;
    assert!(should_probe_readonly_on_exact_reset(&acc_notify, TriggerMode::Auto));

    let targets = collect_reset_targets(&[acc_auto.clone(), acc_unstarted]);
    assert_eq!(targets.len(), 2, "unstarted bucket must be excluded from exact reset targets");
    assert!(!targets[0].is_weekly);
    assert!(targets[1].is_weekly);

    let mut waves = HashMap::new();
    sync_reset_waves(&mut waves, &targets, now);
    assert_eq!(earliest_pending_reset_fire(&waves), Some(due_5h));

    // Wave progression covers [+30, +70, +120, +300] then completes
    let t_5h = &targets[0];
    let w = waves.get_mut(&t_5h.key).unwrap();
    for expected in &RESET_PROBE_WAVE_OFFSETS_SECS[1..] {
        advance_reset_wave(w, false, due_5h);
        assert!(!w.completed);
        assert_eq!(w.next_fire_at, due_5h + Duration::seconds(*expected));
    }
    advance_reset_wave(w, false, due_5h);
    assert!(w.completed);

    // Resolution detection: recovered 100% or rolled forward >= 60s resolves early
    assert!(!is_reset_target_resolved(t_5h, Some(&acc_auto)));
    let mut recovered = acc_auto.clone();
    recovered.quota_groups[0].five_hour.as_mut().unwrap().remaining_percent = 100.0;
    assert!(is_reset_target_resolved(t_5h, Some(&recovered)));
    let mut rolled = acc_auto.clone();
    rolled.quota_groups[0].five_hour.as_mut().unwrap().reset_at =
        Some((due_5h + Duration::seconds(60)).to_rfc3339());
    assert!(is_reset_target_resolved(t_5h, Some(&rolled)));

    // Stale target > 2h completes after single catch-up attempt
    let stale_at = now - Duration::seconds(RESET_CATCHUP_MAX_AGE_SECS + 10);
    let mut stale_wave = quota_resets_desktop_lib::engine_reset_timer::ResetWaveState {
        key: "stale".to_string(),
        account_id: "agy-exact".to_string(),
        target_at: stale_at,
        next_wave_idx: 0,
        next_fire_at: stale_at,
        completed: false,
    };
    advance_reset_wave(&mut stale_wave, false, now);
    assert!(stale_wave.completed);

    // Live process_due_exact_resets logs reset_timer for due account and schedules next wake
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    db.upsert_account(&acc_auto).unwrap();
    let http = reqwest::Client::builder().build().unwrap();
    let engine = DesktopEngine::new(Arc::clone(&db), http, std::env::temp_dir().join("qr-exact-test"));
    let next_wake = engine.process_due_exact_resets(None, now).await;
    assert!(next_wake.is_some());
    let logs = db.list_logs(10).unwrap();
    assert!(logs.iter().any(|l| l.action == "reset_timer"));
}

#[test]
fn desktop_release_stream_event_parsing_and_jitter_guards() {
    use quota_resets_desktop_lib::pulse_stream::{
        compute_release_check_jitter_secs, parse_pulse_stream_event, parse_pulse_stream_message,
        PulseStreamEvent,
    };

    let valid = r#"{"type":"desktop_release","tag":"v1.0.2","publishedAt":"2027-01-02T05:30:00.000Z"}"#;
    match parse_pulse_stream_event(valid) {
        Some(PulseStreamEvent::DesktopRelease(ev)) => {
            assert_eq!(ev.tag, "v1.0.2");
            assert_eq!(ev.published_at, "2027-01-02T05:30:00.000Z");
        }
        other => panic!("expected DesktopRelease, got {other:?}"),
    }
    // Backward compatibility: legacy reset-only parser must ignore desktop_release silently
    assert!(parse_pulse_stream_message(valid).is_none());

    // Pre-release semver allowed
    let pre = r#"{"type":"desktop_release","tag":"v1.2.0-beta.1","publishedAt":"2027-01-02T05:30:00Z"}"#;
    assert!(matches!(
        parse_pulse_stream_event(pre),
        Some(PulseStreamEvent::DesktopRelease(_))
    ));

    // Reject malformed tags, URLs, or invalid timestamps
    for bad in [
        r#"{"type":"desktop_release","tag":"1.0.2","publishedAt":"2027-01-02T05:30:00Z"}"#,
        r#"{"type":"desktop_release","tag":"v1.0","publishedAt":"2027-01-02T05:30:00Z"}"#,
        r#"{"type":"desktop_release","tag":"v1.0.2;rm","publishedAt":"2027-01-02T05:30:00Z"}"#,
        r#"{"type":"desktop_release","tag":"v1.0.2","publishedAt":"not-a-date"}"#,
        r#"{"type":"desktop_release","tag":"v1.0.2-this-prerelease-tag-is-far-too-long","publishedAt":"2027-01-02T05:30:00Z"}"#,
    ] {
        assert!(parse_pulse_stream_event(bad).is_none(), "should reject: {bad}");
    }

    for seed in [0_u64, 1, 30, 31, 999_999] {
        let j = compute_release_check_jitter_secs(seed);
        assert!(j <= 30, "jitter {j} out of 0..=30 bounds");
    }
}

#[test]
fn notification_categories_and_cross_midnight_quiet_hours() {
    use chrono::NaiveTime;
    use quota_resets_desktop_lib::models::AppSettings;
    use quota_resets_desktop_lib::notify::{
        is_in_quiet_hours, should_dispatch_notification, NotificationCategory,
    };

    let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
    // Cross-midnight window 23:00 -> 08:00
    assert!(is_in_quiet_hours("23:00", "08:00", t(23, 30)));
    assert!(is_in_quiet_hours("23:00", "08:00", t(2, 15)));
    assert!(!is_in_quiet_hours("23:00", "08:00", t(8, 0)));
    assert!(!is_in_quiet_hours("23:00", "08:00", t(12, 0)));
    // Same-day window 13:00 -> 14:30
    assert!(is_in_quiet_hours("13:00", "14:30", t(13, 30)));
    assert!(!is_in_quiet_hours("13:00", "14:30", t(14, 30)));
    // Degenerate/invalid windows never block notifications
    assert!(!is_in_quiet_hours("23:00", "23:00", t(23, 0)));
    assert!(!is_in_quiet_hours("bad", "08:00", t(2, 0)));

    let settings = AppSettings {
        quiet_hours_enabled: true,
        quiet_hours_start: "23:00".to_string(),
        quiet_hours_end: "08:00".to_string(),
        notify_on_warmup: false,
        ..Default::default()
    };
    assert!(should_dispatch_notification(
        &settings,
        NotificationCategory::Critical,
        t(2, 0)
    ));
    assert!(!should_dispatch_notification(
        &settings,
        NotificationCategory::PulseReset,
        t(2, 0)
    ));
    assert!(should_dispatch_notification(
        &settings,
        NotificationCategory::PulseReset,
        t(12, 0)
    ));
    assert!(!should_dispatch_notification(
        &settings,
        NotificationCategory::Warmup,
        t(12, 0)
    ));
}
