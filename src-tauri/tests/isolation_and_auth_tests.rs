mod common;

use common::make_account;
use quota_resets_desktop_lib::models::ProviderId;
use quota_resets_desktop_lib::providers::isolation::{
    ensure_account_isolation_paths, resolve_account_sandbox_dir, validate_profile_dir,
    LEAKY_HOST_AGENT_ENVS,
};
use quota_resets_desktop_lib::providers::{get_adapter, sanitized_prompt, ProbeTransport};
use quota_resets_desktop_lib::pty_auth::{decide_probe_step, ProbeStepAction, ProbeStepState};

#[test]
fn multi_account_isolation_and_auth_only_commands_enforce_boundaries() {
    assert!(validate_profile_dir("../escape").is_err());
    assert!(validate_profile_dir("relative/path").is_err());
    assert!(validate_profile_dir("/etc/passwd").is_err());
    assert!(validate_profile_dir("C:/Windows/System32").is_err());
    assert!(validate_profile_dir(r"\\?\C:\Windows\System32").is_err());
    assert!(validate_profile_dir("D:\\").is_err());
    assert!(validate_profile_dir("bad\0path").is_err());
    assert!(validate_profile_dir("~").is_err());
    assert!(validate_profile_dir("~/.claude").is_err());
    assert!(validate_profile_dir("~/./.claude").is_err());
    assert!(validate_profile_dir("~/.claude//sub").is_err());
    assert!(validate_profile_dir("~/.codex").is_err());
    assert!(validate_profile_dir("~/.gemini").is_err());
    assert!(validate_profile_dir("/tmp").is_err());
    assert!(validate_profile_dir("/var").is_err());
    assert!(validate_profile_dir("~\\profile-win").is_ok());

    #[cfg(unix)]
    {
        let sym_tmp = tempfile::tempdir().unwrap();
        let real_target = sym_tmp.path().join("real");
        std::fs::create_dir_all(&real_target).unwrap();
        let sym_path = sym_tmp.path().join("sym-iso");
        std::os::unix::fs::symlink(&real_target, &sym_path).unwrap();
        assert!(validate_profile_dir(&sym_path.to_string_lossy()).is_err());
    }

    assert_eq!(sanitized_prompt("-m evil\n\0"), "ok: -m evil");
    assert_eq!(sanitized_prompt("/clear"), "ok: /clear");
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
    assert!(claude_cmd.args.windows(2).any(|w| w == ["--model", "haiku"]));
    assert!(claude_cmd.args.windows(2).any(|w| w == ["--effort", "low"]));
    assert!(claude_cmd.args.contains(&"--no-session-persistence".to_string()));
    assert!(claude_cmd
        .env_vars
        .contains(&("CLAUDE_CONFIG_DIR".to_string(), claude_acc.isolation_dir.clone())));
    assert!(claude_cmd.env_vars.contains(&(
        "CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(),
        claude_acc.isolation_dir.clone()
    )));
    assert!(claude_cmd.env_vars.iter().any(|(k, _)| k == "XDG_STATE_HOME"));
    let claude_json_val: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(claude_dir.join(".claude.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(claude_json_val["hasCompletedOnboarding"], serde_json::json!(true));
    assert_eq!(
        claude_json_val["projects"][sandbox.to_string_lossy().as_ref()]["hasTrustDialogAccepted"],
        serde_json::json!(true)
    );

    // Self-heal repairs missing sandbox trust on existing .claude.json cleanly, and returns Ok(false) when already trusted
    std::fs::write(claude_dir.join(".claude.json"), "{\"hasCompletedOnboarding\":true}\n").unwrap();
    assert!(claude_adapter
        .try_self_heal(&claude_acc, &sandbox, "folder isn't trusted")
        .unwrap());
    assert!(!claude_adapter
        .try_self_heal(&claude_acc, &sandbox, "folder isn't trusted")
        .unwrap());
    let healed_claude_json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(claude_dir.join(".claude.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        healed_claude_json["projects"][sandbox.to_string_lossy().as_ref()]["hasTrustDialogAccepted"],
        serde_json::json!(true)
    );
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"ANTHROPIC_API_KEY"));
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"ANTHROPIC_AUTH_TOKEN"));
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"OPENAI_BASE_URL"));
    assert!(LEAKY_HOST_AGENT_ENVS.contains(&"XDG_CONFIG_HOME"));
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
    assert!(matches!(claude_probe.transport, ProbeTransport::PtySlashCommand { .. }));

    let codex_dir = tmp.path().join("codex-2");
    let mut codex_acc = make_account("codex-2", ProviderId::Codex);
    codex_acc.isolation_dir = codex_dir.to_string_lossy().into_owned();
    codex_acc.prompt_text = "--flag-like".to_string();
    let codex_adapter = get_adapter(ProviderId::Codex);
    let codex_cmd = codex_adapter.build_warmup_command(&codex_acc, &sandbox).unwrap();
    assert!(codex_cmd.args.contains(&"--json".to_string()));
    assert!(codex_cmd
        .args
        .windows(2)
        .any(|w| w == ["-c", "model_reasoning_effort=\"low\""]));
    assert!(codex_cmd.args.contains(&"--".to_string()));
    assert!(codex_cmd
        .env_vars
        .contains(&("CODEX_HOME".to_string(), codex_acc.isolation_dir.clone())));
    assert!(codex_cmd.env_vars.iter().any(|(k, _)| k == "XDG_CONFIG_HOME"));
    let codex_cfg = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(codex_cfg.contains("cli_auth_credentials_store = \"file\""));

    // Top-level existing "keyring" must be replaced in place (no duplicate key)
    std::fs::write(
        codex_dir.join("config.toml"),
        "cli_auth_credentials_store = \"keyring\"\n[features]\nfoo = true\n",
    )
    .unwrap();
    let _ = codex_adapter.build_auth_command(&codex_acc, &sandbox).unwrap();
    let codex_cfg_top = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert_eq!(codex_cfg_top.matches("cli_auth_credentials_store").count(), 1);
    assert!(codex_cfg_top.starts_with("cli_auth_credentials_store = \"file\"\n[features]"));

    // Section-scoped scan: a key inside [profiles.work] must NOT trick CodexAdapter into skipping top-level insertion
    std::fs::write(
        codex_dir.join("config.toml"),
        "\u{FEFF}[profiles.work]\ncli_auth_credentials_store = \"keyring\"\ncli_auth_credentials_store_backup = \"auto\"\n",
    )
    .unwrap();
    let _ = codex_adapter.build_auth_command(&codex_acc, &sandbox).unwrap();
    let codex_cfg2 = std::fs::read_to_string(codex_dir.join("config.toml")).unwrap();
    assert!(codex_cfg2.starts_with("\u{FEFF}cli_auth_credentials_store = \"file\"\n[profiles.work]"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&codex_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    let codex_auth = codex_adapter.build_auth_command(&codex_acc, &sandbox).unwrap();
    assert_eq!(codex_auth.args, vec!["login"]);
    let codex_probe = codex_adapter
        .build_probe_spec(&codex_acc, &sandbox)
        .unwrap()
        .unwrap();
    assert_eq!(codex_probe.invocation.args, vec!["app-server", "--listen", "stdio://"]);
    assert!(matches!(codex_probe.transport, ProbeTransport::StdinJsonRpc { .. }));

    let agy_dir = tmp.path().join("agy-3");
    let mut agy_acc = make_account("agy-3", ProviderId::Agy);
    agy_acc.isolation_dir = agy_dir.to_string_lossy().into_owned();
    let agy_adapter = get_adapter(ProviderId::Agy);
    let agy_probe = agy_adapter.build_probe_spec(&agy_acc, &sandbox).unwrap().unwrap();
    assert!(agy_probe.invocation.args.is_empty());
    assert!(matches!(agy_probe.transport, ProbeTransport::PtySlashCommand { .. }));
    assert!(agy_probe
        .invocation
        .env_vars
        .contains(&("HOME".to_string(), agy_acc.isolation_dir.clone())));
    assert!(agy_probe
        .invocation
        .env_vars
        .contains(&("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(), "1".to_string())));

    let agy_settings =
        std::fs::read_to_string(agy_dir.join(".gemini/antigravity-cli/settings.json")).unwrap();
    let expected_sandbox_json =
        serde_json::to_string(&sandbox.to_string_lossy().into_owned()).unwrap();
    assert!(agy_settings.contains(&expected_sandbox_json));

    let unisolated_agy = make_account("agy-empty", ProviderId::Agy);
    assert!(agy_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());
    assert!(claude_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());
    assert!(codex_adapter.build_auth_command(&unisolated_agy, &sandbox).is_err());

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
    let mut agy_with_ws = agy_acc.clone();
    agy_with_ws.workspace_dir = ws_a.clone();
    assert_eq!(
        resolve_account_sandbox_dir(&sb_root, &agy_with_ws).unwrap(),
        std::path::PathBuf::from(ws_a.unwrap())
    );

    let agy_unsafe_model = agy_adapter
        .build_warmup_command_for_model(&agy_acc, &sandbox, Some("claude&calc.exe"))
        .unwrap();
    assert!(!agy_unsafe_model.args.iter().any(|a| a.contains('&') || a.contains("calc.exe")));

    let grok_acc = make_account("grok-1", ProviderId::Grok);
    let grok_adapter = get_adapter(ProviderId::Grok);
    assert!(!grok_adapter.supports_auto_warmup());
    assert!(!grok_adapter.supports_auth_shell());
    assert!(grok_adapter.build_warmup_command(&grok_acc, &sandbox).is_err());
    assert!(grok_adapter.build_auth_command(&grok_acc, &sandbox).is_err());
}

#[test]
fn pty_probe_step_state_machine_transitions_deterministically() {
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
    assert_eq!(
        decide_probe_step(
            "Error: 401 Not logged in. Please run /login",
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(2),
                ..Default::default()
            }
        ),
        ProbeStepAction::AuthAbort
    );
    let buf_usage_partial = format!("{buf_after_trust}\nCurrent session 20% used");
    assert_eq!(
        decide_probe_step(
            &buf_usage_partial,
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(3),
                sent_trust: true,
                sent_slash: true,
                slash_elapsed: Some(std::time::Duration::from_secs(1)),
                ..Default::default()
            }
        ),
        ProbeStepAction::MarkUsageSeen
    );
    assert_eq!(
        decide_probe_step(
            &buf_usage_partial,
            ProbeStepState {
                elapsed: std::time::Duration::from_secs(3),
                sent_trust: true,
                sent_slash: true,
                slash_elapsed: Some(std::time::Duration::from_secs(1)),
                usage_seen_elapsed: Some(std::time::Duration::from_millis(800)),
                ..Default::default()
            }
        ),
        ProbeStepAction::SendExit
    );
    let buf_with_usage = format!("{buf_usage_partial}\nResets in 4h");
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
