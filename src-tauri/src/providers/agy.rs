use std::path::Path;

use serde_json::Value;

use crate::models::{AccountProfile, ProviderId, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, round_one_decimal, sanitized_prompt, CliInvocation, ProbeOutcome,
    ProbeSpec, ProbeTransport, ProviderAdapter,
};

pub struct AgyAdapter;

impl AgyAdapter {
    fn build_env_and_args(
        &self,
        account: &AccountProfile,
    ) -> Result<(Vec<(String, String)>, Vec<String>), String> {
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

        let mut min_5h: Option<f64> = None;
        let mut reset_5h: Option<String> = None;
        let mut min_weekly: Option<f64> = None;

        if let Some(groups) = val
            .pointer("/command/data/groups")
            .and_then(Value::as_array)
        {
            for group in groups {
                if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
                    for bucket in buckets {
                        let pct = bucket
                            .get("remaining_fraction")
                            .and_then(Value::as_f64)
                            .map(|f| round_one_decimal((f * 100.0).clamp(0.0, 100.0)));
                        let reset_time = bucket
                            .get("reset_time")
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        match bucket.get("window").and_then(Value::as_str) {
                            Some("5h") => {
                                if let Some(p) = pct {
                                    if min_5h.map(|m| p < m).unwrap_or(true) {
                                        min_5h = Some(p);
                                        if reset_time.is_some() {
                                            reset_5h = reset_time;
                                        }
                                    }
                                }
                            }
                            Some("weekly") => {
                                if let Some(p) = pct {
                                    if min_weekly.map(|m| p < m).unwrap_or(true) {
                                        min_weekly = Some(p);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        let exhausted = val
            .get("exhausted")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| min_5h.map(|p| p <= 0.1).unwrap_or(false));

        let summary = match (min_5h, min_weekly) {
            (Some(p5), Some(pw)) => format!("5h 剩余 {p5:.1}% · 周剩余 {pw:.1}%"),
            (Some(p5), None) => format!("5h 剩余 {p5:.1}%"),
            (None, Some(pw)) => format!("周剩余 {pw:.1}%"),
            (None, None) => val
                .get("response")
                .and_then(Value::as_str)
                .unwrap_or(trimmed)
                .chars()
                .take(160)
                .collect(),
        };

        ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent: min_5h,
            weekly_remaining_percent: min_weekly,
            next_reset_at: reset_5h,
            summary,
        }
    }
}
