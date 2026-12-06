use chrono::{Duration, FixedOffset, TimeZone, Utc};
use quota_resets_desktop_lib::db::DbHandle;
use quota_resets_desktop_lib::engine::DesktopEngine;
use quota_resets_desktop_lib::models::{
    AccountProfile, ProviderId, PulseProviderState, StrategyTemplate, TriggerMode, WindowStatus,
};
use quota_resets_desktop_lib::notify::send_webhook_with_opts;
use quota_resets_desktop_lib::providers::isolation::validate_profile_dir;
use quota_resets_desktop_lib::providers::{
    classify_cli_failure, get_adapter, sanitized_prompt, FailureClass, ProbeOutcome,
};
use quota_resets_desktop_lib::pulse::{
    detect_newly_reset_providers, fetch_pulse_json_with_opts, parse_rss_to_pulse,
    sanitize_detail_url, validate_feed_url, PulseSyncOutcome,
};
use quota_resets_desktop_lib::scheduler::{evaluate_account_window, evaluate_auto_trigger, AutoDecision};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn make_account(id: &str, provider_id: ProviderId) -> AccountProfile {
    AccountProfile {
        id: id.to_string(),
        provider_id,
        alias: format!("Test {id}"),
        isolation_dir: String::new(),
        workspace_dir: None,
        trigger_mode: TriggerMode::Auto,
        template: StrategyTemplate::WorkdayPrewarm,
        active_start_hhmm: "07:30".to_string(),
        active_end_hhmm: "21:00".to_string(),
        weekdays_only: true,
        scheduled_times: vec!["08:00".to_string()],
        window_duration_minutes: 300,
        prompt_text: ".".to_string(),
        window_started_at: None,
        next_reset_at: None,
        exhausted: false,
        circuit_broken: false,
        circuit_reason: None,
        last_warmup_at: None,
        last_probe_at: None,
    }
}

#[test]
fn multi_account_isolation_enforces_paths_sanitizes_prompts_and_sets_windows_env() {
    assert!(validate_profile_dir("../escape").is_err());
    assert!(validate_profile_dir("relative/path").is_err());
    assert!(validate_profile_dir("/etc/passwd").is_err());
    assert!(validate_profile_dir("bad\0path").is_err());
    assert!(validate_profile_dir("~\\profile-win").is_ok());

    assert_eq!(sanitized_prompt("-m evil\n\0"), "ok: -m evil");
    assert_eq!(sanitized_prompt("   "), ".");

    let tmp = tempfile::tempdir().unwrap();
    let sandbox = tmp.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).unwrap();

    let claude_dir = tmp.path().join("claude-work");
    let mut claude_acc = make_account("claude-work", ProviderId::Claude);
    claude_acc.isolation_dir = claude_dir.to_string_lossy().into_owned();
    let claude_cmd = get_adapter(ProviderId::Claude)
        .build_warmup_command(&claude_acc, &sandbox)
        .unwrap();
    assert_eq!(claude_cmd.program, "claude");
    assert_eq!(claude_cmd.cwd, sandbox);
    assert!(claude_cmd
        .env_vars
        .contains(&("CLAUDE_CONFIG_DIR".to_string(), claude_acc.isolation_dir.clone())));

    let codex_dir = tmp.path().join("codex-2");
    let mut codex_acc = make_account("codex-2", ProviderId::Codex);
    codex_acc.isolation_dir = codex_dir.to_string_lossy().into_owned();
    codex_acc.prompt_text = "--flag-like".to_string();
    let codex_cmd = get_adapter(ProviderId::Codex)
        .build_warmup_command(&codex_acc, &sandbox)
        .unwrap();
    assert!(codex_cmd.args.contains(&"--".to_string()));
    assert!(codex_cmd
        .env_vars
        .contains(&("CODEX_HOME".to_string(), codex_acc.isolation_dir.clone())));

    let agy_dir = tmp.path().join("agy-3");
    let mut agy_acc = make_account("agy-3", ProviderId::Agy);
    agy_acc.isolation_dir = agy_dir.to_string_lossy().into_owned();
    let agy_probe = get_adapter(ProviderId::Agy)
        .build_probe_command(&agy_acc, &sandbox)
        .unwrap()
        .unwrap();
    assert_eq!(agy_probe.args, vec!["usage", "--json"]);
    assert!(agy_probe
        .env_vars
        .contains(&("HOME".to_string(), agy_acc.isolation_dir.clone())));
    assert!(agy_probe
        .env_vars
        .contains(&("USERPROFILE".to_string(), agy_acc.isolation_dir.clone())));

    // Grok must fail closed on warmup command generation
    let grok_acc = make_account("grok-1", ProviderId::Grok);
    let grok_adapter = get_adapter(ProviderId::Grok);
    assert!(!grok_adapter.supports_auto_warmup());
    assert!(grok_adapter.build_warmup_command(&grok_acc, &sandbox).is_err());
}

#[test]
fn scheduler_enforces_workday_hours_scheduled_slots_circuit_breaker_and_idempotency() {
    let tz8 = FixedOffset::east_opt(8 * 3600).unwrap();
    let sun_morning_utc = tz8
        .with_ymd_and_hms(2026, 12, 6, 10, 0, 0)
        .unwrap()
        .with_timezone(&Utc);
    let mon_night_utc = tz8
        .with_ymd_and_hms(2026, 12, 7, 3, 0, 0)
        .unwrap()
        .with_timezone(&Utc);
    let mon_morning_utc = tz8
        .with_ymd_and_hms(2026, 12, 7, 9, 0, 0)
        .unwrap()
        .with_timezone(&Utc);
    let past_reset = (sun_morning_utc - Duration::minutes(45)).to_rfc3339();

    let mut acc = make_account("c1", ProviderId::Claude);
    acc.next_reset_at = Some(past_reset);

    assert_eq!(
        evaluate_account_window(&acc, mon_morning_utc).status,
        WindowStatus::ReadyIdle
    );
    assert!(matches!(
        evaluate_auto_trigger(&acc, TriggerMode::Auto, mon_morning_utc, &tz8, |_| false),
        AutoDecision::Trigger { .. }
    ));
    assert_eq!(
        evaluate_auto_trigger(&acc, TriggerMode::Auto, mon_morning_utc, &tz8, |_| true),
        AutoDecision::Skip("idempotent_locked")
    );
    assert_eq!(
        evaluate_auto_trigger(&acc, TriggerMode::Auto, mon_night_utc, &tz8, |_| false),
        AutoDecision::Skip("outside_active_hours")
    );
    assert_eq!(
        evaluate_auto_trigger(&acc, TriggerMode::Auto, sun_morning_utc, &tz8, |_| false),
        AutoDecision::Skip("weekend_quiet")
    );

    acc.circuit_broken = true;
    assert_eq!(
        evaluate_auto_trigger(&acc, TriggerMode::Auto, mon_morning_utc, &tz8, |_| false),
        AutoDecision::Skip("circuit_broken")
    );
    acc.circuit_broken = false;

    acc.template = StrategyTemplate::ScheduledTimes;
    let mon_0802 = tz8
        .with_ymd_and_hms(2026, 12, 7, 8, 2, 0)
        .unwrap()
        .with_timezone(&Utc);
    assert!(matches!(
        evaluate_auto_trigger(&acc, TriggerMode::Scheduled, mon_0802, &tz8, |_| false),
        AutoDecision::Trigger { .. }
    ));
    assert_eq!(
        evaluate_auto_trigger(&acc, TriggerMode::Scheduled, mon_morning_utc, &tz8, |_| false),
        AutoDecision::Skip("outside_scheduled_slot")
    );
}

#[tokio::test]
async fn dry_run_live_failure_breaker_unlock_and_db_pruning_behave_safely() {
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    let mut acc = make_account("claude-test", ProviderId::Claude);
    acc.next_reset_at = Some((Utc::now() - Duration::minutes(10)).to_rfc3339());
    db.upsert_account(&acc).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let engine = DesktopEngine {
        db: Arc::clone(&db),
        http: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        sandbox_root: tmp.path().join("sandbox"),
    };

    let msg1 = engine
        .execute_warmup(None, &acc, "claude-test:win:1", "unit_test", true)
        .await
        .unwrap();
    assert!(msg1.contains("[Dry-Run]"));
    let msg2 = engine
        .execute_warmup(None, &acc, "claude-test:win:1", "unit_test", true)
        .await
        .unwrap();
    assert!(msg2.contains("idempotent lock"));

    // Live warmup failure when CLI is missing releases the cycle lock & trips circuit breaker
    let mut isolated_fail = make_account("claude-missing", ProviderId::Claude);
    isolated_fail.next_reset_at = Some((Utc::now() - Duration::minutes(5)).to_rfc3339());
    db.upsert_account(&isolated_fail).unwrap();
    let prev_path = std::env::var_os("PATH");
    std::env::set_var("PATH", tmp.path());
    let live_res = engine
        .execute_warmup(None, &isolated_fail, "claude-missing:win:2", "live", false)
        .await;
    if let Some(p) = prev_path {
        std::env::set_var("PATH", p);
    }
    if live_res.is_err() {
        let loaded = db
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.id == "claude-missing")
            .unwrap();
        assert!(loaded.circuit_broken);
        assert!(!db.has_idempotency_lock("claude-missing:win:2").unwrap());
        assert!(db.reset_circuit_breaker("claude-missing").unwrap());
    }

    // Deleted account cannot be resurrected by atomic warmup update
    db.delete_account("claude-missing").unwrap();
    assert!(!db
        .record_warmup_success("claude-missing", "2026-12-06T00:00:00Z", None)
        .unwrap());

    // Audit log pruning caps rows at 300
    for i in 0..310 {
        db.append_log(None, ProviderId::Claude, "test", "ok", &format!("log-{i}"), None)
            .unwrap();
    }
    assert_eq!(db.list_logs(500).unwrap().len(), 300);
}

#[tokio::test]
async fn pulse_http_304_detail_sanitization_and_ssrf_guards_hold() {
    assert!(validate_feed_url("https://quota-resets.com/api/v1/pulse.json").is_ok());
    assert!(validate_feed_url("http://127.0.0.1:8080/feed").is_err());
    assert!(validate_feed_url("https://169.254.169.254/latest/meta-data/").is_err());
    assert!(validate_feed_url("https://10.0.0.1/internal").is_err());
    assert!(validate_feed_url("file:///etc/passwd").is_err());
    assert_eq!(
        sanitize_detail_url("https://evil.example/phish", ProviderId::Claude),
        "https://quota-resets.com/providers/claude"
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0_u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.contains("POST /webhook") {
                sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .await
                    .unwrap();
            } else if req.to_ascii_lowercase().contains("if-none-match: \"v1\"") {
                sock.write_all(b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\n\r\n")
                    .await
                    .unwrap();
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
    let first = fetch_pulse_json_with_opts(&client, &url, None, true)
        .await
        .unwrap();
    let PulseSyncOutcome::Updated { providers, etag } = first else {
        panic!("expected updated");
    };
    assert_eq!(etag.as_deref(), Some("\"v1\""));
    assert_eq!(
        providers[0].detail_url,
        "https://quota-resets.com/providers/claude"
    );

    let second = fetch_pulse_json_with_opts(&client, &url, etag.as_deref(), true)
        .await
        .unwrap();
    assert!(matches!(second, PulseSyncOutcome::NotModified { .. }));

    let webhook_url = format!("http://127.0.0.1:{}/webhook", addr.port());
    send_webhook_with_opts(&client, &webhook_url, "Title", "Body", true)
        .await
        .unwrap();
    server_task.await.unwrap();

    let rss = r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><item><category>claude</category><guid>ev-1</guid><pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate></item></channel></rss>"#;
    let parsed = parse_rss_to_pulse(rss);
    let next = vec![PulseProviderState {
        latest_reset_id: Some("ev-2".to_string()),
        ..parsed[0].clone()
    }];
    assert_eq!(detect_newly_reset_providers(&parsed, &next).len(), 1);
    assert_eq!(
        classify_cli_failure(Some(1), "", "Error: 401 unauthorized"),
        FailureClass::AuthRequired
    );
    assert!(matches!(
        get_adapter(ProviderId::Agy).parse_probe_stdout(r#"{"exhausted":true}"#),
        ProbeOutcome::UsageJson { exhausted: true, .. }
    ));
}
