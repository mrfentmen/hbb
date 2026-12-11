//! Dependency auto-fix planning for ComfyUI workflows.
//!
//! PARITY: `optional-skills/creative/comfyui/scripts/auto_fix_deps.py` @ a6d60ed
//! (whole module, 269 lines).
//!
//! Upstream runs `check_deps`, then installs what is missing: custom nodes
//! via `comfy node install <package>` and models via `comfy model download`
//! (only when the caller supplies a URL through `--models-from-file`).
//! Cloud reports are never fixed locally; a missing `comfy-cli` is reported.
//!
//! DOCUMENTED DIVERGENCES:
//! - Transport is the caller's job. `subprocess.run`, `shutil.which` PATH
//!   probing, workflow file IO, `check_deps` network polling, `argparse`,
//!   and the `log`/`emit_json` side effects are not reimplemented here.
//!   This module ports the pure planning, validation, mapping, and
//!   aggregation steps the tests can pin without network or filesystem
//!   access. The caller supplies PATH-probe booleans and inherited env
//!   token values as arguments.
//! - Token scoping is preserved: `HF_API_TOKEN` / `CIVITAI_API_TOKEN` are
//!   stripped from every child environment and only the token whose
//!   provider serves the URL is returned. Tokens never appear on the
//!   built argv.

use std::collections::HashSet;

/// Prefix of a fixable node entry. Mirrors
/// `cmd.startswith("comfy node install ")`.
pub const NODE_INSTALL_PREFIX: &str = "comfy node install ";

/// Failure reason when a missing model has no URL in `--models-from-file`.
/// Upstream refuses to guess.
pub const MODEL_NO_URL_REASON: &str =
    "No URL provided in --models-from-file. Refusing to guess.";

/// Failure reason when a missing embedding has no URL in `--models-from-file`.
pub const EMBEDDING_NO_URL_REASON: &str = "No URL provided in --models-from-file.";

/// Prefix of the failure reason for a node with no known registry mapping.
pub const NODE_NO_MAPPING_PREFIX: &str = "No registry mapping known. ";

/// Reason reported when the workflow targets Comfy Cloud.
pub const CLOUD_CANNOT_FIX_REASON: &str =
    "Comfy Cloud preinstalls nodes; if something is genuinely missing, contact support.";

/// Reason reported when neither `comfy` nor `uvx` is on PATH.
pub const NO_COMFY_CLI_REASON: &str =
    "comfy-cli not on PATH; install with `pip install comfy-cli` or `pipx install comfy-cli`";

/// Hint emitted alongside the fix summary when a node was installed.
pub const RESTART_HINT: &str = "comfy stop && comfy launch --background";

/// Placeholder output returned for every command under `--dry-run`.
pub const DRY_RUN_OUTPUT: &str = "[dry-run]";

/// Env var carrying the HuggingFace token.
pub const HF_TOKEN_ENV: &str = "HF_API_TOKEN";

/// Env var carrying the CivitAI token.
pub const CIVITAI_TOKEN_ENV: &str = "CIVITAI_API_TOKEN";

/// Hosts treated as HuggingFace for token scoping. Mirrors upstream
/// `_TOKEN_HOSTS["HF_API_TOKEN"]`.
pub const HF_HOSTS: &[&str] = &["huggingface.co", "huggingface.com", "hf.co"];

/// Hosts treated as CivitAI for token scoping. Mirrors upstream
/// `_TOKEN_HOSTS["CIVITAI_API_TOKEN"]`.
pub const CIVITAI_HOSTS: &[&str] = &["civitai.com", "civitai.red"];

/// Folder used for embedding downloads. Mirrors the `"embeddings"` literal.
pub const EMBEDDINGS_FOLDER: &str = "embeddings";

/// Status when `check_deps` reports ready.
pub const STATUS_READY: &str = "ready";

/// Status when the report targets Comfy Cloud.
pub const STATUS_CANNOT_FIX_CLOUD: &str = "cannot_fix_cloud";

/// Status when `comfy-cli` is unavailable.
pub const STATUS_CANNOT_FIX: &str = "cannot_fix";

/// Status when every missing item was installed.
pub const STATUS_FIXED: &str = "fixed";

/// Status when at least one item failed.
pub const STATUS_PARTIAL: &str = "partial";

/// Mirror `comfy_cli_available`: `comfy` wins, else `uvx` shim, else none.
/// The caller passes real PATH-probe results; no filesystem access here.
pub fn comfy_cli_command(has_comfy: bool, has_uvx: bool) -> Option<&'static str> {
    if has_comfy {
        Some("comfy")
    } else if has_uvx {
        Some("uvx --from comfy-cli comfy")
    } else {
        None
    }
}

/// Split a `comfy` command prefix on whitespace. Mirrors `comfy_cmd.split()`.
pub fn split_comfy_cmd(comfy_cmd: &str) -> Vec<String> {
    comfy_cmd
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Build `comfy --skip-prompt node install <package>`. Mirrors `install_node`.
pub fn node_install_command(comfy_cmd: &str, package: &str) -> Vec<String> {
    let mut cmd = split_comfy_cmd(comfy_cmd);
    cmd.extend(
        ["--skip-prompt", "node", "install", package]
            .iter()
            .map(|s| s.to_string()),
    );
    cmd
}

/// Build the model-download argv. Mirrors `install_model` (token scoping
/// stays in `model_auth_env`; the token never lands on the argv).
pub fn model_download_command(
    comfy_cmd: &str,
    url: &str,
    folder: &str,
    filename: Option<&str>,
) -> Vec<String> {
    let mut cmd = split_comfy_cmd(comfy_cmd);
    cmd.push("--skip-prompt".to_string());
    cmd.push("model".to_string());
    cmd.push("download".to_string());
    cmd.push("--url".to_string());
    cmd.push(url.to_string());
    cmd.push("--relative-path".to_string());
    cmd.push(model_relative_path(folder));
    // `--filename` goes last, only when the caller supplies one.
    if let Some(name) = filename {
        cmd.push("--filename".to_string());
        cmd.push(name.to_string());
    }
    cmd
}

/// The `--relative-path` value for a model folder: `models/<folder>`.
pub fn model_relative_path(folder: &str) -> String {
    format!("models/{folder}")
}

/// Extract the registry package from a `fix_command`. Returns `None` when
/// the command is not a `comfy node install` mapping (upstream records a
/// failure) or when the trailing package is empty.
pub fn node_package_from_fix_command(fix_command: &str) -> Option<String> {
    if !fix_command.starts_with(NODE_INSTALL_PREFIX) {
        return None;
    }
    match fix_command.split(' ').next_back() {
        Some(pkg) if !pkg.is_empty() => Some(pkg.to_string()),
        _ => None,
    }
}

/// Failure reason for an unmappable node. Mirrors
/// `"No registry mapping known. " + entry.get("fix_hint", "")`.
pub fn node_failure_reason(fix_hint: &str) -> String {
    format!("{NODE_NO_MAPPING_PREFIX}{fix_hint}")
}

/// Deduplicate node packages in first-seen order, skipping unmappable
/// commands. Mirrors the `seen_packages` loop.
pub fn dedup_node_packages(fix_commands: &[&str]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cmd in fix_commands {
        if let Some(pkg) = node_package_from_fix_command(cmd) {
            if seen.insert(pkg.clone()) {
                out.push(pkg);
            }
        }
    }
    out
}

/// Extract the hostname of `url`, lowercased, without port or userinfo.
/// Returns `None` for values with no `://` authority (upstream `urlparse`
/// yields no hostname there) or an empty host.
fn extract_hostname(url: &str) -> Option<String> {
    let after_scheme = url.split_at(url.find("://")? + 3).1;
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_lowercase())
}

/// True when the URL host equals a listed domain or a subdomain of one.
/// Malformed URLs never match, so no token leaks to them.
pub fn host_matches(url: &str, domains: &[&str]) -> bool {
    let Some(host) = extract_hostname(url) else {
        return false;
    };
    domains.iter().any(|d| {
        let suffix = d.to_lowercase();
        host == suffix || host.ends_with(&format!(".{suffix}"))
    })
}

/// Token env for one model download, scoped to the serving provider.
/// Explicit tokens win over inherited env values; an empty string counts
/// as absent. Returns at most one entry: HF first, then CivitAI, else none.
/// Mirrors `_model_auth_env` with injected env values so tests stay pure.
pub fn model_auth_env(
    url: &str,
    hf_token: Option<&str>,
    civitai_token: Option<&str>,
    env_hf: Option<&str>,
    env_civitai: Option<&str>,
) -> Option<(String, String)> {
    let hf = hf_token
        .or(env_hf)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(token) = hf {
        if host_matches(url, HF_HOSTS) {
            return Some((HF_TOKEN_ENV.to_string(), token));
        }
    }
    let civitai = civitai_token
        .or(env_civitai)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(token) = civitai {
        if host_matches(url, CIVITAI_HOSTS) {
            return Some((CIVITAI_TOKEN_ENV.to_string(), token));
        }
    }
    None
}

/// Redact secret values from captured command output. Mirrors the
/// `out.replace(secret, "***")` loop in `run_cmd`.
pub fn sanitize_command_output(output: &str, secrets: &[&str]) -> String {
    let mut out = output.to_string();
    for secret in secrets {
        if secret.is_empty() {
            continue;
        }
        out = out.replace(secret, "***");
    }
    out
}

/// True when an install counts as success: `--dry-run` always succeeds
/// (upstream returns code 0 without running), otherwise exit code 0.
pub fn install_succeeded(dry_run: bool, exit_code: i32) -> bool {
    dry_run || exit_code == 0
}

/// Source-map keys probed for one embedding, in upstream order:
/// `<name>.pt`, then `<name>.safetensors`, then the bare name.
pub fn embedding_source_keys(emb_name: &str) -> [String; 3] {
    [
        format!("{emb_name}.pt"),
        format!("{emb_name}.safetensors"),
        emb_name.to_string(),
    ]
}

/// Target filename for an embedding download: `.safetensors` when the URL
/// ends with that suffix, else `.pt`. Mirrors the upstream conditional.
pub fn embedding_target_filename(emb_name: &str, url: &str) -> String {
    if url.ends_with(".safetensors") {
        format!("{emb_name}.safetensors")
    } else {
        format!("{emb_name}.pt")
    }
}

/// True when at least one installed node means the server needs a restart.
/// Mirrors `any(a["kind"] == "node" and a.get("ok") for a in actions)`.
pub fn needs_server_restart(node_ok_flags: &[bool]) -> bool {
    node_ok_flags.iter().any(|ok| *ok)
}

/// Apply `--no-restart` to the restart need. Mirrors
/// `needs_restart and not args.no_restart`.
pub fn effective_restart(needs_restart: bool, no_restart: bool) -> bool {
    needs_restart && !no_restart
}

/// Summary status after the fix pass: `fixed` without failures, else `partial`.
pub fn summary_status(has_failures: bool) -> &'static str {
    if has_failures {
        STATUS_PARTIAL
    } else {
        STATUS_FIXED
    }
}

/// Process exit for the fix pass: 0 without failures, else 1.
pub fn exit_code_for_failures(has_failures: bool) -> i32 {
    if has_failures {
        1
    } else {
        0
    }
}
