mod common;

use chrono::{Duration, TimeZone, Utc};
use common::make_account;
use quota_resets_desktop_lib::models::{ProviderId, QuotaBucketInfo, WindowStatus};
use quota_resets_desktop_lib::providers::codex::is_codex_bucket_unstarted;
use quota_resets_desktop_lib::providers::{
    classify_cli_failure, get_adapter, FailureClass, ProbeOutcome,
};
use quota_resets_desktop_lib::scheduler::{evaluate_account_window, should_trigger_group_bucket};
use quota_resets_desktop_lib::vt_screen::VtScreen;

#[test]
fn claude_codex_and_failure_classification_handle_boundaries_accurately() {
    let claude = get_adapter(ProviderId::Claude);
    let (email, tier) = claude.parse_identity_stdout(
        r#"{"loggedIn":true,"account":{"email":"alice@example.com","subscriptionType":"claude_max"}}"#,
    );
    assert_eq!(email.as_deref(), Some("alice@example.com"));
    assert_eq!(tier.as_deref(), Some("Claude Max"));

    // 1) Weekly cross-day reset ("Dec 14 at 10am") & Extra usage reset MUST NOT overwrite 5h session reset,
    //    and "remaining" takes precedence over generic "used" keyword
    let future_date = Utc::now() + Duration::days(3);
    let month_short = future_date.format("%b %e").to_string();
    let claude_screen = format!(
        "\x1b[2J\x1b[1;1HCurrent session\r\n  [████░░░░] 42% used\r\nCurrent week (all models)\r\n  Quota used: 85% remaining\r\n  Resets {month_short} at 10am\r\nExtra usage\r\n  $5.00 spent\r\n  Resets in 1h\r\n"
    );
    match claude.parse_probe_stdout(&claude_screen) {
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
            // Extra usage reset MUST NOT leak into 5h session next_reset_at
            assert_eq!(next_reset_at, None);
            let weekly_reset = quota_groups[0].weekly.as_ref().unwrap().reset_at.as_deref().unwrap();
            let wr_dt = chrono::DateTime::parse_from_rfc3339(weekly_reset).unwrap().with_timezone(&Utc);
            assert!((wr_dt - Utc::now()).num_hours() > 24);
        }
        other => panic!("unexpected claude probe: {other:?}"),
    }

    assert!(matches!(
        claude.parse_probe_stdout("\x1b[31mNot logged in · Please run /login\x1b[0m"),
        ProbeOutcome::AuthRequired(_)
    ));

    // Startup banner mentioning "not logged in" does NOT mask a valid rendered quota screen,
    // and standalone time ("Resets 6pm") + weekday ("Resets Thu 6pm") + "remaining quota used" precedence all resolve cleanly
    let banner_plus_valid = "Not logged in note on setup\nCurrent session\n  remaining quota used: 75% left\n  Resets 6pm\nCurrent week\n  25% used\n  Resets Thu 6pm\n";
    match claude.parse_probe_stdout(banner_plus_valid) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            weekly_remaining_percent,
            next_reset_at,
            quota_groups,
            ..
        } => {
            assert_eq!(remaining_percent, Some(75.0));
            assert_eq!(weekly_remaining_percent, Some(75.0));
            assert!(next_reset_at.is_some());
            assert!(quota_groups[0].weekly.as_ref().unwrap().reset_at.is_some());
        }
        other => panic!("valid metrics must supersede banner text: {other:?}"),
    }

    // Same-day earlier month+day ("Resets <today> 00:00") wraps forward to next year (strictly future)
    let past_today = chrono::Local::now() - chrono::Duration::minutes(5);
    let past_day_screen = format!(
        "Current week (all models)\n  50% used\n  Resets {} at {}\n",
        past_today.format("%b %e"),
        past_today.format("%H:%M")
    );
    match claude.parse_probe_stdout(&past_day_screen) {
        ProbeOutcome::UsageSnapshot { quota_groups, .. } => {
            let wr = quota_groups[0].weekly.as_ref().unwrap().reset_at.as_deref().unwrap();
            let wr_dt = chrono::DateTime::parse_from_rfc3339(wr).unwrap().with_timezone(&Utc);
            assert!(wr_dt > Utc::now());
        }
        other => panic!("same-day past clock must roll forward: {other:?}"),
    }

    // 2) Codex app-server & warmup usage must NOT double-count cached_input_tokens
    let codex = get_adapter(ProviderId::Codex);
    let rpc_ndjson = concat!(
        r#"{"jsonrpc":"2.0","id":1,"result":{"userAgent":"codex/1.0"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"result":{"rateLimits":{"primary":{"usedPercent":18.5,"resetsAt":1893456000},"secondary":{"usedPercent":30.0,"resetsAt":1894060800}}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"result":{"account":{"type":"chatgpt","email":"dev@openai.test","planType":"plus"},"requiresOpenaiAuth":false}}"#,
        "\n"
    );
    match codex.parse_probe_stdout(rpc_ndjson) {
        ProbeOutcome::UsageSnapshot {
            remaining_percent,
            weekly_remaining_percent,
            account_email,
            plan_tier,
            ..
        } => {
            assert_eq!(remaining_percent, Some(81.5));
            assert_eq!(weekly_remaining_percent, Some(70.0));
            assert_eq!(account_email.as_deref(), Some("dev@openai.test"));
            assert_eq!(plan_tier.as_deref(), Some("ChatGPT Plus"));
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
    assert_eq!(codex_tokens.total_tokens, Some(26));

    // Codex non-JSON & RPC error auth detection
    assert!(matches!(
        codex.parse_probe_stdout("HTTP 403 Forbidden: expired token"),
        ProbeOutcome::AuthRequired(_)
    ));
    assert!(matches!(
        codex.parse_probe_stdout(r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32001,"message":"authentication failed"}}"#),
        ProbeOutcome::AuthRequired(_)
    ));

    // Codex ChatGPT Free sliding resetsAt + natural calendar month (28/29/30/31d) + 30s grace checks
    let fixed_now = Utc.with_ymd_and_hms(2026, 12, 7, 8, 0, 0).unwrap();
    let plus_25s = (fixed_now + Duration::seconds(25)).to_rfc3339();
    let plus_31s = (fixed_now + Duration::seconds(31)).to_rfc3339();
    let month_28d = (fixed_now + Duration::days(28)).to_rfc3339();
    let month_29d = (fixed_now + Duration::days(29)).to_rfc3339();
    let month_31d = (fixed_now + Duration::days(31)).to_rfc3339();
    let active_countdown = (fixed_now + Duration::days(29) + Duration::hours(12)).to_rfc3339();
    assert!(is_codex_bucket_unstarted(100.0, Some(&plus_25s), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(100.0, Some(&plus_31s), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(99.5, Some(&plus_25s), 43_200, fixed_now));
    assert!(is_codex_bucket_unstarted(100.0, Some(&month_28d), 43_200, fixed_now));
    assert!(is_codex_bucket_unstarted(100.0, Some(&month_29d), 43_200, fixed_now));
    assert!(is_codex_bucket_unstarted(100.0, Some(&month_31d), 43_200, fixed_now));
    assert!(!is_codex_bucket_unstarted(100.0, Some(&active_countdown), 43_200, fixed_now));

    let bucket_25s = QuotaBucketInfo {
        id: "codex-5h".to_string(),
        label: "30d".to_string(),
        remaining_percent: 100.0,
        reset_at: Some(plus_25s.clone()),
        unstarted: false,
        window_duration_minutes: Some(43_200),
    };
    let bucket_31s = QuotaBucketInfo {
        reset_at: Some(plus_31s),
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

    // 3) Failure classifier ignores workspace path containing "quota" and trace IDs containing "429"/"401",
    //    routes trust errors to SelfHealable, and 403 verification/location errors to Retryable (not permanent AuthRequired)
    assert_eq!(
        classify_cli_failure(
            Some(1),
            "",
            "Failed reading /Users/alice/.quota-resets-desktop/sandbox trace_id=14290 port=40129"
        ),
        FailureClass::Retryable
    );
    assert_eq!(
        classify_cli_failure(
            Some(1),
            "",
            "Claude Code didn't start because this folder isn't trusted."
        ),
        FailureClass::SelfHealable
    );
    assert_eq!(
        classify_cli_failure(
            Some(3),
            "",
            r#"AGY_ERROR: {"short_error":"PERMISSION_DENIED (code 403): Verify your account to continue.","error_code":403}"#
        ),
        FailureClass::Retryable
    );
    assert_eq!(
        classify_cli_failure(Some(1), "", "HTTP 429 too many requests: quota exceeded"),
        FailureClass::RateLimited
    );
    assert_eq!(
        classify_cli_failure(Some(1), "", "Error: 401 unauthorized"),
        FailureClass::AuthRequired
    );
    assert_eq!(
        classify_cli_failure(Some(1), "", "Error: Unauthorized"),
        FailureClass::AuthRequired
    );
    assert_eq!(
        classify_cli_failure(Some(1), "", "HTTP 403 Forbidden: expired token"),
        FailureClass::AuthRequired
    );
}

#[test]
fn agy_parser_and_vt_screen_handle_tui_edge_cases() {
    let agy = get_adapter(ProviderId::Agy);
    let agy_tui_screen = concat!(
        "Welcome to the Antigravity CLI. You are currently not signed in.\n",
        "\x1b[2;1H└ Models & Quota\n",
        "  Account: user@example.com\n",
        "│ GEMINI MODELS │\n",
        "  Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen\n",
        "  Weekly Limit Remaining\n",
        "    [███████████████████████████████████░░░░░░░░░░░░░░░] ...69.46%\n",
        "    Refreshes in 6d 7h2m\n",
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
            quota_groups,
            ..
        } => {
            assert!(!exhausted);
            assert_eq!(remaining_percent, Some(99.35));
            assert_eq!(weekly_remaining_percent, Some(14.88));
            assert_eq!(quota_groups.len(), 2);
            assert_eq!(quota_groups[0].group_name, "Gemini Models");
            assert_eq!(quota_groups[0].weekly.as_ref().unwrap().remaining_percent, 69.46);
            assert!(quota_groups[1].five_hour.as_ref().unwrap().unstarted);
        }
        other => panic!("unexpected agy TUI probe: {other:?}"),
    }

    // Group headers without any parsed percentage buckets must fail cleanly rather than vacuous exhaustion
    assert!(matches!(
        agy.parse_probe_stdout("Models & Quota\nGEMINI MODELS\n  Weekly Limit Remaining\n"),
        ProbeOutcome::Failed(_)
    ));

    // Strictly < 1.0% marks exhausted for both weekly and 5h; 1.00% remains usable (warn only)
    let zoe_depleted = concat!(
        "Models & Quota\nGEMINI MODELS\n",
        "  Weekly Limit Remaining\n    [░░] 0.99%\n    Refreshes in 5d 16h 50m\n",
        "  Five Hour Limit Remaining\n    [██] 69.27%\n    Refreshes in 2h 33m\n",
    );
    assert!(matches!(
        agy.parse_probe_stdout(zoe_depleted),
        ProbeOutcome::UsageSnapshot { exhausted: true, weekly_remaining_percent: Some(0.99), .. }
    ));
    assert!(matches!(
        agy.parse_probe_stdout(&zoe_depleted.replace("0.99%", "1.00%")),
        ProbeOutcome::UsageSnapshot { exhausted: false, weekly_remaining_percent: Some(1.0), .. }
    ));
    let five_h_depleted = concat!(
        "Models & Quota\nGEMINI MODELS\n",
        "  Weekly Limit Remaining\n    [██] 50.00%\n    Refreshes in 5d 16h 50m\n",
        "  Five Hour Limit Remaining\n    [░░] 0.99%\n    Refreshes in 2h 33m\n",
    );
    assert!(matches!(
        agy.parse_probe_stdout(five_h_depleted),
        ProbeOutcome::UsageSnapshot { exhausted: true, remaining_percent: Some(0.99), .. }
    ));
    assert!(matches!(
        agy.parse_probe_stdout(&five_h_depleted.replace("0.99%", "1.00%")),
        ProbeOutcome::UsageSnapshot { exhausted: false, remaining_percent: Some(1.0), .. }
    ));

    // Banner lines like (v1.5.25) or (1-11 of 30 lines) do NOT clobber Google AI Ultra
    let banner_screen = concat!(
        "Antigravity CLI 1.5.25\nuser@example.com\n(v1.5.25)\nModels & Quota\n",
        "GEMINI MODELS\nFive Hour Limit Remaining\n98.4%\n(1–11 of 30 lines)\n(Google AI Ultra)\n",
    );
    match agy.parse_probe_stdout(banner_screen) {
        ProbeOutcome::UsageSnapshot { plan_tier, remaining_percent, .. } => {
            assert_eq!(plan_tier.as_deref(), Some("Google AI Ultra"));
            assert_eq!(remaining_percent, Some(98.4));
        }
        other => panic!("unexpected banner screen: {other:?}"),
    }

    // Weekly 100.00% without Refreshes in marks weekly.unstarted = true; with Refreshes in marks unstarted = false
    let agy_weekly_unstarted = concat!(
        "Models & Quota\n",
        "CLAUDE AND GPT MODELS\n",
        "  Weekly Limit Remaining\n    [████] 100.00%\n",
        "  Five Hour Limit Remaining\n    [████] 100.00%\n",
    );
    match agy.parse_probe_stdout(agy_weekly_unstarted) {
        ProbeOutcome::UsageSnapshot { quota_groups, .. } => {
            assert!(quota_groups[0].weekly.as_ref().unwrap().unstarted);
            assert!(quota_groups[0].five_hour.as_ref().unwrap().unstarted);
        }
        other => panic!("unexpected agy weekly unstarted probe: {other:?}"),
    }
    let agy_weekly_started = concat!(
        "Models & Quota\n",
        "CLAUDE AND GPT MODELS\n",
        "  Weekly Limit Remaining\n    [████] 100.00%\n    Refreshes in 6d 23h 58m\n",
        "  Five Hour Limit Remaining\n    [████] 100.00%\n    Refreshes in 4h 58m\n",
    );
    match agy.parse_probe_stdout(agy_weekly_started) {
        ProbeOutcome::UsageSnapshot { quota_groups, .. } => {
            assert!(!quota_groups[0].weekly.as_ref().unwrap().unstarted);
            assert!(!quota_groups[0].five_hour.as_ref().unwrap().unstarted);
        }
        other => panic!("unexpected agy weekly started probe: {other:?}"),
    }
    // AGY full-cycle Refreshes in (7d 0h 0m / 6d 23h 59m / 4h 59m) at 100.00% marks unstarted = true
    let agy_weekly_full_cycle = concat!(
        "Models & Quota\n",
        "GEMINI MODELS\n",
        "  Weekly Limit Remaining\n    [████] 100.00%\n    Refreshes in 6d 23h 59m\n",
        "  Five Hour Limit Remaining\n    [████] 100.00%\n    Refreshes in 4h 59m\n",
    );
    match agy.parse_probe_stdout(agy_weekly_full_cycle) {
        ProbeOutcome::UsageSnapshot { quota_groups, .. } => {
            assert!(quota_groups[0].weekly.as_ref().unwrap().unstarted);
            assert!(quota_groups[0].five_hour.as_ref().unwrap().unstarted);
        }
        other => panic!("unexpected agy full-cycle unstarted probe: {other:?}"),
    }

    // Transient "not signed in" waits past 6s (aborts at >=10s) to avoid false auth warnings
    use quota_resets_desktop_lib::pty_auth::{decide_probe_step, ProbeStepAction, ProbeStepState};
    assert_eq!(
        decide_probe_step(
            "You are currently not signed in.",
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(7),
                ..Default::default()
            }
        ),
        ProbeStepAction::Wait
    );
    assert_eq!(
        decide_probe_step(
            "You are currently not signed in.",
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(11),
                ..Default::default()
            }
        ),
        ProbeStepAction::AuthAbort
    );

    // AGY group slug resolution maps default Gemini model ONLY to gemini-models (never locking Claude group)
    let mut agy_multi = make_account("agy-multi", ProviderId::Agy);
    assert_eq!(
        agy.resolve_target_group_slug(&agy_multi, None).as_deref(),
        Some("gemini-models")
    );
    assert_eq!(
        agy.resolve_target_group_slug(&agy_multi, Some("claude-sonnet-5-5-low")).as_deref(),
        Some("claude-and-gpt-models")
    );
    agy_multi.quota_groups = vec![];
    assert_eq!(
        agy.resolve_target_group_slug(&agy_multi, None).as_deref(),
        Some("gemini-models")
    );

    // VtScreen: Ink overwrite, Kitty `\x1b[<u` ignored, DCS/APC/PM & double-ESC stripped, VPA `d` & reverse index `\x1bM`
    let mut vt = VtScreen::new(40, 120);
    vt.feed_str(concat!(
        "\x1b[2J\x1b[1;1H└ Models & Quota\r\n",
        "GEMINI MODELS\r\n",
        "  Five Hour Limit Remaining\r\n",
        "    [████████] 60.20%\r\n",
        "\x1b[4d\x1b[19G15%\r\n",
        // Reverse index moves cursor back up to line 3 (Wait: line 4 -> \x1bM -> line 3) + Kitty + DCS/APC/PM + \x1b\x1b\\
        "\x1b[<u\x1bPignored-dcs\x1b\x1b\\\x1b_ignored-apc\x1b\\\x1b^ignored-pm\x1b\\",
        "\x1bM\x1b[32G(ok)\r\n\r\n",
        "  Account: az@example.com\r\n",
    ));
    let rendered = vt.render_text();
    assert!(!rendered.contains("ignored-dcs"));
    assert!(!rendered.contains("ignored-apc"));
    assert!(!rendered.contains("ignored-pm"));
    assert!(rendered.contains("60.15%"));
    assert!(rendered.contains("(ok)"));
    assert!(rendered.contains("az@example.com"));
}
