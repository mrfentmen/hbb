//! Egress-proxy (iron-proxy) plumbing for the Docker backend.
//!
//! PARITY: `terminal_backends.docker_egress` @ a6d60ed (298 LOC). Builds the
//! mount/env/host args that route a sandbox through the host-side credential
//! firewall and guards the three config surfaces (`docker_forward_env`,
//! `docker_env`, `docker_extra_args`) that could weaken or bypass it.
//!
//! DIVERGENCES: config loading, iron-proxy status, and `mappings.json` live in
//! other lanes, so the typed [`ProxyConfig`], [`ProxyStatus`], and
//! [`ProxyMapping`] values are supplied by the caller. This module computes
//! the real args and guards from those values; it never invents a status or a
//! mapping. [`EgressError`] carries the same text upstream raises as
//! `RuntimeError`; the caller decides how to surface it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

use sha2::Digest;
use sha2::Sha256;

pub const EGRESS_LABEL_KEY: &str = "hermes-egress";
pub const CONTAINER_CA: &str = "/etc/ssl/certs/hermes-egress-ca.crt";
pub const NODE_OPTIONS_SENTINEL: &str = "_HERMES_EGRESS_NODE_OPTIONS_APPEND";
pub const CA_MODE_FLAGS: [&str; 2] = ["--use-openssl-ca", "--use-bundled-ca"];

/// Env names whose override would weaken or bypass enforced egress.
pub const PROXY_CONTROL_ENV: [&str; 10] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
    "REQUESTS_CA_BUNDLE",
    "SSL_CERT_FILE",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

fn proxy_control_names() -> BTreeSet<String> {
    PROXY_CONTROL_ENV
        .iter()
        .copied()
        .map(str::to_owned)
        .collect()
}

/// Proxy config values read by the caller. `None` means the plumbing is
/// unavailable (upstream's swallowed `ImportError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub enabled: bool,
    pub enforce_on_docker: bool,
}

impl ProxyConfig {
    pub fn new(enabled: bool, enforce_on_docker: bool) -> Self {
        Self {
            enabled,
            enforce_on_docker,
        }
    }
}

/// Live iron-proxy status. `pid == 0` counts as not running, like Python's
/// truthiness check on `status.pid`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyStatus {
    pub configured: bool,
    pub pid: u32,
    pub listening: bool,
    pub tunnel_port: u32,
    pub ca_cert_path: Option<PathBuf>,
}

impl ProxyStatus {
    pub fn disabled() -> Self {
        Self {
            configured: false,
            pid: 0,
            listening: false,
            tunnel_port: 0,
            ca_cert_path: None,
        }
    }
}

/// One `mappings.json` row. The token is redacted in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyMapping {
    pub real_env_name: String,
    pub proxy_token: String,
    pub alias_env_names: Vec<String>,
}

impl fmt::Debug for ProxyMapping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyMapping")
            .field("real_env_name", &self.real_env_name)
            .field("proxy_token", &"[redacted]")
            .field("alias_env_names", &self.alias_env_names)
            .finish()
    }
}

/// `(volume_args, env_overrides, host_args)` for routing through iron-proxy.
/// All three stay empty when the proxy is disabled or unavailable. Under
/// enforcement every half-configured state is an error; otherwise it warns
/// and continues without the proxy.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct EgressProxyArgs {
    pub volume_args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub host_args: Vec<String>,
}

impl fmt::Debug for EgressProxyArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EgressProxyArgs")
            .field("volume_args", &self.volume_args)
            .field(
                "env_overrides",
                &format_args!("{} key(s) [redacted]", self.env_overrides.len()),
            )
            .field("host_args", &self.host_args)
            .finish()
    }
}

/// Fail-closed guard failure. Carries only env names and config state, never
/// a token value.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct EgressError(String);

impl EgressError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Read `proxy.enforce_on_docker`; any config failure fails safe to `default`.
pub fn enforce_on_docker(config: Option<&ProxyConfig>, default: bool) -> bool {
    config.map_or(default, |cfg| cfg.enforce_on_docker)
}

/// Build the Docker args for an enforced egress proxy.
pub fn egress_proxy_args_for_docker(
    config: Option<&ProxyConfig>,
    status: &ProxyStatus,
    mappings: &[ProxyMapping],
) -> Result<EgressProxyArgs, EgressError> {
    let Some(config) = config else {
        return Ok(EgressProxyArgs::default());
    };
    if !config.enabled {
        return Ok(EgressProxyArgs::default());
    }

    let degraded = |message: String| -> Result<EgressProxyArgs, EgressError> {
        if config.enforce_on_docker {
            Err(EgressError::new(message))
        } else {
            log::warn!("{message} — continuing without proxy (enforce_on_docker=false).");
            Ok(EgressProxyArgs::default())
        }
    };

    if !status.configured {
        return degraded(
            "proxy.enabled is true but iron-proxy is not configured. Run `hermes egress setup` \
             to mint tokens and write proxy.yaml."
                .to_owned(),
        );
    }
    if status.pid == 0 || !status.listening {
        return degraded(format!(
            "iron-proxy is enabled but not running on port {}. Start it with `hermes egress start`.",
            status.tunnel_port
        ));
    }
    let Some(ca_path) = status.ca_cert_path.as_ref() else {
        return degraded(
            "iron-proxy CA cert vanished from None. Re-run `hermes egress setup` to regenerate it."
                .to_owned(),
        );
    };
    if !ca_path.exists() {
        return degraded(format!(
            "iron-proxy CA cert vanished from {}. Re-run `hermes egress setup` to regenerate it.",
            ca_path.display()
        ));
    }
    if mappings.is_empty() {
        return degraded(
            "iron-proxy is configured but mappings.json is empty or corrupt.  Re-run `hermes \
             egress setup` to mint provider tokens before starting a sandbox."
                .to_owned(),
        );
    }

    let mut env_overrides = BTreeMap::new();
    let proxy_url = format!("http://host.docker.internal:{}", status.tunnel_port);
    let plain_http_url = format!("http://host.docker.internal:{}", status.tunnel_port + 1);
    for (name, value) in [
        ("HTTPS_PROXY", proxy_url.as_str()),
        ("https_proxy", proxy_url.as_str()),
        ("HTTP_PROXY", plain_http_url.as_str()),
        ("http_proxy", plain_http_url.as_str()),
        ("NO_PROXY", "127.0.0.1,localhost,::1"),
        ("no_proxy", "127.0.0.1,localhost,::1"),
        ("REQUESTS_CA_BUNDLE", CONTAINER_CA),
        ("SSL_CERT_FILE", CONTAINER_CA),
        ("CURL_CA_BUNDLE", CONTAINER_CA),
        ("NODE_EXTRA_CA_CERTS", CONTAINER_CA),
        ("HERMES_EGRESS_PROXY", "1"),
        (NODE_OPTIONS_SENTINEL, "--use-openssl-ca"),
    ] {
        env_overrides.insert(name.to_owned(), value.to_owned());
    }
    for mapping in mappings {
        for name in std::iter::once(mapping.real_env_name.as_str())
            .chain(mapping.alias_env_names.iter().map(String::as_str))
        {
            env_overrides.insert(name.to_owned(), mapping.proxy_token.clone());
        }
        env_overrides.insert(
            format!("HERMES_PROXY_TOKEN_{}", mapping.real_env_name),
            mapping.proxy_token.clone(),
        );
    }

    Ok(EgressProxyArgs {
        volume_args: vec![
            "-v".to_owned(),
            format!("{}:{CONTAINER_CA}:ro", ca_path.display()),
        ],
        env_overrides,
        host_args: vec![
            "--add-host".to_owned(),
            "host.docker.internal:host-gateway".to_owned(),
        ],
    })
}

/// Python-compatible `json.dumps(..., sort_keys=True, separators=(",", ":"))`
/// for the fingerprint payload. `ensure_ascii=True` is the default upstream.
fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if ('\u{20}'..='\u{7e}').contains(&c) => out.push(c),
            c if (c as u32) <= 0xffff => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => {
                let offset = c as u32 - 0x10000;
                let high = 0xd800 + (offset >> 10);
                let low = 0xdc00 + (offset & 0x3ff);
                out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
            }
        }
    }
    out.push('"');
}

fn push_json_array(out: &mut String, values: &[String]) {
    out.push('[');
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_json_string(out, value);
    }
    out.push(']');
}

fn fingerprint_payload(args: &EgressProxyArgs) -> String {
    let mut out = String::from("{\"env_overrides\":{");
    for (index, (key, value)) in args.env_overrides.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_json_string(&mut out, key);
        out.push(':');
        push_json_string(&mut out, value);
    }
    out.push_str("},\"host_args\":");
    push_json_array(&mut out, &args.host_args);
    out.push_str(",\"volume_args\":");
    push_json_array(&mut out, &args.volume_args);
    out.push('}');
    out
}

/// Stable Docker-label value for the egress posture of a container.
pub fn egress_reuse_fingerprint(args: &EgressProxyArgs) -> String {
    if args.volume_args.is_empty() && args.env_overrides.is_empty() && args.host_args.is_empty() {
        return "off".to_owned();
    }
    let digest = Sha256::digest(fingerprint_payload(args).as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(24)
        .collect()
}

/// Every name the egress layer writes is critical: mapped tokens can land
/// under arbitrary names (`AWS_SECRET_ACCESS_KEY`, aliases, ...).
pub fn critical_egress_env_names(env_overrides: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut critical = proxy_control_names();
    critical.insert("NODE_OPTIONS".to_owned());
    critical.extend(env_overrides.keys().cloned());
    critical
}

/// Docker `run` boolean shorthands that may precede a value-taking shorthand
/// in one `-` chain (pflag: `-iteNAME=v` parses as `-i -t -e NAME=v`).
const DOCKER_RUN_BOOL_SHORTHANDS: [char; 5] = ['d', 'i', 't', 'P', 'q'];

/// The two docker env flags parsed by [`env_flag_value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvFlagKind {
    Env,
    EnvFile,
}

/// `("env"|"env-file", inline_value)` when `arg` spells a docker env flag
/// under pflag parsing; `None` otherwise. `inline_value` is `None` when the
/// flag consumes the next argument.
pub fn env_flag_value(arg: &str) -> Option<(EnvFlagKind, Option<&str>)> {
    if let Some(long) = arg.strip_prefix("--") {
        let (flag, inline) = long
            .split_once('=')
            .map_or((long, None), |(flag, inline)| (flag, Some(inline)));
        return match flag {
            "env" => Some((EnvFlagKind::Env, inline)),
            "env-file" => Some((EnvFlagKind::EnvFile, inline)),
            _ => None,
        };
    }
    if !arg.starts_with('-') {
        return None;
    }
    for (position, ch) in arg[1..].char_indices() {
        if DOCKER_RUN_BOOL_SHORTHANDS.contains(&ch) {
            continue;
        }
        if ch == 'e' {
            let rest = &arg[position + 2..];
            let rest = rest.strip_prefix('=').unwrap_or(rest);
            return Some((
                EnvFlagKind::Env,
                if rest.is_empty() { None } else { Some(rest) },
            ));
        }
        return None;
    }
    None
}

fn py_repr(value: &str) -> String {
    if value.contains('\'') && !value.contains('"') {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

fn py_list(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| py_repr(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Return docker_extra_args entries that can override egress controls.
pub fn extra_args_egress_collisions(
    extra_args: &[String],
    critical: &BTreeSet<String>,
) -> Vec<String> {
    let folded: BTreeSet<String> = critical.iter().map(|name| name.to_uppercase()).collect();
    let mut collisions = BTreeSet::new();
    let mut index = 0;
    while index < extra_args.len() {
        let arg = &extra_args[index];
        if arg == "--" {
            break;
        }
        if let Some((kind, inline_value)) = env_flag_value(arg) {
            if kind == EnvFlagKind::EnvFile {
                collisions.insert("--env-file".to_owned());
            } else {
                let value = inline_value
                    .unwrap_or_else(|| extra_args.get(index + 1).map_or("", String::as_str));
                let name = value.split_once('=').map_or(value, |(name, _)| name);
                if folded.contains(&name.to_uppercase()) {
                    collisions.insert(name.to_owned());
                }
            }
            index += if inline_value.is_some() { 1 } else { 2 };
            continue;
        }
        if matches!(
            arg.split_once('=').map_or(arg.as_str(), |(name, _)| name),
            "--network" | "--net"
        ) {
            collisions.insert(arg.clone());
        }
        index += 1;
    }
    collisions.into_iter().collect()
}

fn guard(
    message: String,
    enforce: bool,
    remedy: &str,
    consequence: &str,
) -> Result<(), EgressError> {
    let message = format!(
        "{message}; enforce_on_docker is {}.",
        if enforce { "enabled" } else { "disabled" }
    );
    if enforce {
        Err(EgressError::new(format!("{message}  {remedy}")))
    } else {
        log::warn!("{message}  {consequence}");
        Ok(())
    }
}

/// Reject `docker_forward_env` names that would inject a real protected var.
pub fn check_forward_env_collisions(
    forward_env: &[String],
    critical: &BTreeSet<String>,
    enforce: bool,
) -> Result<(), EgressError> {
    let folded: BTreeSet<String> = critical.iter().map(|name| name.to_uppercase()).collect();
    let mut collisions: Vec<String> = forward_env
        .iter()
        .filter(|name| folded.contains(&name.to_uppercase()))
        .cloned()
        .collect();
    collisions.sort();
    if !collisions.is_empty() {
        guard(
            format!(
                "docker_forward_env would inject real egress-protected variables {}",
                py_list(&collisions)
            ),
            enforce,
            "Remove these names from docker_forward_env or disable enforce_on_docker to opt out \
             of egress isolation.",
            "Explicit docker_forward_env values will override egress tokens.",
        )?;
    }
    Ok(())
}

/// Reject `docker_env` overrides of proxy-control vars or mapped provider keys.
pub fn check_docker_env_collisions(
    user_env: &BTreeMap<String, String>,
    egress_env: &BTreeMap<String, String>,
    provider_keys: &BTreeSet<String>,
    enforce: bool,
) -> Result<(), EgressError> {
    let collides = |name: &String| {
        let Some(user_value) = user_env.get(name) else {
            return false;
        };
        if provider_keys.contains(name) {
            egress_env.get(name) != Some(user_value)
        } else {
            egress_env
                .get(name)
                .is_some_and(|value| value != user_value)
        }
    };
    let names: BTreeSet<String> = proxy_control_names()
        .into_iter()
        .chain(provider_keys.iter().cloned())
        .collect();
    let collisions: Vec<String> = names.into_iter().filter(&collides).collect();
    if !collisions.is_empty() {
        guard(
            format!(
                "docker_env in config.yaml overrides egress-proxy variables {}",
                py_list(&collisions)
            ),
            enforce,
            "Remove these keys from docker_env or disable enforce_on_docker to opt out of egress \
             isolation.",
            "Falling back to docker_env values; sandbox traffic will NOT route through the proxy.",
        )?;
    }
    Ok(())
}

/// Reject docker args that can override egress controls.
pub fn check_extra_args_collisions(
    extra_args: &[String],
    critical: &BTreeSet<String>,
    enforce: bool,
) -> Result<(), EgressError> {
    let collisions = extra_args_egress_collisions(extra_args, critical);
    if !collisions.is_empty() {
        guard(
            format!(
                "docker_extra_args would override egress-proxy controls {}",
                py_list(&collisions)
            ),
            enforce,
            "Remove these args or disable enforce_on_docker to opt out of egress isolation.",
            "Extra Docker args may bypass egress isolation.",
        )?;
    }
    Ok(())
}

/// Merge `docker_env` with egress overrides and resolve the NODE_OPTIONS
/// sentinel. Egress wins under enforcement; the operator's values otherwise.
pub fn merge_egress_env(
    user_env: &BTreeMap<String, String>,
    egress_env: &BTreeMap<String, String>,
    enforce: bool,
) -> BTreeMap<String, String> {
    let mut merged = if enforce && !egress_env.is_empty() {
        let mut merged = user_env.clone();
        merged.extend(
            egress_env
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        merged
    } else {
        let mut merged = egress_env.clone();
        merged.extend(
            user_env
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        merged
    };

    let Some(raw_append) = merged.remove(NODE_OPTIONS_SENTINEL) else {
        return merged;
    };
    if raw_append.is_empty() {
        return merged;
    }
    let append_token = raw_append.trim().to_owned();
    let mut tokens: Vec<String> = merged
        .get("NODE_OPTIONS")
        .map(|value| value.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    if CA_MODE_FLAGS.contains(&append_token.as_str()) {
        let dropped: Vec<String> = tokens
            .iter()
            .filter(|token| CA_MODE_FLAGS.contains(&token.as_str()) && **token != append_token)
            .cloned()
            .collect();
        if !dropped.is_empty() {
            log::warn!(
                "Overriding conflicting NODE_OPTIONS CA-mode flag(s) {} with egress-required {} \
                 to keep Node routed through the egress CA store.",
                py_list(&dropped),
                append_token
            );
        }
        tokens.retain(|token| !CA_MODE_FLAGS.contains(&token.as_str()) || *token == append_token);
    }
    if !tokens.iter().any(|token| *token == append_token) {
        tokens.push(append_token);
    }
    let joined = tokens.join(" ");
    let value = joined.trim();
    if value.is_empty() {
        merged.remove("NODE_OPTIONS");
    } else {
        merged.insert("NODE_OPTIONS".to_owned(), value.to_owned());
    }
    merged
}
