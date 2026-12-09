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
        updated_at: now.to_rfc3339(),
    };
    assert!(should_trip_account_circuit(&agy_acc, &[acct_broken]));
}

#[test]
fn backoff_state_db_lifecycle_snapshot_and_breaker_reset_work() {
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
        updated_at: now.to_rfc3339(),
    };
    db.upsert_backoff_state(&future_ho).unwrap();
    assert!(!db.has_due_half_open("agy-db", now));
    assert!(db.has_due_half_open("agy-db", now + Duration::minutes(46)));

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
}
