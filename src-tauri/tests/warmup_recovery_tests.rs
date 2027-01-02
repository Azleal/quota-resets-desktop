mod common;

use std::sync::Arc;

use chrono::{Duration, FixedOffset, TimeZone, Utc};
use common::make_account;
use quota_resets_desktop_lib::db::DbHandle;
use quota_resets_desktop_lib::engine::DesktopEngine;
use quota_resets_desktop_lib::models::{
    ModelQuotaGroup, ProviderId, QuotaBucketInfo, ScopeBackoffState, StrategyTemplate, TriggerMode,
};
use quota_resets_desktop_lib::recovery::{
    compute_next_retry_outcome, is_scope_attempt_due, should_trip_account_circuit,
    ScopeAttemptGate, ACCOUNT_BACKOFF_SCOPE, HALF_OPEN_INTERVALS_MINS, RETRY_BACKOFF_MINS,
};
use quota_resets_desktop_lib::scheduler::{
    is_base_auto_permitted, is_five_hour_time_permitted, should_trigger_group_bucket,
};

#[test]
fn weekly_bypasses_template_time_gate_while_respecting_base_safety_gates() {
    let tz8 = FixedOffset::east_opt(8 * 3600).unwrap();
    let sun_night_utc = tz8.with_ymd_and_hms(2026, 12, 6, 2, 0, 0).unwrap().with_timezone(&Utc);
    let mon_night_utc = tz8.with_ymd_and_hms(2026, 12, 7, 2, 0, 0).unwrap().with_timezone(&Utc);

    let mut acc = make_account("agy-wk", ProviderId::Agy);
    acc.template = StrategyTemplate::WorkdayPrewarm;
    acc.active_start_hhmm = "07:30".to_string();
    acc.active_end_hhmm = "21:30".to_string();
    acc.weekdays_only = true;

    // Outside active hours & weekend: 5h time gate blocks, base auto gate allows (so weekly can open!)
    assert!(is_base_auto_permitted(&acc, TriggerMode::Auto).is_ok());
    assert_eq!(
        is_five_hour_time_permitted(&acc, TriggerMode::Auto, sun_night_utc, &tz8, |_| false),
        Err("weekend_quiet")
    );
    assert_eq!(
        is_five_hour_time_permitted(&acc, TriggerMode::Auto, mon_night_utc, &tz8, |_| false),
        Err("outside_active_hours")
    );

    // Base safety gates still block weekly opening on Paused / Manual / NotifyOnly / Broken / AuthRequired
    assert_eq!(
        is_base_auto_permitted(&acc, TriggerMode::Paused),
        Err("global_mode_blocked")
    );
    assert_eq!(
        is_base_auto_permitted(&acc, TriggerMode::Manual),
        Err("global_mode_blocked")
    );
    let mut manual_acc = acc.clone();
    manual_acc.trigger_mode = TriggerMode::Manual;
    assert_eq!(
        is_base_auto_permitted(&manual_acc, TriggerMode::Auto),
        Err("account_mode_manual_or_paused")
    );
    let mut notify_acc = acc.clone();
    notify_acc.template = StrategyTemplate::NotifyOnly;
    assert_eq!(
        is_base_auto_permitted(&notify_acc, TriggerMode::Auto),
        Err("account_mode_manual_or_paused")
    );
    let mut broken_acc = acc.clone();
    broken_acc.circuit_broken = true;
    assert_eq!(
        is_base_auto_permitted(&broken_acc, TriggerMode::Auto),
        Err("circuit_broken")
    );

    // Weekly bucket trigger parity with 5h: unstarted & recovery trigger; same-cycle jitter suppressed
    let unstarted_wk = QuotaBucketInfo {
        id: "wk".to_string(),
        label: "weekly".to_string(),
        remaining_percent: 100.0,
        reset_at: None,
        unstarted: true,
        window_duration_minutes: Some(10_080),
    };
    assert!(should_trigger_group_bucket(None, &unstarted_wk, mon_night_utc));

    let prev_used_wk = QuotaBucketInfo {
        remaining_percent: 14.62,
        reset_at: Some((mon_night_utc - Duration::minutes(5)).to_rfc3339()),
        unstarted: false,
        ..unstarted_wk.clone()
    };
    let curr_reset_wk = QuotaBucketInfo {
        remaining_percent: 100.0,
        reset_at: Some((mon_night_utc + Duration::days(7)).to_rfc3339()),
        unstarted: false,
        ..unstarted_wk.clone()
    };
    assert!(should_trigger_group_bucket(Some(&prev_used_wk), &curr_reset_wk, mon_night_utc));

    let prev_jitter = QuotaBucketInfo {
        remaining_percent: 99.0,
        ..curr_reset_wk.clone()
    };
    let curr_jitter = QuotaBucketInfo {
        remaining_percent: 99.9,
        ..curr_reset_wk
    };
    assert!(!should_trigger_group_bucket(Some(&prev_jitter), &curr_jitter, mon_night_utc));
}

#[test]
fn bounded_backoff_half_open_recovery_and_group_circuit_isolation_hold() {
    let now = Utc::now();
    let mut prev: Option<ScopeBackoffState> = None;

    // Retries 1..=4 follow [2, 5, 15, 30] min backoff without tripping circuit breaker
    for (idx, expected_mins) in RETRY_BACKOFF_MINS.iter().enumerate() {
        let tr = compute_next_retry_outcome(
            "agy-sk",
            "claude-and-gpt-models",
            prev.as_ref(),
            now,
            "403 Verify your account",
        );
        assert_eq!(tr.delay_minutes, *expected_mins);
        assert!(!tr.tripped_breaker);
        assert!(!tr.should_notify);
        assert_eq!(tr.next_state.consecutive_failures, (idx + 1) as u32);
        assert_eq!(
            is_scope_attempt_due(Some(&tr.next_state), None, now + Duration::seconds(30)),
            ScopeAttemptGate::BackoffWaiting
        );
        assert_eq!(
            is_scope_attempt_due(
                Some(&tr.next_state),
                None,
                now + Duration::minutes(*expected_mins + 1)
            ),
            ScopeAttemptGate::Allowed { is_half_open: false }
        );
        prev = Some(tr.next_state);
    }

    // 5th failure exhausts retries -> trips circuit breaker with 60m initial half-open & 1 notification
    let trip = compute_next_retry_outcome(
        "agy-sk",
        "claude-and-gpt-models",
        prev.as_ref(),
        now,
        "403 Verify your account",
    );
    assert!(trip.tripped_breaker);
    assert!(trip.should_notify);
    assert_eq!(trip.delay_minutes, HALF_OPEN_INTERVALS_MINS[0]);
    assert!(trip.next_state.circuit_broken);
    assert_eq!(
        is_scope_attempt_due(Some(&trip.next_state), None, now + Duration::minutes(10)),
        ScopeAttemptGate::CircuitWaiting
    );
    assert_eq!(
        is_scope_attempt_due(
            Some(&trip.next_state),
            None,
            now + Duration::minutes(HALF_OPEN_INTERVALS_MINS[0] + 1)
        ),
        ScopeAttemptGate::Allowed { is_half_open: true }
    );

    // Subsequent half-open failures escalate [120, 240, 360, 360] without notification spam
    let mut ho_prev = trip.next_state;
    for expected_ho in [120_i64, 240, 360, 360] {
        let next_ho = compute_next_retry_outcome(
            "agy-sk",
            "claude-and-gpt-models",
            Some(&ho_prev),
            now,
            "still failing",
        );
        assert!(next_ho.next_state.circuit_broken);
        assert!(!next_ho.should_notify);
        assert_eq!(next_ho.delay_minutes, expected_ho);
        ho_prev = next_ho.next_state;
    }

    // Multi-group isolation: breaking ONLY Claude group leaves Gemini & account operational
    let mut agy_acc = make_account("agy-sk", ProviderId::Agy);
    agy_acc.quota_groups = vec![
        ModelQuotaGroup {
            group_name: "Gemini Models".to_string(),
            ..Default::default()
        },
        ModelQuotaGroup {
            group_name: "Claude and GPT models".to_string(),
            ..Default::default()
        },
    ];
    assert!(!should_trip_account_circuit(&agy_acc, &[ho_prev.clone()]));
    let gemini_broken = ScopeBackoffState {
        scope_key: "gemini-models".to_string(),
        ..ho_prev.clone()
    };
    assert!(should_trip_account_circuit(&agy_acc, &[ho_prev, gemini_broken]));
    let acct_broken = ScopeBackoffState {
        scope_key: ACCOUNT_BACKOFF_SCOPE.to_string(),
        circuit_broken: true,
        account_id: "agy-sk".to_string(),
        consecutive_failures: 5,
        next_retry_at: Some((now + Duration::minutes(60)).to_rfc3339()),
        half_open_stage: 0,
        last_error: None,
        pending_reason: None,
        updated_at: now.to_rfc3339(),
    };
    assert!(should_trip_account_circuit(&agy_acc, &[acct_broken]));
}

#[tokio::test]
async fn backoff_state_db_lifecycle_snapshot_and_breaker_reset_work() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    let mut acc = make_account("agy-db", ProviderId::Agy);
    acc.isolation_dir = tmp.path().join("iso-1").to_string_lossy().into_owned();
    db.upsert_account(&acc).unwrap();

    let now = Utc::now();
    let future_ho = ScopeBackoffState {
        account_id: "agy-db".to_string(),
        scope_key: "claude-and-gpt-models".to_string(),
        consecutive_failures: 5,
        next_retry_at: Some((now + Duration::minutes(45)).to_rfc3339()),
        half_open_stage: 0,
        circuit_broken: true,
        last_error: Some("403 Verify".to_string()),
        pending_reason: Some("usage_probe_100pct_reset".to_string()),
        updated_at: now.to_rfc3339(),
    };
    db.upsert_backoff_state(&future_ho).unwrap();
    assert!(!db.has_due_half_open("agy-db", now));
    assert!(db.has_due_half_open("agy-db", now + Duration::minutes(46)));

    // Regression (Finding #1): healthy /usage probe on account with partial group circuit-break MUST NOT wipe group backoff_state
    let next_4h_str = (now + Duration::hours(4)).to_rfc3339();
    let now_str = now.to_rfc3339();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "agy-db",
        remaining_percent: Some(98.0),
        weekly_remaining_percent: Some(40.0),
        next_reset_at: Some(&next_4h_str),
        session_healthy: true,
        probed_at: &now_str,
        ..Default::default()
    })
    .unwrap();
    let preserved = db.list_backoff_states_for_account("agy-db").unwrap();
    assert_eq!(preserved.len(), 1);
    assert!(preserved[0].circuit_broken);
    assert_eq!(preserved[0].scope_key, "claude-and-gpt-models");

    // Account-level auth/rate breaker recovery via record_probe_result DOES clear backoff_state
    db.record_circuit_break("agy-db", "仍处于官方限流中，已熔断等待下次 Reset", true, true)
        .unwrap();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "agy-db",
        remaining_percent: Some(100.0),
        weekly_remaining_percent: Some(100.0),
        session_healthy: true,
        probed_at: &now_str,
        ..Default::default()
    })
    .unwrap();
    assert!(db.list_backoff_states_for_account("agy-db").unwrap().is_empty());

    // Re-insert for snapshot check
    db.upsert_backoff_state(&future_ho).unwrap();
    let engine = DesktopEngine::new(
        Arc::clone(&db),
        reqwest::Client::new(),
        tmp.path().join("sandbox"),
    );
    let snap = engine.build_dashboard_snapshot().unwrap();
    let view = snap.accounts.iter().find(|a| a.profile.id == "agy-db").unwrap();
    assert_eq!(view.backoff_states.len(), 1);
    assert_eq!(view.backoff_states[0].scope_key, "claude-and-gpt-models");
    assert!(view.backoff_states[0].circuit_broken);

    // Manual reset_circuit_breaker clears backoff_state too
    db.reset_circuit_breaker("agy-db").unwrap();
    assert!(db.list_backoff_states_for_account("agy-db").unwrap().is_empty());

    // Changing isolation_dir also wipes stale backoff_state
    db.upsert_backoff_state(&future_ho).unwrap();
    acc.isolation_dir = tmp.path().join("iso-2").to_string_lossy().into_owned();
    db.upsert_account(&acc).unwrap();
    assert!(db.list_backoff_states_for_account("agy-db").unwrap().is_empty());

    // Regression (Finding #2 & #10): due pending_reason retries even when prev==curr (100% with future reset_at & existing wk lock),
    // and clears stale backoff automatically if user already opened the bucket (<99%)
    let mut retry_acc = make_account("agy-retry", ProviderId::Agy);
    retry_acc.isolation_dir = String::new(); // Deterministic fail before spawn (no PATH dependency)
    let groups_100 = vec![ModelQuotaGroup {
        group_name: "Claude and GPT models".to_string(),
        models_summary: "Claude Sonnet 5.5".to_string(),
        warmup_model: Some("claude-sonnet-5-5-low".to_string()),
        five_hour: None,
        weekly: Some(QuotaBucketInfo {
            id: "wk".to_string(),
            label: "weekly".to_string(),
            remaining_percent: 100.0,
            reset_at: Some((now + Duration::days(7)).to_rfc3339()),
            unstarted: false,
            window_duration_minutes: Some(10_080),
        }),
    }];
    retry_acc.quota_groups = groups_100.clone();
    db.upsert_account(&retry_acc).unwrap();
    db.record_idempotency_lock("agy-retry:claude-and-gpt-models:wk:prev", "agy-retry")
        .unwrap();
    db.upsert_backoff_state(&ScopeBackoffState {
        account_id: "agy-retry".to_string(),
        scope_key: "claude-and-gpt-models".to_string(),
        consecutive_failures: 1,
        next_retry_at: Some((now + Duration::minutes(2)).to_rfc3339()),
        half_open_stage: 0,
        circuit_broken: false,
        last_error: Some("403 Verify".to_string()),
        pending_reason: Some("weekly_quota_reset".to_string()),
        updated_at: now.to_rfc3339(),
    })
    .unwrap();
    let settings = db.get_settings().unwrap();
    // Future retry_at waits cleanly
    let (trig_wait, err_wait) = engine
        .evaluate_and_run_group_warmups(None, &retry_acc, &settings, &groups_100, &groups_100, now)
        .await;
    assert!(!trig_wait && !err_wait);

    // Due retry_at fires attempt even with prev==curr, reset_at>now, and recent wk lock
    let (_, err_due) = engine
        .evaluate_and_run_group_warmups(
            None,
            &retry_acc,
            &settings,
            &groups_100,
            &groups_100,
            now + Duration::minutes(3),
        )
        .await;
    assert!(err_due, "due pending_reason must attempt retry even when bucket has reset_at");

    // If bucket already dropped <99% (manually opened) while account had circuit_broken=1,
    // due retry clears BOTH backoff_state (group + __account__) AND accounts.circuit_broken (no deadlock)
    db.upsert_backoff_state(&ScopeBackoffState {
        account_id: "agy-retry".to_string(),
        scope_key: quota_resets_desktop_lib::recovery::ACCOUNT_BACKOFF_SCOPE.to_string(),
        consecutive_failures: 5,
        next_retry_at: Some((now - Duration::minutes(1)).to_rfc3339()),
        half_open_stage: 0,
        circuit_broken: true,
        last_error: Some("stale".to_string()),
        pending_reason: Some("weekly_quota_reset".to_string()),
        updated_at: now.to_rfc3339(),
    })
    .unwrap();
    db.record_circuit_break("agy-retry", "[Claude and GPT models] 连续重试失败，已熔断待自动试探: 403", false, true)
        .unwrap();
    let mut retry_acc_broken = db.list_accounts().unwrap().into_iter().find(|a| a.id == "agy-retry").unwrap();
    let mut groups_used = groups_100;
    groups_used[0].weekly.as_mut().unwrap().remaining_percent = 95.0;
    retry_acc_broken.quota_groups = groups_used.clone();
    let (trig_used, err_used) = engine
        .evaluate_and_run_group_warmups(
            None,
            &retry_acc_broken,
            &settings,
            &groups_used,
            &groups_used,
            now + Duration::minutes(3),
        )
        .await;
    assert!(!trig_used && !err_used);
    assert!(db.list_backoff_states_for_account("agy-retry").unwrap().is_empty());
    let healed_retry = db.list_accounts().unwrap().into_iter().find(|a| a.id == "agy-retry").unwrap();
    assert!(!healed_retry.circuit_broken);
}

#[tokio::test]
async fn semantic_weekly_lock_pulse_fastpath_jitter_and_probe_decoupling_hold() {
    use quota_resets_desktop_lib::engine::should_run_readonly_probe;
    use quota_resets_desktop_lib::models::PulseProviderState;
    use quota_resets_desktop_lib::pulse::{
        compute_jittered_pulse_interval, detect_fresh_global_resets,
        BUILTIN_PULSE_FALLBACK_INTERVAL_SECS,
    };
    use quota_resets_desktop_lib::scheduler::{
        build_weekly_lock_key, has_weekly_bucket_transitioned, is_weekly_lock_blocking,
        should_trigger_group_bucket_with_hint,
    };

    // 1) Pulse interval is 5m (300s) with deterministic ±10s jitter bounds [290, 310]
    assert_eq!(BUILTIN_PULSE_FALLBACK_INTERVAL_SECS, 300);
    for seed in 0..100_u64 {
        let secs = compute_jittered_pulse_interval(seed);
        assert!((290..=310).contains(&secs), "unexpected jittered secs: {secs}");
    }
    assert_eq!(compute_jittered_pulse_interval(0), 290);
    assert_eq!(compute_jittered_pulse_interval(10), 300);
    assert_eq!(compute_jittered_pulse_interval(20), 310);

    // 2) Semantic weekly locks replace blind 7-day lock while preventing duplicates
    let now = Utc::now();
    let old_reset = now + Duration::days(5);
    let new_reset = now + Duration::days(7);
    let wk_old = QuotaBucketInfo {
        id: "wk".to_string(),
        label: "weekly".to_string(),
        remaining_percent: 100.0,
        reset_at: Some(old_reset.to_rfc3339()),
        unstarted: false,
        window_duration_minutes: Some(10_080),
    };
    let wk_new = QuotaBucketInfo {
        reset_at: Some(new_reset.to_rfc3339()),
        ..wk_old.clone()
    };
    let cyc_key = build_weekly_lock_key("acc", "gemini-models", &wk_old, now);
    // Short 2-min debounce blocks immediately back-to-back calls
    assert!(is_weekly_lock_blocking(
        Some(now - Duration::seconds(30)),
        Some((&cyc_key, now - Duration::seconds(30))),
        &wk_old,
        now,
        false,
        None,
        false
    ));
    // Same cycle lock blocks 30 min later (even without transition)
    assert!(is_weekly_lock_blocking(
        Some(now - Duration::minutes(30)),
        Some((&cyc_key, now - Duration::minutes(30))),
        &QuotaBucketInfo {
            reset_at: Some((old_reset + Duration::minutes(5)).to_rfc3339()),
            ..wk_old.clone()
        },
        now,
        false,
        None,
        false
    ));
    // Different cycle (2 days apart, mid-week official reset!) is NOT blocked by previous cycle lock
    assert!(!is_weekly_lock_blocking(
        Some(now - Duration::days(2)),
        Some((&cyc_key, now - Duration::days(2))),
        &wk_new,
        now,
        false,
        None,
        false
    ));
    // Legacy lock (no :cyc:) older than 2 min does NOT block a real reset
    assert!(!is_weekly_lock_blocking(
        Some(now - Duration::days(2)),
        None,
        &wk_new,
        now,
        false,
        None,
        false
    ));
    // Missing reset_at uses 6h bounded cooldown on :wk:ts:, bypassed on genuine transition or pulse_reset_id
    let ts_key = "acc:gemini-models:wk:ts:12345";
    let wk_no_reset = QuotaBucketInfo { reset_at: None, unstarted: true, ..wk_old.clone() };
    assert!(is_weekly_lock_blocking(
        Some(now - Duration::hours(1)),
        Some((ts_key, now - Duration::hours(1))),
        &wk_no_reset,
        now,
        false,
        None,
        false
    ));
    assert!(!is_weekly_lock_blocking(
        Some(now - Duration::hours(1)),
        Some((ts_key, now - Duration::hours(1))),
        &wk_no_reset,
        now,
        true,
        None,
        false
    ));
    assert!(!is_weekly_lock_blocking(
        Some(now - Duration::hours(1)),
        Some((ts_key, now - Duration::hours(1))),
        &wk_no_reset,
        now,
        false,
        Some("agy:ev-new"),
        false
    ));
    assert!(is_weekly_lock_blocking(
        Some(now - Duration::hours(1)),
        Some((ts_key, now - Duration::hours(1))),
        &wk_no_reset,
        now,
        false,
        Some("agy:ev-new"),
        true
    ));

    // 3) Weekly bucket transition catches official refill (99.5 -> 100 w/ pulse, 74.94 -> 100 same reset_at, 100 -> 100 rolled forward)
    let prev_995 = QuotaBucketInfo { remaining_percent: 99.5, ..wk_old.clone() };
    assert!(should_trigger_group_bucket_with_hint(Some(&prev_995), &wk_old, now, true));
    let prev_74 = QuotaBucketInfo { remaining_percent: 74.94, ..wk_old.clone() };
    assert!(should_trigger_group_bucket_with_hint(Some(&prev_74), &wk_old, now, false));
    assert!(has_weekly_bucket_transitioned(Some(&prev_74), &wk_old));
    assert!(should_trigger_group_bucket_with_hint(Some(&wk_old), &wk_new, now, false));
    assert!(!should_trigger_group_bucket_with_hint(
        Some(&QuotaBucketInfo { remaining_percent: 99.9, ..wk_old.clone() }),
        &QuotaBucketInfo { remaining_percent: 99.95, ..wk_old.clone() },
        now,
        false
    ));

    // 4) Pulse fresh-reset detection skips cold start, stale >24h, and regressed timestamps, and skips grok
    let agy_old = PulseProviderState {
        provider_id: "agy".to_string(),
        display_name: "Google Antigravity".to_string(),
        latest_reset_id: Some("agy:1".to_string()),
        latest_reset_at: Some((now - Duration::hours(5)).to_rfc3339()),
        reset_type: Some("regular".to_string()),
        latest_event_at: None,
        latest_event_kind: Some("reset".to_string()),
        outage_status: "operational".to_string(),
        detail_url: "https://quota-resets.com/providers/agy".to_string(),
    };
    let agy_new = PulseProviderState {
        latest_reset_id: Some("agy:2".to_string()),
        latest_reset_at: Some((now - Duration::minutes(2)).to_rfc3339()),
        ..agy_old.clone()
    };
    let agy_stale = PulseProviderState {
        latest_reset_id: Some("agy:old".to_string()),
        latest_reset_at: Some((now - Duration::hours(30)).to_rfc3339()),
        ..agy_old.clone()
    };
    let agy_regressed = PulseProviderState {
        latest_reset_id: Some("agy:reg".to_string()),
        latest_reset_at: Some((now - Duration::hours(6)).to_rfc3339()),
        ..agy_old.clone()
    };
    let grok_new = PulseProviderState {
        provider_id: "grok".to_string(),
        display_name: "xAI Grok".to_string(),
        latest_reset_id: Some("grok:2".to_string()),
        latest_reset_at: Some((now - Duration::minutes(1)).to_rfc3339()),
        ..agy_old.clone()
    };
    assert!(detect_fresh_global_resets(&[], std::slice::from_ref(&agy_new), now).is_empty());
    assert!(detect_fresh_global_resets(std::slice::from_ref(&agy_old), &[agy_stale], now).is_empty());
    assert!(detect_fresh_global_resets(std::slice::from_ref(&agy_old), &[agy_regressed], now).is_empty());
    let fresh = detect_fresh_global_resets(std::slice::from_ref(&agy_old), &[agy_new.clone(), grok_new], now);
    assert_eq!(fresh.len(), 2);

    let tmp = tempfile::tempdir().unwrap();
    let db = Arc::new(DbHandle::open_in_memory().unwrap());
    let engine = DesktopEngine::new(
        Arc::clone(&db),
        reqwest::Client::new(),
        tmp.path().join("sandbox"),
    );
    engine.enqueue_pulse_resets(&fresh, now);
    let pending = engine.load_pending_pulse_resets();
    assert!(pending.contains_key("agy"));
    assert!(!pending.contains_key("grok"), "grok must never enqueue automated probe/warmup");

    // 5) Read-only probe decoupling: Paused IS probed; circuit_broken && !exhausted probes every 5 min; Grok skipped
    let mut paused = make_account("p1", ProviderId::Agy);
    paused.trigger_mode = TriggerMode::Paused;
    assert!(should_run_readonly_probe(&paused, true, false, Some(now), now));
    assert!(!should_run_readonly_probe(&paused, false, false, None, now));
    let mut broken = make_account("b1", ProviderId::Agy);
    broken.circuit_broken = true;
    broken.exhausted = false;
    assert!(!should_run_readonly_probe(&broken, true, false, Some(now - Duration::seconds(60)), now));
    assert!(should_run_readonly_probe(&broken, true, false, Some(now - Duration::seconds(301)), now));
    assert!(should_run_readonly_probe(&broken, true, true, Some(now - Duration::seconds(10)), now));

    // 6) Probe failure counters propagate into AccountView and clear cleanly
    db.upsert_account(&paused).unwrap();
    engine.record_probe_failure("p1", "PTY modal timeout");
    engine.record_probe_failure("p1", "PTY modal timeout 2");
    let snap_fail = engine.build_dashboard_snapshot().unwrap();
    let view_fail = snap_fail.accounts.iter().find(|a| a.profile.id == "p1").unwrap();
    assert_eq!(view_fail.consecutive_probe_failures, 2);
    assert_eq!(view_fail.last_probe_error.as_deref(), Some("PTY modal timeout 2"));
    engine.clear_probe_failure("p1");
    let snap_ok = engine.build_dashboard_snapshot().unwrap();
    let view_ok = snap_ok.accounts.iter().find(|a| a.profile.id == "p1").unwrap();
    assert_eq!(view_ok.consecutive_probe_failures, 0);
    assert_eq!(view_ok.last_probe_error, None);
}
