use quota_resets_desktop_lib::models::{
    AccountProfile, ProviderId, StrategyTemplate, TriggerMode,
};

pub fn make_account(id: &str, provider_id: ProviderId) -> AccountProfile {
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
