use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, QuotaBucketInfo, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, round_one_decimal, sanitized_prompt, CliInvocation, ProbeOutcome,
    ProbeSpec, ProbeTransport, ProviderAdapter,
};

pub struct AgyAdapter;

type AgyEnvAndArgs = (Vec<(String, String)>, Vec<String>);

fn is_safe_model_id(raw: &str) -> bool {
    !raw.is_empty()
        && !raw.starts_with('-')
        && raw.len() <= 80
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

impl AgyAdapter {
    fn build_env_and_args(&self, account: &AccountProfile) -> Result<AgyEnvAndArgs, String> {
        let mut env_vars = Vec::new();
        if let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? {
            // 为 AGY 跨平台（macOS + Windows）注入隔离主目录环境变量，避免不同账号覆盖默认凭证目录
            let dir_str = dir.to_string_lossy().into_owned();
            env_vars.push(("HOME".to_string(), dir_str.clone()));
            env_vars.push(("USERPROFILE".to_string(), dir_str));
            let appdata_roaming = dir.join("AppData").join("Roaming");
            let appdata_local = dir.join("AppData").join("Local");
            let _ = std::fs::create_dir_all(&appdata_roaming);
            let _ = std::fs::create_dir_all(&appdata_local);
            env_vars.push((
                "APPDATA".to_string(),
                appdata_roaming.to_string_lossy().into_owned(),
            ));
            env_vars.push((
                "LOCALAPPDATA".to_string(),
                appdata_local.to_string_lossy().into_owned(),
            ));
        }
        let mut extra_args = Vec::new();
        if let Some(ws) = account
            .workspace_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(valid_ws) = ensure_profile_dir_exists(ws)? {
                extra_args.push("--add-dir".to_string());
                extra_args.push(valid_ws.to_string_lossy().into_owned());
            }
        }
        Ok((env_vars, extra_args))
    }
}

fn infer_warmup_model_for_group(group_name: &str) -> Option<String> {
    let lower = group_name.to_ascii_lowercase();
    if lower.contains("claude") || lower.contains("gpt") || lower.contains("3p") {
        Some("claude-sonnet-5-5-low".to_string())
    } else {
        None
    }
}

fn normalize_agy_reset_time(raw: Option<&str>, now: DateTime<Utc>) -> (Option<String>, bool) {
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return (None, true);
    };
    let Ok(dt) = DateTime::parse_from_rfc3339(s) else {
        return (None, true);
    };
    let utc_dt = dt.with_timezone(&Utc);
    // AGY 对未开窗的 5h 配额桶返回 `1970-01-01T00:00:00Z`，视为未开始 (`reset_at = None`)
    if utc_dt.timestamp() <= 86_400 {
        return (None, true);
    }
    let expired = utc_dt <= now;
    (Some(utc_dt.to_rfc3339()), expired)
}

impl ProviderAdapter for AgyAdapter {
    fn provider_id(&self) -> ProviderId {
        ProviderId::Agy
    }

    fn supports_auto_warmup(&self) -> bool {
        true
    }

    fn isolation_env_var(&self) -> Option<&'static str> {
        Some("HOME (Isolated AGY Profile)")
    }

    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        self.build_warmup_command_for_model(account, sandbox_dir, None)
    }

    fn build_warmup_command_for_model(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
        model: Option<&str>,
    ) -> Result<CliInvocation, String> {
        let (env_vars, mut extra_args) = self.build_env_and_args(account)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        let mut args = vec![
            "-p".to_string(),
            prompt,
            "--disable-slash-commands".to_string(),
            "--effort".to_string(),
            "low".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--print-timeout".to_string(),
            "20s".to_string(),
        ];
        if let Some(model_id) = model.map(str::trim).filter(|m| is_safe_model_id(m)) {
            args.push("--model".to_string());
            args.push(model_id.to_string());
        }
        args.append(&mut extra_args);

        Ok(CliInvocation {
            program: "agy".to_string(),
            args,
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn parse_warmup_usage(&self, stdout: &str) -> TokenUsage {
        let val = serde_json::from_str::<Value>(stdout.trim())
            .ok()
            .or_else(|| {
                parse_json_lines_tail(stdout)
                    .into_iter()
                    .rev()
                    .find(|v| v.get("usage").is_some())
            });
        let Some(root) = val else {
            return TokenUsage::default();
        };
        let u = root.get("usage");
        let input = u.and_then(|obj| obj.get("input_tokens")).and_then(Value::as_u64);
        let output = u.and_then(|obj| obj.get("output_tokens")).and_then(Value::as_u64);
        let thinking = u
            .and_then(|obj| obj.get("thinking_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_read = u
            .and_then(|obj| obj.get("cache_read_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = u
            .and_then(|obj| obj.get("total_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| match (input, output) {
                (Some(i), Some(o)) => Some(i + o + thinking + cache_read),
                _ => None,
            });
        let cost_usd = root
            .get("total_cost_usd")
            .or_else(|| root.get("cost_usd"))
            .and_then(Value::as_f64);
        TokenUsage {
            input_tokens: input,
            output_tokens: output,
            total_tokens: total,
            cost_usd,
        }
    }

    fn build_auth_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        let (env_vars, _) = self.build_env_and_args(account)?;
        Ok(CliInvocation {
            program: "agy".to_string(),
            args: vec![],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn build_probe_spec(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<Option<ProbeSpec>, String> {
        let (env_vars, _) = self.build_env_and_args(account)?;
        Ok(Some(ProbeSpec {
            invocation: CliInvocation {
                program: "agy".to_string(),
                args: vec!["usage".to_string(), "--json".to_string()],
                env_vars,
                cwd: sandbox_dir.to_path_buf(),
            },
            transport: ProbeTransport::Argv,
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            return ProbeOutcome::Unsupported;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            let lower = trimmed.to_ascii_lowercase();
            if lower.contains("not logged in") || lower.contains("login") {
                return ProbeOutcome::AuthRequired(trimmed.chars().take(160).collect());
            }
            return ProbeOutcome::UsageSnapshot {
                exhausted: lower.contains("limit reached"),
                remaining_percent: None,
                weekly_remaining_percent: None,
                next_reset_at: None,
                account_email: None,
                plan_tier: None,
                quota_groups: Vec::new(),
                summary: trimmed.chars().take(160).collect(),
            };
        };

        if val.get("status").and_then(Value::as_str) == Some("ERROR") {
            let err_text = val
                .get("response")
                .and_then(Value::as_str)
                .unwrap_or("AGY usage error");
            let lower = err_text.to_ascii_lowercase();
            if lower.contains("auth") || lower.contains("login") {
                return ProbeOutcome::AuthRequired(err_text.to_string());
            }
            return ProbeOutcome::Failed(err_text.chars().take(160).collect());
        }

        let now = Utc::now();
        let mut quota_groups = Vec::new();
        let mut min_5h: Option<f64> = None;
        let mut soonest_future_5h_reset: Option<DateTime<Utc>> = None;
        let mut min_weekly: Option<f64> = None;

        if let Some(groups) = val
            .pointer("/command/data/groups")
            .and_then(Value::as_array)
        {
            for group in groups {
                let group_name = group
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Model Pool")
                    .to_string();
                let raw_desc = group
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let models_summary = raw_desc
                    .strip_prefix("Models within this group:")
                    .unwrap_or(raw_desc)
                    .trim()
                    .to_string();

                let mut five_hour: Option<QuotaBucketInfo> = None;
                let mut weekly: Option<QuotaBucketInfo> = None;

                if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
                    for bucket in buckets {
                        let Some(pct) = bucket
                            .get("remaining_fraction")
                            .and_then(Value::as_f64)
                            .map(|f| round_one_decimal((f * 100.0).clamp(0.0, 100.0)))
                        else {
                            continue;
                        };
                        let id = bucket
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let (norm_reset, expired_or_epoch0) = normalize_agy_reset_time(
                            bucket.get("reset_time").and_then(Value::as_str),
                            now,
                        );
                        match bucket.get("window").and_then(Value::as_str) {
                            Some("5h") => {
                                let unstarted = pct >= 99.9 && expired_or_epoch0;
                                if min_5h.map(|m| pct < m).unwrap_or(true) {
                                    min_5h = Some(pct);
                                }
                                if let Some(ref iso) = norm_reset {
                                    if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
                                        let u = dt.with_timezone(&Utc);
                                        if u > now
                                            && soonest_future_5h_reset
                                                .map(|cur| u < cur)
                                                .unwrap_or(true)
                                        {
                                            soonest_future_5h_reset = Some(u);
                                        }
                                    }
                                }
                                five_hour = Some(QuotaBucketInfo {
                                    id,
                                    label: "5h".to_string(),
                                    remaining_percent: pct,
                                    reset_at: norm_reset,
                                    unstarted,
                                });
                            }
                            Some("weekly") => {
                                if min_weekly.map(|m| pct < m).unwrap_or(true) {
                                    min_weekly = Some(pct);
                                }
                                weekly = Some(QuotaBucketInfo {
                                    id,
                                    label: "weekly".to_string(),
                                    remaining_percent: pct,
                                    reset_at: norm_reset,
                                    unstarted: false,
                                });
                            }
                            _ => {}
                        }
                    }
                }

                quota_groups.push(ModelQuotaGroup {
                    warmup_model: infer_warmup_model_for_group(&group_name),
                    group_name,
                    models_summary,
                    five_hour,
                    weekly,
                });
            }
        }

        let exhausted = val
            .get("exhausted")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| {
                !quota_groups.is_empty()
                    && quota_groups
                        .iter()
                        .filter_map(|g| g.five_hour.as_ref())
                        .all(|b| b.remaining_percent <= 0.1)
            });

        let summary = if !quota_groups.is_empty() {
            quota_groups
                .iter()
                .map(|g| {
                    let p5 = g
                        .five_hour
                        .as_ref()
                        .map(|b| {
                            if b.unstarted {
                                format!("{:.1}%(未开窗)", b.remaining_percent)
                            } else {
                                format!("{:.1}%", b.remaining_percent)
                            }
                        })
                        .unwrap_or_else(|| "--".to_string());
                    let pw = g
                        .weekly
                        .as_ref()
                        .map(|b| format!("{:.1}%", b.remaining_percent))
                        .unwrap_or_else(|| "--".to_string());
                    format!("{}: 5h {} / 周 {}", g.group_name, p5, pw)
                })
                .collect::<Vec<_>>()
                .join(" | ")
        } else {
            val.get("response")
                .and_then(Value::as_str)
                .unwrap_or(trimmed)
                .chars()
                .take(160)
                .collect()
        };

        let plan_tier = if quota_groups.len() > 1 {
            Some(format!("{} 个模型分档池", quota_groups.len()))
        } else {
            None
        };

        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent: min_5h,
            weekly_remaining_percent: min_weekly,
            next_reset_at: soonest_future_5h_reset.map(|d| d.to_rfc3339()),
            account_email: None,
            plan_tier,
            quota_groups,
            summary,
        }
    }
}
