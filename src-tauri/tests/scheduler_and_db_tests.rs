mod common;

use chrono::{Duration, FixedOffset, TimeZone, Utc};
use common::make_account;
use quota_resets_desktop_lib::db::{AuditLogRecord, DbHandle};
use quota_resets_desktop_lib::models::{
    ModelQuotaGroup, ProviderId, QuotaBucketInfo, StrategyTemplate, StrategyTemplateRecord,
    TokenUsage, TriggerMode, WindowStatus,
};
use quota_resets_desktop_lib::providers::get_adapter;
use quota_resets_desktop_lib::scheduler::{
    evaluate_account_window, evaluate_auto_trigger, matching_scheduled_slot,
    resolve_warmup_window_timestamps, should_trigger_after_probe, should_trigger_group_bucket,
    AutoDecision,
};

#[test]
fn scheduler_cross_midnight_vacuous_truth_and_30s_window_rules_hold() {
    let tz8 = FixedOffset::east_opt(8 * 3600).unwrap();
    let sun_morning_utc = tz8.with_ymd_and_hms(2026, 12, 6, 10, 0, 0).unwrap().with_timezone(&Utc);
    let mon_night_utc = tz8.with_ymd_and_hms(2026, 12, 7, 3, 0, 0).unwrap().with_timezone(&Utc);
    let mon_morning_utc = tz8.with_ymd_and_hms(2026, 12, 7, 9, 0, 0).unwrap().with_timezone(&Utc);
    let future_reset = (mon_morning_utc + Duration::hours(4)).to_rfc3339();

    assert!(!should_trigger_after_probe(
        Some(100.0),
        Some(85.0),
        Some(&future_reset),
        mon_morning_utc
    ));
    assert!(should_trigger_after_probe(Some(45.0), Some(100.0), None, mon_morning_utc));
    assert!(!should_trigger_after_probe(
        Some(100.0),
        Some(100.0),
        Some(&future_reset),
        mon_morning_utc
    ));

    // Group with ONLY weekly bucket (five_hour = None) must NOT vacuously mark account ReadyIdle
    let mut weekly_only = make_account("weekly-only", ProviderId::Claude);
    weekly_only.next_reset_at = Some(future_reset.clone());
    weekly_only.quota_groups = vec![ModelQuotaGroup {
        group_name: "Pool".to_string(),
        models_summary: "Sonnet".to_string(),
        warmup_model: None,
        five_hour: None,
        weekly: Some(QuotaBucketInfo {
            id: "w".to_string(),
            label: "weekly".to_string(),
            remaining_percent: 50.0,
            reset_at: Some(future_reset),
            unstarted: false,
            window_duration_minutes: Some(10_080),
        }),
    }];
    assert_eq!(
        evaluate_account_window(&weekly_only, mon_morning_utc).status,
        WindowStatus::ActiveCounting
    );

    // Exhausted stays ExhaustedWaiting even when reset_at elapsed
    let mut ex_acc = make_account("zoe-ex", ProviderId::Agy);
    ex_acc.exhausted = true;
    ex_acc.next_reset_at = Some((sun_morning_utc - Duration::minutes(2)).to_rfc3339());
    let past_eval = evaluate_account_window(&ex_acc, sun_morning_utc);
    assert_eq!(past_eval.status, WindowStatus::ExhaustedWaiting);
    assert_eq!(past_eval.remaining_seconds, Some(0));

    // Cross-midnight scheduled slot: 23:58 slot matched cleanly at 00:01 local time using yesterday's date key
    let mut cross_acc = make_account("cross-mid", ProviderId::Claude);
    cross_acc.template = StrategyTemplate::ScheduledTimes;
    cross_acc.scheduled_times = vec!["23:58".to_string()];
    let after_midnight = chrono::NaiveDate::from_ymd_opt(2026, 12, 8)
        .unwrap()
        .and_hms_opt(0, 1, 0)
        .unwrap();
    assert_eq!(
        matching_scheduled_slot(&cross_acc, after_midnight).as_deref(),
        Some("2026-12-07:23:58")
    );

    // Within 30.5s of existing next_reset_at (sub-second consistency across all 3 functions!), opens a fresh cycle
    let mut near_expiry = make_account("near-exp", ProviderId::Claude);
    let subsec_30 = mon_morning_utc + Duration::milliseconds(30_500);
    near_expiry.remaining_percent = Some(100.0);
    near_expiry.next_reset_at = Some(subsec_30.to_rfc3339());
    assert_eq!(evaluate_account_window(&near_expiry, mon_morning_utc).status, WindowStatus::ActiveCounting);
    let subsec_bucket = QuotaBucketInfo {
        remaining_percent: 100.0,
        reset_at: Some(subsec_30.to_rfc3339()),
        unstarted: false,
        ..Default::default()
    };
    assert!(!should_trigger_group_bucket(None, &subsec_bucket, mon_morning_utc));
    near_expiry.next_reset_at = Some((mon_morning_utc + Duration::seconds(20)).to_rfc3339());
    assert_eq!(evaluate_account_window(&near_expiry, mon_morning_utc).status, WindowStatus::ReadyIdle);
    let (start_new, next_new) = resolve_warmup_window_timestamps(&near_expiry, mon_morning_utc);
    assert_eq!(start_new, mon_morning_utc.to_rfc3339());
    assert_eq!(
        next_new.as_deref(),
        Some((mon_morning_utc + Duration::minutes(300)).to_rfc3339().as_str())
    );

    // Standard auto / workday / weekend / scheduled checks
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
    assert_eq!(
        evaluate_auto_trigger(&make_account("sun", ProviderId::Agy), TriggerMode::Auto, sun_morning_utc, &tz8, |_| false),
        AutoDecision::Skip("weekend_quiet")
    );
    assert!(get_adapter(ProviderId::Agy).supports_auto_warmup());

    // Group bucket recovery triggers on new cycle, suppresses same-cycle float jitter
    let old_reset = (mon_morning_utc + Duration::minutes(10)).to_rfc3339();
    let new_cycle_reset = (mon_morning_utc + Duration::hours(5)).to_rfc3339();
    let prev_used = QuotaBucketInfo {
        id: "0-5h".to_string(),
        label: "5h".to_string(),
        remaining_percent: 32.0,
        reset_at: Some(old_reset),
        unstarted: false,
        ..Default::default()
    };
    let curr_recovered = QuotaBucketInfo {
        remaining_percent: 100.0,
        reset_at: Some(new_cycle_reset.clone()),
        ..prev_used.clone()
    };
    assert!(should_trigger_group_bucket(Some(&prev_used), &curr_recovered, mon_morning_utc));
    let prev_jitter = QuotaBucketInfo {
        remaining_percent: 99.0,
        reset_at: Some(new_cycle_reset.clone()),
        ..prev_used.clone()
    };
    let curr_jitter = QuotaBucketInfo {
        remaining_percent: 99.9,
        reset_at: Some(new_cycle_reset),
        ..prev_used
    };
    assert!(!should_trigger_group_bucket(Some(&prev_jitter), &curr_jitter, mon_morning_utc));
}

#[test]
fn db_templates_log_hydration_gaps_wildcard_locks_and_probe_recovery_work() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("desktop.db");
    let db = DbHandle::open_file(&db_path).unwrap();

    // Expired next_reset_at is cleared when active non-full probe omits next_reset_at
    let now = Utc::now();
    let mut acc = make_account("acc_wild%1", ProviderId::Codex);
    acc.isolation_dir = tmp.path().join("iso-wild").to_string_lossy().into_owned();
    acc.next_reset_at = Some((now - Duration::minutes(5)).to_rfc3339());
    db.upsert_account(&acc).unwrap();
    let now_str = now.to_rfc3339();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "acc_wild%1",
        remaining_percent: Some(80.0),
        session_healthy: true,
        probed_at: &now_str,
        ..Default::default()
    })
    .unwrap();
    let after_probe = db.list_accounts().unwrap().into_iter().find(|a| a.id == "acc_wild%1").unwrap();
    assert_eq!(after_probe.next_reset_at, None);

    // Escaped LIKE prefix query prevents % and _ from matching unrelated accounts
    db.record_idempotency_lock("accXwildZ1:grp:1", "other").unwrap();
    assert_eq!(db.latest_lock_time_for_prefix("acc_wild%1:grp:").unwrap(), None);
    db.record_idempotency_lock("acc_wild%1:grp:2", "acc_wild%1").unwrap();
    assert!(db.latest_lock_time_for_prefix("acc_wild%1:grp:").unwrap().is_some());

    // Codex unstarted 43200m group keeps window_started_at = None and status = ReadyIdle
    let unstarted_30d_group = ModelQuotaGroup {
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
    let reset_30d_str = (now + Duration::minutes(43_200)).to_rfc3339();
    let now_str2 = now.to_rfc3339();
    db.record_probe_result(&quota_resets_desktop_lib::db_accounts::ProbeResultRecord {
        account_id: "acc_wild%1",
        remaining_percent: Some(100.0),
        next_reset_at: Some(&reset_30d_str),
        session_healthy: true,
        probed_at: &now_str2,
        plan_tier: Some("ChatGPT Free"),
        quota_groups: &[unstarted_30d_group],
        ..Default::default()
    })
    .unwrap();
    let stored_free = db.list_accounts().unwrap().into_iter().find(|a| a.id == "acc_wild%1").unwrap();
    assert_eq!(stored_free.window_duration_minutes, 43_200);
    assert_eq!(stored_free.window_started_at, None);
    assert_eq!(evaluate_account_window(&stored_free, now).status, WindowStatus::ReadyIdle);

    // JSONL middle-ID gap restoration across restarts (id=2 deleted while id=1 and id=3 remain)
    let usage = TokenUsage { input_tokens: Some(10), output_tokens: Some(5), total_tokens: Some(15), cost_usd: None };
    for idx in 1..=4 {
        db.append_log_record(&AuditLogRecord {
            account_id: Some("acc_wild%1"),
            provider_id: ProviderId::Codex,
            action: if idx == 2 { "warmup_sent" } else { "probe" },
            outcome: "ok",
            message: &format!("entry-{idx}"),
            usage: Some(&usage),
            ..Default::default()
        })
        .unwrap();
    }
    drop(db);
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn.execute("DELETE FROM audit_logs WHERE message = 'entry-2'", []).unwrap();
    }
    let reopened = DbHandle::open_file(&db_path).unwrap();
    let logs = reopened.list_logs(50).unwrap();
    assert!(logs.iter().any(|e| e.message == "entry-2"), "middle missing ID must hydrate from JSONL");

    // Templates CRUD, bound sync, paused preservation, and reorder
    let tpl = StrategyTemplateRecord {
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
    reopened.upsert_template(&tpl, true).unwrap();
    let mut bound = make_account("b1", ProviderId::Claude);
    bound.template_id = Some("custom:night".to_string());
    reopened.upsert_account(&bound).unwrap();
    reopened.set_accounts_paused(&["b1".to_string()], true).unwrap();
    reopened.upsert_template(&StrategyTemplateRecord { active_start_hhmm: "12:00".to_string(), ..tpl }, true).unwrap();
    let b1_after = reopened.list_accounts().unwrap().into_iter().find(|a| a.id == "b1").unwrap();
    let mut b2 = make_account("b2", ProviderId::Claude);
    b2.isolation_dir = tmp.path().join("iso-b2").to_string_lossy().into_owned();
    reopened.upsert_account(&b2).unwrap();
    reopened.reorder_accounts(&["b2".to_string(), "b1".to_string()]).unwrap();
    let ordered_ids: Vec<String> = reopened
        .list_accounts()
        .unwrap()
        .into_iter()
        .filter(|a| a.id == "b1" || a.id == "b2")
        .map(|a| a.id)
        .collect();
    assert_eq!(ordered_ids, vec!["b2".to_string(), "b1".to_string()]);
    assert_eq!(b1_after.active_start_hhmm, "12:00");
    assert_eq!(b1_after.trigger_mode, TriggerMode::Paused);
}
