use chrono::{Duration, FixedOffset, TimeZone, Utc};
use quota_resets_desktop_lib::db::{AuditLogRecord, DbHandle};
use quota_resets_desktop_lib::engine::DesktopEngine;
use quota_resets_desktop_lib::models::{
    AccountProfile, ProviderId, PulseProviderState, QuotaBucketInfo, StrategyTemplate,
    StrategyTemplateRecord, TokenUsage, TriggerMode, WindowStatus,
};
use quota_resets_desktop_lib::notify::send_webhook_with_opts;
use quota_resets_desktop_lib::providers::codex::is_codex_bucket_unstarted;
use quota_resets_desktop_lib::providers::isolation::{
    ensure_account_isolation_paths, resolve_account_sandbox_dir, validate_profile_dir,
    LEAKY_HOST_AGENT_ENVS,
};
use quota_resets_desktop_lib::providers::{
    classify_cli_failure, get_adapter, sanitized_prompt, FailureClass, ProbeOutcome,
    ProbeTransport,
};
use quota_resets_desktop_lib::pty_auth::{decide_probe_step, ProbeStepAction, ProbeStepState};
use quota_resets_desktop_lib::pulse::{
    detect_newly_reset_providers, fetch_pulse_json_with_opts, parse_rss_to_pulse,
    sanitize_detail_url, validate_feed_url, PulseSyncOutcome,
};
use quota_resets_desktop_lib::scheduler::{
    evaluate_account_window, evaluate_auto_trigger, resolve_warmup_window_timestamps,
    should_trigger_after_probe, should_trigger_group_bucket, AutoDecision,
};
use quota_resets_desktop_lib::vt_screen::VtScreen;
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
        account_email: None,
        plan_tier: None,
        quota_groups: vec![],
        template_id: None,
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
        remaining_percent: None,
        weekly_remaining_percent: None,
        session_healthy: true,
        circuit_broken: false,
        circuit_reason: None,
        last_warmup_at: None,
        last_probe_at: None,
    }
}

#[test]
fn multi_account_isolation_and_auth_only_commands_enforce_boundaries() {
    assert!(validate_profile_dir("../escape").is_err());
    assert!(validate_profile_dir("relative/path").is_err());
    assert!(validate_profile_dir("/etc/passwd").is_err());
    assert!(validate_profile_dir("C:/Windows/System32").is_err());
    assert!(validate_profile_dir("D:\\").is_err());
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
    let claude_adapter = get_adapter(ProviderId::Claude);
    let claude_cmd = claude_adapter.build_warmup_command(&claude_acc, &sandbox).unwrap();
    assert_eq!(claude_cmd.program, "claude");
    assert_eq!(claude_cmd.cwd, sandbox);
    assert!(claude_cmd
        .env_vars
        .contains(&("CLAUDE_CONFIG_DIR".to_string(), claude_acc.isolation_dir.clone())));
    assert!(claude_cmd.env_vars.contains(&(
        "CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(),
        claude_acc.isolation_dir.clone()
    )));
    assert_eq!(
        std::fs::read_to_string(claude_dir.join(".claude.json")).unwrap().trim(),
        "{\"hasCompletedOnboarding\":true}"
    );
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"ANTHROPIC_API_KEY"));
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"ORCA_CODEX_HOME"));
    let claude_auth = claude_adapter.build_auth_command(&claude_acc, &sandbox).unwrap();
    assert_eq!(claude_auth.program, "claude");
    assert_eq!(claude_auth.args, vec!["auth", "login"]);
    let claude_id = claude_adapter
        .build_identity_command(&claude_acc, &sandbox)
        .unwrap()
        .unwrap();
    assert_eq!(claude_id.args, vec!["auth", "status"]);
    let claude_probe = claude_adapter
        .build_probe_spec(&claude_acc, &sandbox)
        .unwrap()
        .unwrap();
    assert!(matches!(
        claude_probe.transport,
        ProbeTransport::PtySlashCommand { .. }
    ));

    let codex_dir = tmp.path().join("codex-2");
    let mut codex_acc = make_account("codex-2", ProviderId::Codex);
    codex_acc.isolation_dir = codex_dir.to_string_lossy().into_owned();
    codex_acc.prompt_text = "--flag-like".to_string();
    let codex_adapter = get_adapter(ProviderId::Codex);
    let codex_cmd = codex_adapter.build_warmup_command(&codex_acc, &sandbox).unwrap();
    assert!(codex_cmd.args.contains(&"--json".to_string()));
    assert!(codex_cmd.args.contains(&"--".to_string()));
    assert!(codex_cmd
        .env_vars
        .contains(&("CODEX_HOME".to_string(), codex_acc.isolation_dir.clone())));
    let codex_cfg = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(codex_cfg.contains("cli_auth_credentials_store = \"file\""));
    // Existing keyring store or TOML section must be cleanly forced to top-level file store
    std::fs::write(
        codex_dir.join("config.toml"),
        "cli_auth_credentials_store = \"keyring\"\n[features]\nfoo = true\n",
    )
    .unwrap();
    let _ = codex_adapter.build_auth_command(&codex_acc, &sandbox).unwrap();
    let codex_cfg2 = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(codex_cfg2.starts_with("cli_auth_credentials_store = \"file\""));
    assert!(codex_cfg2.contains("[features]"));
    assert!(!codex_cfg2.contains("\"keyring\""));
    let codex_auth = codex_adapter.build_auth_command(&codex_acc, &sandbox).unwrap();
    assert_eq!(codex_auth.args, vec!["login"]);
    let codex_probe = codex_adapter
        .build_probe_spec(&codex_acc, &sandbox)
        .unwrap()
        .unwrap();
    assert_eq!(codex_probe.invocation.args, vec!["app-server", "--listen", "stdio://"]);
    assert!(matches!(
        codex_probe.transport,
        ProbeTransport::StdinJsonRpc { .. }
    ));

    let agy_dir = tmp.path().join("agy-3");
    let mut agy_acc = make_account("agy-3", ProviderId::Agy);
    agy_acc.isolation_dir = agy_dir.to_string_lossy().into_owned();
    let agy_adapter = get_adapter(ProviderId::Agy);
    let agy_probe = agy_adapter
        .build_probe_spec(&agy_acc, &sandbox)
        .unwrap()
        .unwrap();
    // AGY must probe strictly via interactive TUI `/usage` without CLI query flags
    assert!(agy_probe.invocation.args.is_empty());
    assert!(matches!(
        agy_probe.transport,
        ProbeTransport::PtySlashCommand { .. }
    ));
    assert!(agy_probe
        .invocation
        .env_vars
        .contains(&("HOME".to_string(), agy_acc.isolation_dir.clone())));
    assert!(agy_probe
        .invocation
        .env_vars
        .contains(&("USERPROFILE".to_string(), agy_acc.isolation_dir.clone())));
    assert!(agy_probe.invocation.env_vars.contains(&(
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
        "1".to_string()
    )));
    assert!(agy_probe
        .invocation
        .env_vars
        .iter()
        .any(|(k, v)| k == "XDG_CONFIG_HOME" && v.starts_with(&agy_acc.isolation_dir)));
    assert!(agy_probe
        .invocation
        .env_vars
        .iter()
        .any(|(k, v)| k == "ANTIGRAVITY_GEMINI_DIR" && v.starts_with(&agy_acc.isolation_dir)));
    assert!(agy_probe
        .invocation
        .env_vars
        .iter()
        .any(|(k, v)| k == "ANTIGRAVITY_APP_DATA_DIR" && v.starts_with(&agy_acc.isolation_dir)));
    let agy_onboarding = std::fs::read_to_string(
        agy_dir.join(".gemini/antigravity-cli/cache/onboarding.json"),
    )
    .unwrap();
    assert!(agy_onboarding.contains("\"onboardingComplete\":true"));
    let agy_settings =
        std::fs::read_to_string(agy_dir.join(".gemini/antigravity-cli/settings.json")).unwrap();
    let expected_sandbox_json =
        serde_json::to_string(&sandbox.to_string_lossy().into_owned()).unwrap();
    assert!(agy_settings.contains(&expected_sandbox_json));

    // Fail-closed: empty isolation_dir must be rejected to prevent cross-account credential overwrite
    let unisolated_agy = make_account("agy-empty", ProviderId::Agy);
    assert!(agy_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());
    assert!(agy_adapter.build_probe_spec(&unisolated_agy, &sandbox).is_err());
    assert!(claude_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());
    assert!(codex_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());

    // Randomized per-account directories are distinct across accounts and deterministic for the same account
    let app_root = tmp.path().join("app-data");
    let sb_root = app_root.join("sandbox");
    let (iso_a, ws_a) =
        ensure_account_isolation_paths(&app_root, &sb_root, ProviderId::Agy, None, None, "", None)
            .unwrap();
    let (iso_b, ws_b) =
        ensure_account_isolation_paths(&app_root, &sb_root, ProviderId::Agy, None, None, "", None)
            .unwrap();
    assert_ne!(iso_a, iso_b);
    assert_ne!(ws_a, ws_b);
    let (iso_a2, ws_a2) = ensure_account_isolation_paths(
        &app_root,
        &sb_root,
        ProviderId::Agy,
        Some(&iso_a),
        ws_a.as_deref(),
        "",
        None,
    )
    .unwrap();
    assert_eq!(iso_a, iso_a2);
    assert_eq!(ws_a, ws_a2);
    let mut agy_with_ws = agy_acc.clone();
    agy_with_ws.workspace_dir = ws_a.clone();
    assert_eq!(
        resolve_account_sandbox_dir(&sb_root, &agy_with_ws).unwrap(),
        std::path::PathBuf::from(ws_a.unwrap())
    );

    let agy_3p_warmup = agy_adapter
        .build_warmup_command_for_model(&agy_acc, &sandbox, Some("claude-sonnet-5-5-low"))
        .unwrap();
    assert!(agy_3p_warmup
        .args
        .windows(2)
        .any(|w| w == ["--model", "claude-sonnet-5-5-low"]));

    // Unsafe shell metacharacters in model override must be stripped and safely fall back to lowest model
    let agy_unsafe_model = agy_adapter
        .build_warmup_command_for_model(&agy_acc, &sandbox, Some("claude&calc.exe"))
        .unwrap();
    assert!(!agy_unsafe_model
        .args
        .iter()
        .any(|a| a.contains('&') || a.contains("calc.exe")));
    assert!(agy_unsafe_model
        .args
        .windows(2)
        .any(|w| w == ["--model", "gemini-4-hydrogen-low"]));

    // Grok must fail closed on warmup & auth shell
    let grok_acc = make_account("grok-1", ProviderId::Grok);
    let grok_adapter = get_adapter(ProviderId::Grok);
    assert!(!grok_adapter.supports_auto_warmup());
    assert!(!grok_adapter.supports_auth_shell());
    assert!(grok_adapter.build_warmup_command(&grok_acc, &sandbox).is_err());
    assert!(grok_adapter.build_auth_command(&grok_acc, &sandbox).is_err());
}

#[test]
fn vt_screen_keeps_scroll_and_reset_status_when_exhausted_without_next_reset() {
    let now = Utc::now();
    let mut acc = make_account("zoe-ex", ProviderId::Agy);
    acc.exhausted = true;
    acc.next_reset_at = None;
    assert_eq!(
        evaluate_account_window(&acc, now).status,
        WindowStatus::ExhaustedWaiting
    );
    // Even if estimated next_reset_at has elapsed, status must remain ExhaustedWaiting until /usage confirms recovery
    acc.next_reset_at = Some((now - Duration::minutes(2)).to_rfc3339());
    let past_eval = evaluate_account_window(&acc, now);
    assert_eq!(past_eval.status, WindowStatus::ExhaustedWaiting);
    assert_eq!(past_eval.remaining_seconds, Some(0));

    // Verify rate-limit breaker clears once /usage probe confirms recovery (exhausted=false)
    let db = DbHandle::open_in_memory().unwrap();
    db.upsert_account(&acc).unwrap();
    db.record_circuit_break(
        "zoe-ex",
        "仍处于官方限流中，已熔断等待下次 Reset",
        true,
        true,
    )
    .unwrap();
    db.record_probe_result(
        "zoe-ex",
        false,
        Some(100.0),
        Some(100.0),
        None,
        true,
        &now.to_rfc3339(),
        None,
        None,
        &[],
    )
    .unwrap();
    let recovered = db.list_accounts().unwrap().into_iter().find(|a| a.id == "zoe-ex").unwrap();
    assert!(!recovered.exhausted);
    assert!(!recovered.circuit_broken);
    assert_eq!(recovered.circuit_reason, None);

    // Codex unstarted 43200m group keeps window_started_at = None and status = ReadyIdle (self-healing future timestamps)
    let mut codex_acc = make_account("codex-free-db", ProviderId::Codex);
    codex_acc.window_started_at = Some((now + Duration::days(30)).to_rfc3339());
    db.upsert_account(&codex_acc).unwrap();
    let unstarted_30d_group = quota_resets_desktop_lib::models::ModelQuotaGroup {
        group_name: "Codex Models".to_string(),
        models_summary: "GPT Codex Series".to_string(),
        warmup_model: None,
        five_hour: Some(QuotaBucketInfo {
            id: "codex-5h".to_string(),
            label: "30d".to_string(),
            remaining_percent: 100.0,
            reset_at: Some((now + Duration::minutes(43_200)).to_rfc3339()),
            unstarted: true,
            window_duration_minutes: Some(43_200),
        }),
        weekly: None,
    };
    db.record_probe_result(
        "codex-free-db",
        false,
        Some(100.0),
        None,
        Some(&(now + Duration::minutes(43_200)).to_rfc3339()),
        true,
        &now.to_rfc3339(),
        None,
        Some("ChatGPT Free"),
        &[unstarted_30d_group],
    )
    .unwrap();
    let stored_free = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "codex-free-db")
        .unwrap();
    assert_eq!(stored_free.window_duration_minutes, 43_200);
    assert_eq!(stored_free.window_started_at, None);
    assert_eq!(evaluate_account_window(&stored_free, now).status, WindowStatus::ReadyIdle);
}

#[test]
fn cli_usage_parsers_identity_and_agy_multi_group_buckets_decode_accurately() {
    // 1. Claude ANSI /usage screen, identity JSON & warmup JSON
    let claude = get_adapter(ProviderId::Claude);
    let (email, tier) = claude.parse_identity_stdout(
        r#"{"loggedIn":true,"account":{"email":"alice@example.com","subscriptionType":"claude_max"}}"#,
    );
    assert_eq!(email.as_deref(), Some("alice@example.com"));
    assert_eq!(tier.as_deref(), Some("Claude Max"));

    let ansi_screen = "\x1b[2J\x1b[1;1HCurrent session\r\n  [████░░░░] 42% used\r\n  Resets in 2h 15m\r\nCurrent week (all models)\r\n  15% used\r\n";
    match claude.parse_probe_stdout(ansi_screen) {
        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            weekly_remaining_percent,
            next_reset_at,
            quota_groups,
            ..
        } => {
            assert!(!exhausted);
            assert_eq!(remaining_percent, Some(58.0));
            assert_eq!(weekly_remaining_percent, Some(85.0));
            assert!(next_reset_at.is_some());
            assert_eq!(quota_groups.len(), 1);
        }
        other => panic!("unexpected claude probe: {other:?}"),
    }
    assert!(matches!(
        claude.parse_probe_stdout("\x1b[31mNot logged in · Please run /login\x1b[0m"),
        ProbeOutcome::AuthRequired(_)
    ));

    // Human-readable clock hints ("Resets 6pm (Asia/Shanghai)" / "Resets 18:00") without "in Xh"
    match claude.parse_probe_stdout("Current session\n  25% used\n  Resets 6pm (Asia/Shanghai)\n") {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            next_reset_at,
            ..
        } => {
            assert_eq!(remaining_percent, Some(75.0));
            assert!(next_reset_at.is_some());
        }
        other => panic!("unexpected human-clock claude probe: {other:?}"),
    }

    let claude_json = r#"{"type":"result","total_cost_usd":0.0024,"usage":{"input_tokens":14,"output_tokens":3,"cache_read_input_tokens":50}}"#;
    let claude_tokens = claude.parse_warmup_usage(claude_json);
    assert_eq!(claude_tokens.input_tokens, Some(14));
    assert_eq!(claude_tokens.output_tokens, Some(3));
    assert_eq!(claude_tokens.total_tokens, Some(67));
    assert_eq!(claude_tokens.cost_usd, Some(0.0024));

    // 2. Codex app-server rateLimits + account/read NDJSON & exec --json
    let codex = get_adapter(ProviderId::Codex);
    let rpc_ndjson = concat!(
        r#"{"jsonrpc":"2.0","id":1,"result":{"userAgent":"codex/1.0"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"result":{"rateLimits":{"primary":{"usedPercent":18.5,"resetsAt":1796544000},"secondary":{"usedPercent":30.0,"resetsAt":1797062400}}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"result":{"account":{"type":"chatgpt","email":"dev@openai.test","planType":"plus"},"requiresOpenaiAuth":false}}"#,
        "\n"
    );
    match codex.parse_probe_stdout(rpc_ndjson) {
        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            weekly_remaining_percent,
            next_reset_at,
            account_email,
            plan_tier,
            quota_groups,
            ..
        } => {
            assert!(!exhausted);
            assert_eq!(remaining_percent, Some(81.5));
            assert_eq!(weekly_remaining_percent, Some(70.0));
            assert!(next_reset_at.is_some());
            assert_eq!(account_email.as_deref(), Some("dev@openai.test"));
            assert_eq!(plan_tier.as_deref(), Some("ChatGPT Plus"));
            assert_eq!(quota_groups.len(), 1);
        }
        other => panic!("unexpected codex probe: {other:?}"),
    }
    let codex_exec_ndjson = concat!(
        r#"{"type":"thread.started","thread_id":"t1"}"#,
        "\n",
        r#"{"type":"turn.completed","usage":{"input_tokens":20,"cached_input_tokens":5,"output_tokens":6}}"#,
        "\n"
    );
    let codex_tokens = codex.parse_warmup_usage(codex_exec_ndjson);
    assert_eq!(codex_tokens.total_tokens, Some(31));

    // Codex ChatGPT Free sliding resetsAt (now + 43200m / 30d) with usedPercent=0 must be flagged unstarted=true & 30d window
    let now_ts = Utc::now().timestamp();
    let free_reset_ts = now_ts + 43_200 * 60;
    let codex_free_ndjson = format!(
        "{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"result":{"userAgent":"codex/1.0"}}"#,
        format_args!(
            r#"{{"jsonrpc":"2.0","id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":0,"windowDurationMins":43200,"resetsAt":{free_reset_ts}}},"secondary":null,"planType":"free"}}}}}}"#
        ),
        r#"{"jsonrpc":"2.0","id":3,"result":{"account":{"type":"chatgpt","email":"free@openai.test","planType":"free"},"requiresOpenaiAuth":false}}"#
    );
    match codex.parse_probe_stdout(&codex_free_ndjson) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            plan_tier,
            quota_groups,
            summary,
            ..
        } => {
            assert_eq!(plan_tier.as_deref(), Some("ChatGPT Free"));
            assert_eq!(remaining_percent, Some(100.0));
            assert!(summary.contains("30d"));
            let b = quota_groups[0].five_hour.as_ref().unwrap();
            assert_eq!(b.window_duration_minutes, Some(43_200));
            assert!(b.unstarted, "sliding now+30d resetsAt at 0% used must mark unstarted=true");
            assert!(should_trigger_group_bucket(None, b, Utc::now()));
        }
        other => panic!("unexpected codex free probe: {other:?}"),
    }
    // Negative case: when reset_at already counted down away from now + windowDurationMins, do NOT mark unstarted
    let active_countdown_iso = (Utc::now() + Duration::days(29) + Duration::hours(12)).to_rfc3339();
    assert!(!is_codex_bucket_unstarted(
        100.0,
        Some(&active_countdown_iso),
        43_200,
        Utc::now()
    ));

    // Simplified 30s grace boundary checks (both near now <= 30s AND sliding now + window +- 30s)
    let fixed_now = Utc::now();
    let plus_25s = (fixed_now + Duration::seconds(25)).to_rfc3339();
    let plus_31s = (fixed_now + Duration::seconds(31)).to_rfc3339();
    let window_plus_25s = (fixed_now + Duration::minutes(43_200) + Duration::seconds(25)).to_rfc3339();
    let window_plus_31s = (fixed_now + Duration::minutes(43_200) + Duration::seconds(31)).to_rfc3339();
    assert!(is_codex_bucket_unstarted(100.0, Some(&plus_25s), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(100.0, Some(&plus_31s), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(99.5, Some(&plus_25s), 43_200, fixed_now));
    assert!(is_codex_bucket_unstarted(100.0, Some(&window_plus_25s), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(100.0, Some(&window_plus_31s), 43_200, fixed_now));

    let bucket_25s = QuotaBucketInfo {
        id: "codex-5h".to_string(),
        label: "30d".to_string(),
        remaining_percent: 100.0,
        reset_at: Some(plus_25s.clone()),
        unstarted: false,
        window_duration_minutes: Some(43_200),
    };
    let bucket_31s = QuotaBucketInfo {
        reset_at: Some(plus_31s.clone()),
        ..bucket_25s.clone()
    };
    assert!(should_trigger_group_bucket(None, &bucket_25s, fixed_now));
    assert!(!should_trigger_group_bucket(None, &bucket_31s, fixed_now));

    let mut acc_25s = make_account("codex-30s", ProviderId::Codex);
    acc_25s.remaining_percent = Some(100.0);
    acc_25s.next_reset_at = Some(plus_25s);
    assert_eq!(evaluate_account_window(&acc_25s, fixed_now).status, WindowStatus::ReadyIdle);
    acc_25s.remaining_percent = Some(50.0);
    assert_eq!(evaluate_account_window(&acc_25s, fixed_now).status, WindowStatus::ActiveCounting);

    // 3. Real AGY interactive TUI `/usage` screen (Account email + Gemini & Claude groups + transient startup text safety)
    let agy = get_adapter(ProviderId::Agy);
    let agy_tui_screen = concat!(
        "Welcome to the Antigravity CLI. You are currently not signed in.\n",
        "\x1b[2;1H└ Models & Quota\n",
        "  Account: user@example.com\n",
        "GEMINI MODELS\n",
        "  Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen, Orchestrator (Neon)\n",
        "  Weekly Limit Remaining\n",
        "    [███████████████████████████████████░░░░░░░░░░░░░░░] 69.46%\n",
        "    Refreshes in 6d 7h 2m\n",
        "  Five Hour Limit Remaining\n",
        "    [██████████████████████████████████████████████████] 99.35%\n",
        "    Refreshes in 4h 7m\n",
        "CLAUDE AND GPT MODELS\n",
        "  Models within this group: Claude Opus 5.5, Claude Sonnet 5.5\n",
        "  Weekly Limit Remaining\n",
        "    [███████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░] 14.88%\n",
        "    Refreshes in 3d 0h 41m\n",
        "  Five Hour Limit Remaining\n",
        "    [██████████████████████████████████████████████████] 100.00%\n",
    );
    match agy.parse_probe_stdout(agy_tui_screen) {
        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            weekly_remaining_percent,
            next_reset_at,
            account_email,
            plan_tier,
            quota_groups,
            ..
        } => {
            assert!(!exhausted);
            assert_eq!(account_email.as_deref(), Some("user@example.com"));
            assert_eq!(plan_tier, None);
            assert_eq!(remaining_percent, Some(99.35));
            assert_eq!(weekly_remaining_percent, Some(14.88));
            assert!(next_reset_at.is_some());
            assert_eq!(quota_groups.len(), 2);

            let gemini = &quota_groups[0];
            assert_eq!(gemini.group_name, "Gemini Models");
            assert!(!gemini.five_hour.as_ref().unwrap().unstarted);
            assert_eq!(
                gemini.warmup_model.as_deref(),
                Some("gemini-4-hydrogen-low")
            );

            let third_party = &quota_groups[1];
            assert_eq!(third_party.group_name, "Claude and GPT models");
            assert_eq!(third_party.models_summary, "Claude Opus 5.5, Claude Sonnet 5.5");
            assert!(third_party.five_hour.as_ref().unwrap().unstarted);
            assert_eq!(third_party.five_hour.as_ref().unwrap().reset_at, None);
            assert_eq!(
                third_party.warmup_model.as_deref(),
                Some("claude-sonnet-5-5-low")
            );
        }
        other => panic!("unexpected agy TUI probe: {other:?}"),
    }
    // Bug regressions:
    // 1) VtScreen replays Ink CSI cursor jumps in place so partial overwrites do NOT inject bogus 15%/31% lines
    let mut vt = VtScreen::new(40, 120);
    vt.feed_str(concat!(
        "\x1b[2J\x1b[1;1H└ Models & Quota\r\n",
        "  Account: az@example.com\r\n",
        "GEMINI MODELS\r\n",
        "  Weekly Limit Remaining\r\n",
        "    [██████████████████████████████████████████░░░░░░░░] 84.10%\r\n",
        "    Refreshes in 5d 16h 50m\r\n",
        "  Five Hour Limit Remaining\r\n",
        "    [██████████████████████████████░░░░░░░░░░░░░░░░░░░░] 60.20%\r\n",
        "    Refreshes in 15m\r\n",
        // Ink jumps back up 2 lines, col 61 (after '.'), and patches `15%` over `20%`
        "\x1b[2A\x1b[61G15%\r\n",
    ));
    match agy.parse_probe_stdout(&vt.render_text()) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            weekly_remaining_percent,
            ..
        } => {
            assert_eq!(remaining_percent, Some(60.15));
            assert_eq!(weekly_remaining_percent, Some(84.1));
        }
        other => panic!("expected stable 60.15% via VtScreen, got {other:?}"),
    }

    // 2) Bracketed bar-line lock prevents non-bar fragment lines from overwriting parsed 5h pct
    let stray_after_bar = concat!(
        "Models & Quota\n",
        "GEMINI MODELS\n",
        "  Five Hour Limit Remaining\n",
        "    [██████████████████████████████░░░░░░░░░░░░░░░░░░░░] 60.31%\n",
        "    31%\n",
        "    Refreshes in 14m\n",
    );
    match agy.parse_probe_stdout(stray_after_bar) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent, ..
        } => assert_eq!(remaining_percent, Some(60.31)),
        other => panic!("expected bar-locked 60.31%, got {other:?}"),
    }

    // 3) 99.95% / 99.89% preserve two decimal places and are NOT rounded up to 100.0%
    let high_precision_screen = concat!(
        "Models & Quota\n",
        "GEMINI MODELS\n",
        "  Weekly Limit Remaining\n",
        "    [████████████████████████████████████████░░░░░░░░░░] 79.21%\n",
        "    Refreshes in 5d 16h 50m\n",
        "  Five Hour Limit Remaining\n",
        "    [██████████████████████████████████████████████████] 99.95%\n",
        "    Refreshes in 2h 8m\n",
    );
    match agy.parse_probe_stdout(high_precision_screen) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            quota_groups,
            ..
        } => {
            assert_eq!(remaining_percent, Some(99.95));
            let b = quota_groups[0].five_hour.as_ref().unwrap();
            assert_eq!(b.remaining_percent, 99.95);
            assert!(!b.unstarted);
            assert!(!should_trigger_group_bucket(None, b, Utc::now()));
        }
        other => panic!("expected 99.95% precision snapshot, got {other:?}"),
    }

    // 4) Weekly quota <= 0.5% marks account exhausted and keeps blocking weekly Reset countdown (vs 0.51% positive margin)
    let now_utc = Utc::now();
    let zoe_depleted_screen = concat!(
        "Models & Quota\n",
        "GEMINI MODELS\n",
        "  Weekly Limit Remaining\n",
        "    [░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░] 0.49%\n",
        "    Refreshes in 5d 16h 50m\n",
        "  Five Hour Limit Remaining\n",
        "    [███████████████████████████████████░░░░░░░░░░░░░░░] 69.27%\n",
        "    Refreshes in 2h 33m\n",
    );
    match agy.parse_probe_stdout(zoe_depleted_screen) {
        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            weekly_remaining_percent,
            next_reset_at,
            ..
        } => {
            assert!(exhausted, "weekly <= 0.5% must keep account exhausted");
            assert_eq!(remaining_percent, Some(69.27));
            assert_eq!(weekly_remaining_percent, Some(0.49));
            let reset_dt = chrono::DateTime::parse_from_rfc3339(next_reset_at.as_deref().unwrap())
                .unwrap()
                .with_timezone(&Utc);
            assert!(
                (reset_dt - now_utc).num_hours() > 48,
                "blocking reset must point to weekly reset, not 2h 5h reset"
            );
        }
        other => panic!("expected zoe depleted snapshot, got {other:?}"),
    }
    let zoe_boundary_ok = zoe_depleted_screen.replace("0.49%", "0.51%");
    match agy.parse_probe_stdout(&zoe_boundary_ok) {
        ProbeOutcome::UsageSnapshot {
            exhausted,
            weekly_remaining_percent,
            ..
        } => {
            assert!(!exhausted, "weekly 0.51% must NOT be treated as exhausted");
            assert_eq!(weekly_remaining_percent, Some(0.51));
        }
        other => panic!("expected boundary 0.51% non-exhausted snapshot, got {other:?}"),
    }

    assert!(matches!(
        agy.parse_probe_stdout("Welcome to the Antigravity CLI. You are currently not signed in.\n"),
        ProbeOutcome::AuthRequired(_)
    ));

    // Also verify welcome/clear banner email + plan tier fallback (both inline & Ink CSI incremental redraw)
    let banner_fallback = concat!(
        "    ▄▀▀▄        Antigravity CLI 1.5.25\n",
        "   ▀▀▀▀▀▀       user@example.com\n",
        "  ▀▀▀▀▀▀▀▀      Gemini 4 Hydrogen (High)\n",
        "? for shortcuts\n",
        "   (Google AI Ultra)\n",
        "Auto mode: edits & safe commands auto-approved\n",
        "Models & Quota\n",
        "GEMINI MODELS\n",
        "Five Hour Limit Remaining\n",
        "92.0%\n"
    );
    match agy.parse_probe_stdout(banner_fallback) {
        ProbeOutcome::UsageSnapshot {
            account_email,
            plan_tier,
            remaining_percent,
            ..
        } => {
            assert_eq!(account_email.as_deref(), Some("user@example.com"));
            assert_eq!(plan_tier.as_deref(), Some("Google AI Ultra"));
            assert_eq!(remaining_percent, Some(92.0));
        }
        other => panic!("unexpected banner fallback result: {other:?}"),
    }

    // 4. Append-only PTY trust prompt -> /clear -> /usage -> /exit transition state machine
    let buf_with_trust = "Do you trust the files in this folder? 1. Yes, proceed";
    assert_eq!(
        decide_probe_step(
            buf_with_trust,
            ProbeStepState {
                elapsed: std::time::Duration::from_millis(200),
                need_pre_cmd: true,
                ..Default::default()
            }
        ),
        ProbeStepAction::AcceptTrust
    );
    let buf_after_trust = format!("{buf_with_trust}\nAntigravity CLI >\n? for shortcuts");
    assert_eq!(
        decide_probe_step(
            &buf_after_trust,
            ProbeStepState {
                elapsed: std::time::Duration::from_millis(2600),
                sent_trust: true,
                need_pre_cmd: true,
                ..Default::default()
            }
        ),
        ProbeStepAction::SendPreCommand
    );
    // Also verify Ink CSI incremental redraw arriving AFTER `Models & Quota` has already started rendering
    let banner_after_modal = concat!(
        "    ▄▀▀▄        Antigravity CLI 1.5.25\n",
        "   ▀▀▀▀▀▀       user@example.com\n",
        "Models & Quota\n",
        "  Account: user@example.com\n",
        "GEMINI MODELS\n",
        "  Five Hour Limit Remaining\n",
        "    98.4%\n",
        "  (1–11 of 30 lines)\n",
        "   (Google AI Ultra)\n",
        "Auto mode: edits & safe commands auto-approved\n"
    );
    match agy.parse_probe_stdout(banner_after_modal) {
        ProbeOutcome::UsageSnapshot {
            account_email,
            plan_tier,
            remaining_percent,
            ..
        } => {
            assert_eq!(account_email.as_deref(), Some("user@example.com"));
            assert_eq!(plan_tier.as_deref(), Some("Google AI Ultra"));
            assert_eq!(remaining_percent, Some(98.4));
        }
        other => panic!("unexpected post-modal tier result: {other:?}"),
    }

    // After /clear triggers Auto mode banner (or 1.6s settle), advance to /usage
    let buf_after_clear = format!("{buf_after_trust}\n   (Google AI Ultra)\nAuto mode:");
    assert_eq!(
        decide_probe_step(
            &buf_after_clear,
            ProbeStepState {
                elapsed: std::time::Duration::from_millis(3300),
                sent_trust: true,
                need_pre_cmd: true,
                sent_pre_cmd: true,
                pre_cmd_elapsed: Some(std::time::Duration::from_millis(700)),
                ..Default::default()
            }
        ),
        ProbeStepAction::SendSlash
    );
    // When no pre_command is needed (Claude), trust -> SendSlash directly
    assert_eq!(
        decide_probe_step(
            &buf_after_trust,
            ProbeStepState {
                elapsed: std::time::Duration::from_millis(700),
                sent_trust: true,
                ..Default::default()
            }
        ),
        ProbeStepAction::SendSlash
    );
    // When initial /usage occurred before slash commands finished reloading, retry once at >=4.2s
    assert_eq!(
        decide_probe_step(
            &buf_after_clear,
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(7),
                sent_trust: true,
                need_pre_cmd: true,
                sent_pre_cmd: true,
                pre_cmd_elapsed: Some(std::time::Duration::from_secs(5)),
                sent_slash: true,
                slash_elapsed: Some(std::time::Duration::from_millis(4500)),
                ..Default::default()
            }
        ),
        ProbeStepAction::RetrySlash
    );
    // After retry already ran, timeout at >=8s cleanly exits
    assert_eq!(
        decide_probe_step(
            &buf_after_clear,
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(14),
                sent_trust: true,
                need_pre_cmd: true,
                sent_pre_cmd: true,
                sent_slash: true,
                retried_slash: true,
                slash_elapsed: Some(std::time::Duration::from_secs(8)),
                ..Default::default()
            }
        ),
        ProbeStepAction::SendExit
    );
    let buf_with_usage = format!("{buf_after_trust}\nCurrent session 20% used\nResets in 4h");
    assert_eq!(
        decide_probe_step(
            &buf_with_usage,
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(3),
                sent_trust: true,
                sent_slash: true,
                slash_elapsed: Some(std::time::Duration::from_secs(1)),
                ..Default::default()
            }
        ),
        ProbeStepAction::SendExit
    );
}

#[test]
fn scheduler_and_probe_100pct_reset_detection_prevent_active_window_loops() {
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
    let future_reset = (mon_morning_utc + Duration::hours(4)).to_rfc3339();

    assert!(!should_trigger_after_probe(
        Some(100.0),
        Some(85.0),
        Some(&future_reset),
        mon_morning_utc
    ));
    assert!(should_trigger_after_probe(
        Some(45.0),
        Some(100.0),
        None,
        mon_morning_utc
    ));
    assert!(should_trigger_after_probe(
        None,
        Some(100.0),
        None,
        mon_morning_utc
    ));
    assert!(should_trigger_after_probe(
        Some(100.0),
        Some(100.0),
        Some(&past_reset),
        mon_morning_utc
    ));
    assert!(!should_trigger_after_probe(
        Some(100.0),
        Some(100.0),
        Some(&future_reset),
        mon_morning_utc
    ));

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

    // AlwaysRolling with configured active hours must trigger when inside window and skip when outside
    let mut rolling_acc = make_account("r1", ProviderId::Agy);
    rolling_acc.template = StrategyTemplate::AlwaysRolling;
    rolling_acc.active_start_hhmm = "08:00".to_string();
    rolling_acc.active_end_hhmm = "21:00".to_string();
    rolling_acc.weekdays_only = false;
    rolling_acc.next_reset_at = Some((mon_morning_utc - Duration::minutes(10)).to_rfc3339());
    assert!(matches!(
        evaluate_auto_trigger(&rolling_acc, TriggerMode::Auto, mon_morning_utc, &tz8, |_| false),
        AutoDecision::Trigger { .. }
    ));
    assert_eq!(
        evaluate_auto_trigger(&rolling_acc, TriggerMode::Auto, mon_night_utc, &tz8, |_| false),
        AutoDecision::Skip("outside_active_hours")
    );

    // Group bucket recovery to 100% triggers when reset_at advances to a new cycle, but suppresses mid-cycle jitter
    let old_reset = (mon_morning_utc + Duration::minutes(10)).to_rfc3339();
    let new_cycle_reset = (mon_morning_utc + Duration::hours(5)).to_rfc3339();
    let prev_used = QuotaBucketInfo {
        id: "0-5h".to_string(),
        label: "5h".to_string(),
        remaining_percent: 32.0,
        reset_at: Some(old_reset.clone()),
        unstarted: false,
        ..Default::default()
    };
    let curr_recovered = QuotaBucketInfo {
        id: "0-5h".to_string(),
        label: "5h".to_string(),
        remaining_percent: 100.0,
        reset_at: Some(new_cycle_reset.clone()),
        unstarted: false,
        ..Default::default()
    };
    assert!(should_trigger_group_bucket(
        Some(&prev_used),
        &curr_recovered,
        mon_morning_utc
    ));

    let prev_jitter = QuotaBucketInfo {
        id: "0-5h".to_string(),
        label: "5h".to_string(),
        remaining_percent: 99.0,
        reset_at: Some(new_cycle_reset.clone()),
        unstarted: false,
        ..Default::default()
    };
    let curr_jitter = QuotaBucketInfo {
        id: "0-5h".to_string(),
        label: "5h".to_string(),
        remaining_percent: 99.9,
        reset_at: Some(new_cycle_reset),
        unstarted: false,
        ..Default::default()
    };
    assert!(!should_trigger_group_bucket(
        Some(&prev_jitter),
        &curr_jitter,
        mon_morning_utc
    ));
}

#[tokio::test]
async fn live_failure_breaker_unlock_and_token_audit_logs_behave_safely() {
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    // Fresh DB must start with zero fake seeded accounts
    assert!(db.list_accounts().unwrap().is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let mut acc = make_account("claude-test", ProviderId::Claude);
    acc.isolation_dir = tmp.path().join("prof-claude-test").to_string_lossy().into_owned();
    acc.next_reset_at = Some((Utc::now() - Duration::minutes(10)).to_rfc3339());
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

    // Idempotency lock blocks duplicate execution within same cycle
    assert!(db.record_idempotency_lock("claude-test:win:1", "claude-test").unwrap());
    let dup = engine
        .execute_warmup(None, &acc, "claude-test:win:1", "unit_test", None, None)
        .await
        .unwrap();
    assert!(dup.contains("idempotent lock"));

    // Live warmup failure when CLI is missing releases the cycle lock & trips circuit breaker
    let mut isolated_fail = make_account("claude-missing", ProviderId::Claude);
    isolated_fail.isolation_dir = tmp.path().join("prof-claude-missing").to_string_lossy().into_owned();
    isolated_fail.next_reset_at = Some((Utc::now() - Duration::minutes(5)).to_rfc3339());
    db.upsert_account(&isolated_fail).unwrap();
    let prev_path = std::env::var_os("PATH");
    std::env::set_var("PATH", tmp.path());
    let live_res = engine
        .execute_warmup(None, &isolated_fail, "claude-missing:win:2", "live", None, None)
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

    // Warmup success clears stale remaining_percent to NULL so active windows do not loop
    assert!(db
        .record_warmup_success(
            "claude-test",
            "2026-12-06T00:00:00Z",
            Some(&(Utc::now() + Duration::hours(5)).to_rfc3339())
        )
        .unwrap());
    let refreshed = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    assert_eq!(refreshed.remaining_percent, None);

    // Probe with active future next_reset_at derives real window_started_at = next_reset_at - 5h,
    // and manual trigger on an already-active cycle preserves real window_started_at instead of overwriting with click time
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
    let probed_active = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    let parsed_start = chrono::DateTime::parse_from_rfc3339(
        probed_active.window_started_at.as_deref().unwrap(),
    )
    .unwrap()
    .with_timezone(&Utc);
    assert!((parsed_start - expected_start).num_seconds().abs() <= 1);
    let (resolved_start, resolved_next) = resolve_warmup_window_timestamps(&probed_active, Utc::now());
    let resolved_start_dt = chrono::DateTime::parse_from_rfc3339(&resolved_start)
        .unwrap()
        .with_timezone(&Utc);
    assert!((resolved_start_dt - expected_start).num_seconds().abs() <= 1);
    assert!(resolved_next.is_some());

    // Probe reporting 100% reset with no future reset clears stale window_started_at too
    db.record_probe_result(
        "claude-test",
        false,
        Some(100.0),
        None,
        None,
        true,
        &Utc::now().to_rfc3339(),
        None,
        None,
        &[],
    )
    .unwrap();
    let cleared_reset_acc = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    assert_eq!(cleared_reset_acc.window_started_at, None);
    assert_eq!(cleared_reset_acc.next_reset_at, None);

    // Auth circuit breaker auto-clears once probe confirms session_healthy == true
    db.record_circuit_break("claude-test", "CLI 需要重新授权登录", false, false)
        .unwrap();
    db.record_probe_result(
        "claude-test",
        false,
        Some(95.0),
        None,
        None,
        true,
        &Utc::now().to_rfc3339(),
        None,
        None,
        &[],
    )
    .unwrap();
    let recovered = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    assert!(!recovered.circuit_broken);
    assert!(recovered.session_healthy);

    // Editing alias/template with unchanged isolation_dir must preserve runtime probe fields
    let mut stale_edit = make_account("claude-test", ProviderId::Claude);
    stale_edit.isolation_dir = acc.isolation_dir.clone();
    stale_edit.alias = "Renamed Claude".to_string();
    stale_edit.remaining_percent = None;
    stale_edit.session_healthy = false;
    db.upsert_account(&stale_edit).unwrap();
    let after_edit = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    assert_eq!(after_edit.alias, "Renamed Claude");
    assert_eq!(after_edit.remaining_percent, Some(95.0));
    assert!(after_edit.session_healthy);

    // Editing isolation_dir + account_email/plan_tier applies updated identity & clears old quota cache
    let mut moved_edit = make_account("claude-test", ProviderId::Claude);
    moved_edit.isolation_dir = "~/.quota-resets-desktop/profiles/claude/other".to_string();
    moved_edit.account_email = Some("new@example.com".to_string());
    moved_edit.plan_tier = Some("Google AI Ultra".to_string());
    db.upsert_account(&moved_edit).unwrap();
    let after_move = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "claude-test")
        .unwrap();
    assert_eq!(after_move.account_email.as_deref(), Some("new@example.com"));
    assert_eq!(after_move.plan_tier.as_deref(), Some("Google AI Ultra"));
    assert_eq!(after_move.remaining_percent, None);

    // One-time migration purges legacy fake placeholders while backfilling unique isolation dirs for real unisolated accounts
    let migrate_tmp = tempfile::TempDir::new().unwrap();
    let migrate_db_path = migrate_tmp.path().join("test.db");
    let seed_db = DbHandle::open_file(&migrate_db_path).unwrap();
    seed_db.set_kv("seeded_placeholders_purged_v1", "").unwrap();
    drop(seed_db);
    let raw_conn = rusqlite::Connection::open(&migrate_db_path).unwrap();
    raw_conn
        .execute("DELETE FROM kv_store WHERE k = 'seeded_placeholders_purged_v1'", [])
        .unwrap();
    drop(raw_conn);
    let prep_db = DbHandle::open_file(&migrate_db_path).unwrap();
    prep_db.upsert_account(&make_account("agy-default", ProviderId::Agy)).unwrap();
    let mut polluted_real = make_account("user-real-1", ProviderId::Agy);
    polluted_real.account_email = Some("leaked@example.com".to_string());
    prep_db.upsert_account(&polluted_real).unwrap();
    prep_db.upsert_account(&make_account("user-real-2", ProviderId::Agy)).unwrap();
    let raw_conn2 = rusqlite::Connection::open(&migrate_db_path).unwrap();
    raw_conn2
        .execute("DELETE FROM kv_store WHERE k = 'seeded_placeholders_purged_v1'", [])
        .unwrap();
    drop(raw_conn2);
    drop(prep_db);

    let reopened = DbHandle::open_file(&migrate_db_path).unwrap();
    let rows = reopened.list_accounts().unwrap();
    let ids: Vec<String> = rows.iter().map(|a| a.id.clone()).collect();
    assert!(!ids.contains(&"agy-default".to_string()));
    assert!(ids.contains(&"user-real-1".to_string()));
    let r1 = rows.iter().find(|a| a.id == "user-real-1").unwrap();
    let r2 = rows.iter().find(|a| a.id == "user-real-2").unwrap();
    assert!(!r1.isolation_dir.is_empty());
    assert!(!r2.isolation_dir.is_empty());
    assert_ne!(r1.isolation_dir, r2.isolation_dir);
    assert_ne!(r1.workspace_dir, r2.workspace_dir);
    assert_eq!(r1.account_email, None);
    assert!(!r1.session_healthy);

    // Token usage persistence & lossless audit log retention beyond 300
    let usage = TokenUsage {
        input_tokens: Some(15),
        output_tokens: Some(4),
        total_tokens: Some(19),
        cost_usd: Some(0.0012),
    };
    for i in 0..310 {
        let msg = format!("log-{i}");
        db.append_log_record(&AuditLogRecord {
            account_id: Some("claude-test"),
            provider_id: ProviderId::Claude,
            action: "warmup_sent",
            outcome: "ok",
            message: &msg,
            sent_prompt: Some("."),
            usage: Some(&usage),
            remaining_percent: Some(100.0),
            duration_ms: Some(120),
        })
        .unwrap();
    }
    let logs = db.list_logs(500).unwrap();
    assert!(logs.len() >= 310);
    assert_eq!(logs[0].total_tokens, Some(19));
    assert_eq!(logs[0].sent_prompt.as_deref(), Some("."));
}

#[tokio::test]
async fn pulse_http_304_detail_sanitization_and_ssrf_guards_hold() {
    assert!(validate_feed_url("https://quota-resets.com/api/v1/pulse.json").is_ok());
    assert!(validate_feed_url("http://127.0.0.1:8080/feed").is_err());
    assert!(validate_feed_url("https://[::ffff:127.0.0.1]/pulse.json").is_err());
    assert!(validate_feed_url("https://[::ffff:169.254.169.254]/pulse.json").is_err());
    assert!(validate_feed_url("https://169.254.169.254/latest/meta-data/").is_err());
    assert!(validate_feed_url("https://10.0.0.1/internal").is_err());
    assert!(validate_feed_url("https://100.64.0.1/internal").is_err());
    assert!(validate_feed_url("https://198.18.0.1/bench").is_err());
    assert!(validate_feed_url("https://[2002:7f00:1::1]/v6").is_err());
    assert!(validate_feed_url("https://[64:ff9b::7f00:1]/nat64").is_err());
    assert!(validate_feed_url("https://localhost./pulse.json").is_err());
    assert!(validate_feed_url("https://rebind.attacker.example./webhook").is_err());
    assert!(validate_feed_url("https://sub.localhost/pulse.json").is_err());
    assert!(validate_feed_url("https://sub.localhost.localdomain/pulse.json").is_err());
    assert!(validate_feed_url("https://240.0.0.1/reserved").is_err());
    assert!(validate_feed_url("https://192.88.99.1/relay").is_err());
    assert!(validate_feed_url("https://[100::1]/discard").is_err());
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
                sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .await
                    .unwrap();
            } else if i == 3 {
                let body = r#"{"schemaVersion":1,"providers":[{"providerId":"codex","displayName":"Codex","latestResetId":"ev-2","latestResetAt":null,"resetType":null,"latestEventAt":null,"latestEventKind":null,"outageStatus":"operational","detailUrl":"https://quota-resets.com/providers/codex"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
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

    // When server responds 200 OK without an ETag header, stale ETag must be cleared
    let fourth = fetch_pulse_json_with_opts(&client, &url, etag.as_deref(), true)
        .await
        .unwrap();
    let PulseSyncOutcome::Updated { etag: cleared_etag, .. } = fourth else {
        panic!("expected updated on 4th fetch");
    };
    assert_eq!(cleared_etag, None);
    server_task.await.unwrap();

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

    // Verify DesktopEngine::sync_pulse_from_url clears pulse_etag on 200 OK without ETag header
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
    let next = vec![PulseProviderState {
        latest_reset_id: Some("ev-2".to_string()),
        ..claude_rss.clone()
    }];
    assert_eq!(detect_newly_reset_providers(&parsed, &next).len(), 1);
    assert_eq!(
        classify_cli_failure(Some(1), "", "Error: 401 unauthorized"),
        FailureClass::AuthRequired
    );
    assert!(matches!(
        get_adapter(ProviderId::Agy).parse_probe_stdout(
            "Models & Quota\nGEMINI MODELS\nFive Hour Limit Remaining\n0.0%\n"
        ),
        ProbeOutcome::UsageSnapshot { exhausted: true, .. }
    ));

    let clear_db = DbHandle::open_in_memory().unwrap();
    clear_db
        .append_log_record(&AuditLogRecord {
            account_id: None,
            provider_id: ProviderId::Agy,
            action: "probe",
            outcome: "ok",
            message: "probe ok",
            ..Default::default()
        })
        .unwrap();
    clear_db
        .append_log_record(&AuditLogRecord {
            account_id: None,
            provider_id: ProviderId::Agy,
            action: "warmup_sent",
            outcome: "ok",
            message: "warmup ok",
            ..Default::default()
        })
        .unwrap();
    assert_eq!(clear_db.clear_audit_logs("probe").unwrap(), 1);
    let remaining = clear_db.list_logs(10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].action, "warmup_sent");
    assert_eq!(clear_db.clear_audit_logs("all").unwrap(), 1);
    assert!(clear_db.list_logs(10).unwrap().is_empty());

    // Strategy templates CRUD: built-ins seeded, custom creation + sync updates bound accounts, bound template delete fails closed
    let initial_tpls = clear_db.list_templates().unwrap();
    assert_eq!(initial_tpls.iter().filter(|t| t.builtin).count(), 4);
    let custom_tpl = StrategyTemplateRecord {
        id: "custom:night".to_string(),
        name: "Night Shift".to_string(),
        builtin: false,
        modified: false,
        base_template: StrategyTemplate::WorkdayPrewarm,
        trigger_mode: TriggerMode::Auto,
        active_start_hhmm: "11:00".to_string(),
        active_end_hhmm: "23:00".to_string(),
        weekdays_only: false,
        scheduled_times: vec![],
        prompt_text: "hi".to_string(),
    };
    clear_db.upsert_template(&custom_tpl, true).unwrap();

    let mut bound_acc = make_account("c-bound", ProviderId::Claude);
    bound_acc.template_id = Some("custom:night".to_string());
    clear_db.upsert_account(&bound_acc).unwrap();

    let updated_tpl = StrategyTemplateRecord {
        active_start_hhmm: "12:00".to_string(),
        ..custom_tpl.clone()
    };
    clear_db.upsert_template(&updated_tpl, true).unwrap();
    let synced_acc = clear_db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "c-bound")
        .unwrap();
    assert_eq!(synced_acc.active_start_hhmm, "12:00");
    assert!(clear_db.delete_template("custom:night").is_err());
    assert!(clear_db.delete_template("preset:always_rolling").is_err());
    clear_db.delete_account("c-bound").unwrap();
    clear_db.delete_template("custom:night").unwrap();

    // Built-in preset (e.g., workday_prewarm) allows updating active hours & syncing bound accounts while remaining undeletable
    let workday = clear_db
        .list_templates()
        .unwrap()
        .into_iter()
        .find(|t| t.id == "preset:workday_prewarm")
        .unwrap();
    let updated_workday = StrategyTemplateRecord {
        active_start_hhmm: "09:00".to_string(),
        active_end_hhmm: "19:30".to_string(),
        ..workday
    };
    clear_db
        .upsert_template(
            &StrategyTemplateRecord {
                builtin: false,
                ..updated_workday
            },
            true,
        )
        .unwrap();
    let refreshed_workday = clear_db
        .list_templates()
        .unwrap()
        .into_iter()
        .find(|t| t.id == "preset:workday_prewarm")
        .unwrap();
    assert!(refreshed_workday.builtin);
    assert!(refreshed_workday.modified);
    assert_eq!(refreshed_workday.active_start_hhmm, "09:00");
    assert_eq!(refreshed_workday.active_end_hhmm, "19:30");
    assert!(clear_db.delete_template("preset:workday_prewarm").is_err());

    // Bind accounts, pause one, reset built-in preset to default, and verify sync + pause/resume + reorder
    let mut b1 = make_account("b1", ProviderId::Agy);
    b1.template_id = Some("preset:workday_prewarm".to_string());
    b1.active_start_hhmm = "09:00".to_string();
    b1.active_end_hhmm = "19:30".to_string();
    let mut b2 = make_account("b2", ProviderId::Agy);
    b2.template_id = Some("preset:workday_prewarm".to_string());
    b2.trigger_mode = TriggerMode::Paused;
    clear_db.upsert_account(&b1).unwrap();
    clear_db.upsert_account(&b2).unwrap();

    clear_db
        .reset_builtin_template("preset:workday_prewarm", true)
        .unwrap();
    let restored_workday = clear_db
        .list_templates()
        .unwrap()
        .into_iter()
        .find(|t| t.id == "preset:workday_prewarm")
        .unwrap();
    assert_eq!(restored_workday.name, "工作时段预热");
    assert!(!restored_workday.modified);
    assert_eq!(restored_workday.active_start_hhmm, "07:30");
    assert_eq!(restored_workday.active_end_hhmm, "21:30");

    // Existing DB still holding legacy hardcoded range in preset name automatically drops "(07:30–21:30)" on open
    {
        let legacy_tmp = tempfile::tempdir().unwrap();
        let legacy_path = legacy_tmp.path().join("legacy-tpl.db");
        let _ = DbHandle::open_file(&legacy_path).unwrap();
        let raw_conn = rusqlite::Connection::open(&legacy_path).unwrap();
        raw_conn
            .execute(
                "UPDATE strategy_templates SET name = '工作时段预热（07:30–21:30）' WHERE id = 'preset:workday_prewarm'",
                [],
            )
            .unwrap();
        drop(raw_conn);
        let migrated_db = DbHandle::open_file(&legacy_path).unwrap();
        let migrated_workday = migrated_db
            .list_templates()
            .unwrap()
            .into_iter()
            .find(|t| t.id == "preset:workday_prewarm")
            .unwrap();
        assert_eq!(migrated_workday.name, "工作时段预热");
        assert!(!migrated_workday.modified);
    }
    let accounts_after_reset = clear_db.list_accounts().unwrap();
    let b1_after = accounts_after_reset.iter().find(|a| a.id == "b1").unwrap();
    let b2_after = accounts_after_reset.iter().find(|a| a.id == "b2").unwrap();
    assert_eq!(b1_after.active_start_hhmm, "07:30");
    assert_eq!(b2_after.trigger_mode, TriggerMode::Paused);

    // Multi-select pause & resume + drag reorder persistence
    clear_db
        .set_accounts_paused(&["b1".to_string()], true)
        .unwrap();
    let paused_b1 = clear_db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "b1")
        .unwrap();
    assert_eq!(paused_b1.trigger_mode, TriggerMode::Paused);
    // Paused account scheduling returns Err("account_mode_manual_or_paused") cleanly without panicking
    assert_eq!(
        evaluate_auto_trigger(
            &paused_b1,
            TriggerMode::Auto,
            Utc::now(),
            &FixedOffset::east_opt(8 * 3600).unwrap(),
            |_| false,
        ),
        AutoDecision::Skip("account_mode_manual_or_paused")
    );
    clear_db
        .set_accounts_paused(&["b1".to_string(), "b2".to_string()], false)
        .unwrap();
    assert!(clear_db
        .list_accounts()
        .unwrap()
        .iter()
        .all(|a| a.trigger_mode == TriggerMode::Auto));

    clear_db
        .reorder_accounts(&["b2".to_string(), "b1".to_string()])
        .unwrap();
    let reordered_ids: Vec<String> = clear_db
        .list_accounts()
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    assert_eq!(reordered_ids, vec!["b2".to_string(), "b1".to_string()]);

    // Bug #6 regression tests: startup splash "not signed in" before prompt ready must NOT falsely mark AuthRequired,
    // substring numbers like 40129 must NOT trigger 401 auth failure, and single transient blip preserves session_healthy
    assert_eq!(
        classify_cli_failure(Some(1), "trace_id=40129 port=14030", "transient network error"),
        FailureClass::Transient
    );
    let agy_splash_then_ready = "Welcome to Antigravity CLI\nNot signed in. Launch the CLI without arguments to sign in.\n> Auto mode: Gemini 4 Hydrogen · low\n? for shortcuts\n";
    assert!(matches!(
        get_adapter(ProviderId::Agy).parse_probe_stdout(agy_splash_then_ready),
        ProbeOutcome::Failed(_)
    ));
    assert_ne!(
        decide_probe_step(
            "Not signed in.\nLaunch the CLI without arguments to sign in.",
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(3),
                ..Default::default()
            }
        ),
        ProbeStepAction::AuthAbort
    );

    let streak_tmp = tempfile::tempdir().unwrap();
    let streak_engine = DesktopEngine::new(
        Arc::new(DbHandle::open_in_memory().unwrap()),
        reqwest::Client::new(),
        streak_tmp.path().to_path_buf(),
    );
    let mut healthy_acc = make_account("h1", ProviderId::Agy);
    healthy_acc.session_healthy = true;
    healthy_acc.last_probe_at = Some(Utc::now().to_rfc3339());
    assert!(!streak_engine.record_auth_failure_and_should_invalidate(&healthy_acc));
    assert!(!streak_engine.record_auth_failure_and_should_invalidate(&healthy_acc));
    assert!(streak_engine.record_auth_failure_and_should_invalidate(&healthy_acc));
    streak_engine.reset_auth_failure_streak("h1");
    assert!(!streak_engine.record_auth_failure_and_should_invalidate(&healthy_acc));

    let unprobed_acc = make_account("u1", ProviderId::Agy);
    assert!(streak_engine.record_auth_failure_and_should_invalidate(&unprobed_acc));

    // Persistent JSONL audit log retains >300 entries across restarts and restores DB rows
    let log_tmp = tempfile::tempdir().unwrap();
    let db_path = log_tmp.path().join("desktop.db");
    {
        let file_db = DbHandle::open_file(&db_path).unwrap();
        file_db
            .append_log_record(&AuditLogRecord {
                account_id: Some("acc-1"),
                provider_id: ProviderId::Agy,
                action: "warmup_sent",
                outcome: "ok",
                message: "initial historical warmup",
                ..Default::default()
            })
            .unwrap();
        for idx in 0..320 {
            file_db
                .append_log_record(&AuditLogRecord {
                    account_id: Some("acc-1"),
                    provider_id: ProviderId::Agy,
                    action: "probe",
                    outcome: "ok",
                    message: &format!("probe-{idx}"),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    let jsonl_path = log_tmp.path().join("logs").join("audit-logs.jsonl");
    let jsonl_raw = std::fs::read_to_string(&jsonl_path).unwrap();
    assert_eq!(jsonl_raw.lines().count(), 321);
    assert!(jsonl_raw.contains("initial historical warmup"));

    // Wipe oldest rows in SQLite manually and re-open DbHandle to verify startup hydration restores from JSONL
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute("DELETE FROM audit_logs WHERE action = 'warmup_sent'", [])
            .unwrap();
    }
    let reopened = DbHandle::open_file(&db_path).unwrap();
    let balanced = reopened.list_logs(500).unwrap();
    assert!(
        balanced.iter().any(|e| e.action == "warmup_sent" && e.message == "initial historical warmup"),
        "expected warmup_sent restored from persistent JSONL log file"
    );
}
