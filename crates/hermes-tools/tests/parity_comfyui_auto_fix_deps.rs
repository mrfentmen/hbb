//! Parity tests for `optional-skills/creative/comfyui/scripts/auto_fix_deps.py`
//! @ a6d60ed (whole module, 269 lines).
//!
//! Oracle: the upstream script body. Subprocess runs, PATH probing,
//! workflow file IO, and `check_deps` network polling stay with the caller;
//! these tests pin the pure planning, validation, mapping, and aggregation
//! steps.

use hermes_tools::comfyui_auto_fix_deps::{
    comfy_cli_command, dedup_node_packages, effective_restart, embedding_source_keys,
    embedding_target_filename, exit_code_for_failures, host_matches, install_succeeded,
    model_auth_env, model_download_command, model_relative_path, needs_server_restart,
    node_failure_reason, node_install_command, node_package_from_fix_command,
    sanitize_command_output, split_comfy_cmd, summary_status, CIVITAI_HOSTS, CIVITAI_TOKEN_ENV,
    CLOUD_CANNOT_FIX_REASON, DRY_RUN_OUTPUT, EMBEDDINGS_FOLDER, HF_HOSTS, HF_TOKEN_ENV,
    MODEL_NO_URL_REASON, NODE_INSTALL_PREFIX, NO_COMFY_CLI_REASON, RESTART_HINT, STATUS_CANNOT_FIX,
    STATUS_CANNOT_FIX_CLOUD, STATUS_FIXED, STATUS_PARTIAL, STATUS_READY,
};

/// `comfy` on PATH wins over the `uvx` shim.
#[test]
fn cli_prefers_comfy_over_uvx() {
    assert_eq!(comfy_cli_command(true, true), Some("comfy"));
    assert_eq!(comfy_cli_command(true, false), Some("comfy"));
}

/// `uvx` shim is used only when `comfy` is absent.
#[test]
fn cli_falls_back_to_uvx_shim() {
    assert_eq!(
        comfy_cli_command(false, true),
        Some("uvx --from comfy-cli comfy")
    );
    assert_eq!(comfy_cli_command(false, false), None);
}

/// Node install argv matches `comfy --skip-prompt node install <package>`.
#[test]
fn node_install_argv_matches_upstream() {
    assert_eq!(
        node_install_command("comfy", "comfyui-essentials"),
        vec![
            "comfy",
            "--skip-prompt",
            "node",
            "install",
            "comfyui-essentials"
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>()
    );
}

/// The `uvx` shim prefix splits, mirroring `comfy_cmd.split()`.
#[test]
fn uvx_shim_splits_on_whitespace() {
    assert_eq!(
        split_comfy_cmd("uvx --from comfy-cli comfy"),
        vec!["uvx", "--from", "comfy-cli", "comfy"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    );
    let cmd = node_install_command("uvx --from comfy-cli comfy", "some-pack");
    assert_eq!(&cmd[..4], &["uvx", "--from", "comfy-cli", "comfy"]);
    assert_eq!(
        &cmd[4..],
        &["--skip-prompt", "node", "install", "some-pack"]
    );
}

/// Model download argv carries `--url` and `models/<folder>`, plus
/// `--filename` only when a filename is given.
#[test]
fn model_download_argv_with_and_without_filename() {
    let with = model_download_command(
        "comfy",
        "https://example.com/a.safetensors",
        "checkpoints",
        Some("a.safetensors"),
    );
    assert_eq!(
        with,
        vec![
            "comfy",
            "--skip-prompt",
            "model",
            "download",
            "--url",
            "https://example.com/a.safetensors",
            "--relative-path",
            "models/checkpoints",
            "--filename",
            "a.safetensors",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>()
    );
    let without = model_download_command("comfy", "https://example.com/b", "loras", None);
    assert!(!without.contains(&"--filename".to_string()));
    assert!(without.contains(&"models/loras".to_string()));
    assert_eq!(model_relative_path("clip"), "models/clip");
}

/// Only `comfy node install ...` commands yield a package; dedup keeps
/// first-seen order and drops unmappable entries.
#[test]
fn node_packages_extracted_and_deduplicated() {
    assert_eq!(
        node_package_from_fix_command("comfy node install some-pack"),
        Some("some-pack".to_string())
    );
    assert_eq!(
        node_package_from_fix_command("install something else"),
        None
    );
    assert_eq!(node_package_from_fix_command("comfy node install "), None);
    assert_eq!(
        dedup_node_packages(&[
            "comfy node install pack-a",
            "comfy node install pack-a",
            "do it by hand",
            "comfy node install pack-b",
        ]),
        vec!["pack-a".to_string(), "pack-b".to_string()]
    );
    assert_eq!(
        node_failure_reason("ask the author"),
        "No registry mapping known. ask the author"
    );
}

/// Host matching is exact-or-subdomain, case-insensitive, port-tolerant;
/// malformed URLs and lookalike suffixes never match.
#[test]
fn host_matching_scopes_tokens() {
    assert!(host_matches("https://huggingface.co/x/y", HF_HOSTS));
    assert!(host_matches("https://sub.hf.co/model", HF_HOSTS));
    assert!(host_matches("https://HUGGINGFACE.COM:443/x", HF_HOSTS));
    assert!(host_matches(
        "https://user:pass@civitai.com/api",
        CIVITAI_HOSTS
    ));
    assert!(!host_matches("https://example.com/x", HF_HOSTS));
    assert!(!host_matches("https://nothuggingface.co/x", HF_HOSTS));
    assert!(!host_matches("https://huggingface.co.evil.com/x", HF_HOSTS));
    assert!(!host_matches("not a url", HF_HOSTS));
    assert!(!host_matches("huggingface.co/no-scheme", HF_HOSTS));
}

/// Token env goes only to the provider serving the URL; explicit tokens
/// win over inherited env values.
#[test]
fn token_env_scoped_to_serving_provider() {
    assert_eq!(
        model_auth_env(
            "https://huggingface.co/model",
            Some("explicit-hf"),
            Some("explicit-civ"),
            Some("env-hf"),
            Some("env-civ"),
        ),
        Some((HF_TOKEN_ENV.to_string(), "explicit-hf".to_string()))
    );
    assert_eq!(
        model_auth_env(
            "https://civitai.com/model",
            Some("explicit-hf"),
            None,
            None,
            Some("env-civ"),
        ),
        Some((CIVITAI_TOKEN_ENV.to_string(), "env-civ".to_string()))
    );
    assert_eq!(
        model_auth_env(
            "https://huggingface.co/model",
            None,
            None,
            Some("env-hf"),
            Some("env-civ"),
        ),
        Some((HF_TOKEN_ENV.to_string(), "env-hf".to_string()))
    );
    assert_eq!(
        model_auth_env("https://example.com/m", Some("hf"), Some("civ"), None, None),
        None
    );
    assert_eq!(
        model_auth_env("not a url", Some("hf"), None, None, None),
        None
    );
}

/// Captured output redacts each secret; dry-run always counts as success.
#[test]
fn output_redacted_and_dry_run_succeeds() {
    assert_eq!(
        sanitize_command_output("token abc123 done", &["abc123"]),
        "token *** done"
    );
    assert_eq!(
        sanitize_command_output("a s1 b s2", &["s1", "s2"]),
        "a *** b ***"
    );
    assert_eq!(sanitize_command_output("clean", &[]), "clean");
    assert_eq!(DRY_RUN_OUTPUT, "[dry-run]");
    assert!(install_succeeded(true, 1));
    assert!(install_succeeded(false, 0));
    assert!(!install_succeeded(false, 1));
}

/// Embedding lookup order is `.pt`, `.safetensors`, bare name; the target
/// keeps `.safetensors` only for matching URLs.
#[test]
fn embedding_keys_and_target_match_upstream() {
    assert_eq!(
        embedding_source_keys("easyneg"),
        [
            "easyneg.pt".to_string(),
            "easyneg.safetensors".to_string(),
            "easyneg".to_string(),
        ]
    );
    assert_eq!(
        embedding_target_filename("easyneg", "https://x/e.safetensors"),
        "easyneg.safetensors"
    );
    assert_eq!(
        embedding_target_filename("easyneg", "https://x/e.pt"),
        "easyneg.pt"
    );
    assert_eq!(
        embedding_target_filename("easyneg", "https://x/e"),
        "easyneg.pt"
    );
    assert_eq!(EMBEDDINGS_FOLDER, "embeddings");
}

/// Any successful node install needs a restart unless `--no-restart`;
/// the summary status and exit code follow the failure list.
#[test]
fn restart_need_status_and_exit_match_upstream() {
    assert!(needs_server_restart(&[false, true]));
    assert!(!needs_server_restart(&[]));
    assert!(!needs_server_restart(&[false]));
    assert!(effective_restart(true, false));
    assert!(!effective_restart(true, true));
    assert!(!effective_restart(false, false));
    assert_eq!(summary_status(false), STATUS_FIXED);
    assert_eq!(summary_status(true), STATUS_PARTIAL);
    assert_eq!(exit_code_for_failures(false), 0);
    assert_eq!(exit_code_for_failures(true), 1);
    assert_eq!(RESTART_HINT, "comfy stop && comfy launch --background");
}

/// Reported reason and status strings read exactly like upstream.
#[test]
fn status_strings_match_upstream() {
    assert_eq!(STATUS_READY, "ready");
    assert_eq!(STATUS_CANNOT_FIX_CLOUD, "cannot_fix_cloud");
    assert_eq!(STATUS_CANNOT_FIX, "cannot_fix");
    assert!(NODE_INSTALL_PREFIX.starts_with("comfy node install "));
    assert_eq!(
        CLOUD_CANNOT_FIX_REASON,
        "Comfy Cloud preinstalls nodes; if something is genuinely missing, contact support."
    );
    assert_eq!(
        NO_COMFY_CLI_REASON,
        "comfy-cli not on PATH; install with `pip install comfy-cli` or `pipx install comfy-cli`"
    );
    assert_eq!(
        MODEL_NO_URL_REASON,
        "No URL provided in --models-from-file. Refusing to guess."
    );
}
