use serde::{Deserialize, Serialize};

use crate::constants::WEBSITE_BASE_URL;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Claude,
    Codex,
    #[default]
    Agy,
    Grok,
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Grok => "grok",
        }
    }

    pub fn from_str_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "agy" => Some(Self::Agy),
            "grok" => Some(Self::Grok),
            _ => None,
        }
    }

    pub fn detail_url(self) -> String {
        format!("{WEBSITE_BASE_URL}/providers/{}", self.as_str())
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "OpenAI Codex",
            Self::Agy => "Google Antigravity",
            Self::Grok => "xAI Grok",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    Auto,
    Scheduled,
    Manual,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyTemplate {
    WorkdayPrewarm,
    AlwaysRolling,
    ScheduledTimes,
    NotifyOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowStatus {
    ActiveCounting,
    ReadyIdle,
    ExhaustedWaiting,
    FixedAuto,
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaBucketInfo {
    pub id: String,
    pub label: String,
    pub remaining_percent: f64,
    pub reset_at: Option<String>,
    pub unstarted: bool,
    #[serde(default)]
    pub window_duration_minutes: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelQuotaGroup {
    pub group_name: String,
    pub models_summary: String,
    pub warmup_model: Option<String>,
    pub five_hour: Option<QuotaBucketInfo>,
    pub weekly: Option<QuotaBucketInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrategyTemplateRecord {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    #[serde(default)]
    pub modified: bool,
    pub base_template: StrategyTemplate,
    pub trigger_mode: TriggerMode,
    pub active_start_hhmm: String,
    pub active_end_hhmm: String,
    pub weekdays_only: bool,
    pub scheduled_times: Vec<String>,
    pub prompt_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfile {
    pub id: String,
    pub provider_id: ProviderId,
    pub alias: String,
    pub isolation_dir: String,
    pub workspace_dir: Option<String>,
    pub account_email: Option<String>,
    pub plan_tier: Option<String>,
    pub quota_groups: Vec<ModelQuotaGroup>,
    #[serde(default)]
    pub template_id: Option<String>,
    pub trigger_mode: TriggerMode,
    pub template: StrategyTemplate,
    pub active_start_hhmm: String,
    pub active_end_hhmm: String,
    pub weekdays_only: bool,
    pub scheduled_times: Vec<String>,
    pub window_duration_minutes: u32,
    pub prompt_text: String,
    pub window_started_at: Option<String>,
    pub next_reset_at: Option<String>,
    pub exhausted: bool,
    pub remaining_percent: Option<f64>,
    pub weekly_remaining_percent: Option<f64>,
    pub session_healthy: bool,
    pub circuit_broken: bool,
    pub circuit_reason: Option<String>,
    pub last_warmup_at: Option<String>,
    pub last_probe_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeBackoffState {
    pub account_id: String,
    pub scope_key: String,
    pub consecutive_failures: u32,
    pub next_retry_at: Option<String>,
    pub half_open_stage: u32,
    pub circuit_broken: bool,
    pub last_error: Option<String>,
    #[serde(default)]
    pub pending_reason: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeBackoffView {
    pub scope_key: String,
    pub consecutive_failures: u32,
    pub max_retries: u32,
    pub next_retry_at: Option<String>,
    pub half_open_stage: u32,
    pub circuit_broken: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    #[serde(flatten)]
    pub profile: AccountProfile,
    pub status: WindowStatus,
    pub remaining_seconds: Option<i64>,
    pub supports_auto_warmup: bool,
    pub supports_auth_shell: bool,
    pub isolation_env_var: Option<String>,
    pub official_detail_url: String,
    pub auto_block_reason: Option<String>,
    #[serde(default)]
    pub backoff_states: Vec<ScopeBackoffView>,
    #[serde(default)]
    pub consecutive_probe_failures: u32,
    #[serde(default)]
    pub last_probe_error: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_quiet_start() -> String {
    "23:00".to_string()
}

fn default_quiet_end() -> String {
    "08:00".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub global_mode: TriggerMode,
    pub probe_interval_seconds: u64,
    pub os_notifications: bool,
    pub webhook_url: String,
    pub locale: String,
    pub theme: String,
    #[serde(default = "default_true")]
    pub telemetry_enabled: bool,
    #[serde(default = "default_true")]
    pub notify_on_critical: bool,
    #[serde(default = "default_true")]
    pub notify_on_pulse_reset: bool,
    #[serde(default = "default_true")]
    pub notify_on_warmup: bool,
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_hours_start: String,
    #[serde(default = "default_quiet_end")]
    pub quiet_hours_end: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            global_mode: TriggerMode::Auto,
            probe_interval_seconds: 60,
            os_notifications: true,
            webhook_url: String::new(),
            locale: "zh".to_string(),
            theme: "dark".to_string(),
            telemetry_enabled: true,
            notify_on_critical: true,
            notify_on_pulse_reset: true,
            notify_on_warmup: true,
            quiet_hours_enabled: false,
            quiet_hours_start: default_quiet_start(),
            quiet_hours_end: default_quiet_end(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulseProviderState {
    pub provider_id: String,
    pub display_name: String,
    pub latest_reset_id: Option<String>,
    pub latest_reset_at: Option<String>,
    pub reset_type: Option<String>,
    pub latest_event_at: Option<String>,
    pub latest_event_kind: Option<String>,
    pub outage_status: String,
    pub detail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulseResponsePayload {
    pub schema_version: u32,
    pub providers: Vec<PulseProviderState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogEntry {
    pub id: i64,
    pub created_at: String,
    pub account_id: Option<String>,
    pub provider_id: String,
    pub action: String,
    pub outcome: String,
    pub message: String,
    pub sent_prompt: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub remaining_percent: Option<f64>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSummary7d {
    pub warmups: u64,
    pub blocks: u64,
    pub probes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSnapshot {
    pub settings: AppSettings,
    pub accounts: Vec<AccountView>,
    pub templates: Vec<StrategyTemplateRecord>,
    pub pulses: Vec<PulseProviderState>,
    pub logs: Vec<AuditLogEntry>,
    #[serde(default)]
    pub log_summary_7d: Option<LogSummary7d>,
    pub log_file_path: Option<String>,
    pub last_pulse_sync_at: Option<String>,
    pub last_pulse_status: Option<String>,
}
