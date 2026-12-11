//! Gateway health export probe, ported from
//! `scripts/observability/gateway_health_export_probe.py` @ a6d60ed (92 LOC).
//!
//! Leaf module: `gateway_health_export_probe`. No collision in
//! `crates/hermes-tools/src/` at port time.
//!
//! The Python script is a live smoke test: it starts the real OTLP exporter,
//! writes runtime status, sleeps, shuts down, then asserts the capture
//! collector saw `/v1/traces`, `/v1/logs`, and `/v1/metrics`. Live work
//! (OTLP HTTP, background threads, the monitoring emitter, filesystem
//! writes) stays behind the [`ProbeExecutor`] seam, supplied by the caller.
//! This module owns everything verifiable without the network: argument
//! defaults, the smoke config shape, the exact status-call sequence, the
//! JSONL capture-log parse (UTF-8 BOM tolerant, blank lines skipped), the
//! required-path validation, and the summary shape.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python sleeps, flushes the emitter, and reads the log file inline; here
//!   those are [`ProbeExecutor`] calls. [`run_probe_validation`] is the pure
//!   tail (parse + validate + summarize) and is what the parity tests cover.
//! - Python prints the summary with `json.dumps(..., indent=2)`; here
//!   [`ProbeSummary::to_json`] emits the same three keys via `serde_json`.
//! - `Cargo.toml` is frozen, so no new HTTP dependency is introduced; the
//!   OTLP POSTs themselves are the executor's job (the workspace `reqwest`
//!   is available to that caller, not to this module).

use std::collections::BTreeSet;
use std::fmt;

/// Default `--endpoint` from the upstream `argparse` definition.
pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:4318/v1/traces";
/// Default `--wait` seconds from the upstream `argparse` definition.
pub const DEFAULT_WAIT_SECS: f64 = 7.0;
/// Smoke `service.name` resource attribute.
pub const SMOKE_SERVICE_NAME: &str = "hermes-gateway-smoke";
/// Smoke `deployment.environment.name` resource attribute.
pub const SMOKE_DEPLOYMENT_ENV: &str = "local-smoke";
/// `export_interval_seconds` in the smoke config.
pub const EXPORT_INTERVAL_SECS: u64 = 5;
/// `logs_export_interval_seconds` in the smoke config.
pub const LOGS_EXPORT_INTERVAL_SECS: u64 = 5;
/// Paths the probe requires in the capture log.
pub const REQUIRED_PATHS: [&str; 3] = ["/v1/traces", "/v1/logs", "/v1/metrics"];
/// Warning the probe logs through `gateway.platforms.slack`. The token is
/// already redacted upstream (`***`); the module never carries the raw token.
pub const PROBE_WARNING_MESSAGE: &str = "Slack token *** rejected for smoke@example.com";
/// Fatal platform error message written via `write_runtime_status`.
pub const PROBE_FATAL_MESSAGE: &str = "Bearer *** rejected for smoke@example.com";

/// Parsed `--endpoint / --log / --wait` triple.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeArgs {
    pub endpoint: String,
    pub log: String,
    pub wait_secs: f64,
}

impl ProbeArgs {
    pub fn new(endpoint: impl Into<String>, log: impl Into<String>, wait_secs: f64) -> Self {
        Self {
            endpoint: endpoint.into(),
            log: log.into(),
            wait_secs,
        }
    }

    /// Upstream `argparse` defaults (`--log` still required from the caller).
    pub fn with_defaults(log: impl Into<String>) -> Self {
        Self::new(DEFAULT_ENDPOINT, log, DEFAULT_WAIT_SECS)
    }

    /// Mirror the upstream contract: `--log` required, endpoint must be an
    /// HTTP(S) URL, wait must be finite and non-negative.
    pub fn validate(&self) -> Result<(), ProbeError> {
        if self.log.trim().is_empty() {
            return Err(ProbeError::MissingLogPath);
        }
        if !(self.endpoint.starts_with("http://") || self.endpoint.starts_with("https://")) {
            return Err(ProbeError::InvalidEndpoint(self.endpoint.clone()));
        }
        if !self.wait_secs.is_finite() || self.wait_secs < 0.0 {
            return Err(ProbeError::InvalidWait(self.wait_secs));
        }
        Ok(())
    }
}

/// Smoke monitoring config the probe hands to `start_gateway_health_export`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeExportConfig {
    pub metrics_enabled: bool,
    pub diagnostic_events_enabled: bool,
    pub warning_error_events_enabled: bool,
    pub export_interval_secs: u64,
    pub logs_export_interval_secs: u64,
    pub service_name: String,
    pub deployment_env: String,
    pub otlp_enabled: bool,
    pub endpoint: String,
}

impl SmokeExportConfig {
    /// Exact values from the probe script's inline `config` dict.
    pub fn smoke(endpoint: impl Into<String>) -> Self {
        Self {
            metrics_enabled: true,
            diagnostic_events_enabled: true,
            warning_error_events_enabled: true,
            export_interval_secs: EXPORT_INTERVAL_SECS,
            logs_export_interval_secs: LOGS_EXPORT_INTERVAL_SECS,
            service_name: SMOKE_SERVICE_NAME.to_string(),
            deployment_env: SMOKE_DEPLOYMENT_ENV.to_string(),
            otlp_enabled: true,
            endpoint: endpoint.into(),
        }
    }

    /// Upstream `_enabled`: gateway-health export AND OTLP export both on.
    pub fn is_enabled(&self) -> bool {
        self.otlp_enabled
    }
}

/// One `write_runtime_status(...)` call in the probe sequence.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuntimeStatusUpdate {
    pub gateway_state: Option<String>,
    pub active_agents: Option<i64>,
    pub platform: Option<String>,
    pub platform_state: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

impl RuntimeStatusUpdate {
    pub fn gateway(gateway_state: &str, active_agents: i64) -> Self {
        Self {
            gateway_state: Some(gateway_state.to_string()),
            active_agents: Some(active_agents),
            ..Default::default()
        }
    }

    pub fn platform(platform: &str, platform_state: &str) -> Self {
        Self {
            platform: Some(platform.to_string()),
            platform_state: Some(platform_state.to_string()),
            ..Default::default()
        }
    }

    pub fn platform_fatal(platform: &str, error_code: &str, error_message: &str) -> Self {
        Self {
            platform: Some(platform.to_string()),
            platform_state: Some("fatal".to_string()),
            error_code: Some(error_code.to_string()),
            error_message: Some(error_message.to_string()),
            ..Default::default()
        }
    }
}

/// The exact five `write_runtime_status` calls the probe makes, in order:
/// starting/0, running/2, slack running, slack fatal, stopped/0.
pub fn probe_status_sequence() -> Vec<RuntimeStatusUpdate> {
    vec![
        RuntimeStatusUpdate {
            gateway_state: Some("starting".to_string()),
            active_agents: Some(0),
            ..Default::default()
        },
        RuntimeStatusUpdate::gateway("running", 2),
        RuntimeStatusUpdate::platform("slack", "running"),
        RuntimeStatusUpdate::platform_fatal("slack", "auth_failed", PROBE_FATAL_MESSAGE),
        RuntimeStatusUpdate {
            gateway_state: Some("stopped".to_string()),
            active_agents: Some(0),
            ..Default::default()
        },
    ]
}

/// A single parsed capture-collector JSONL row (only `path` is asserted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRecord {
    pub path: String,
}

/// Typed failures for the pure probe tail. Messages mirror the upstream
/// `SystemExit` strings where one exists.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeError {
    MissingLogPath,
    InvalidEndpoint(String),
    InvalidWait(f64),
    MalformedRow { line: usize, reason: String },
    MissingPath(String),
    ExporterDisabled(String),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingLogPath => write!(f, "--log is required"),
            Self::InvalidEndpoint(ep) => write!(f, "invalid --endpoint: {ep}"),
            Self::InvalidWait(w) => write!(f, "invalid --wait: {w}"),
            Self::MalformedRow { line, reason } => write!(f, "capture log line {line}: {reason}"),
            Self::MissingPath(path) => write!(f, "missing {path} request"),
            Self::ExporterDisabled(reason) => {
                write!(f, "gateway health exporter did not enable: {reason}")
            }
        }
    }
}

impl std::error::Error for ProbeError {}

/// Fail closed when the exporter runtime reports `enabled == false`.
pub fn ensure_exporter_enabled(enabled: bool, reason: &str) -> Result<(), ProbeError> {
    if enabled {
        Ok(())
    } else {
        Err(ProbeError::ExporterDisabled(reason.to_string()))
    }
}

/// Strip one UTF-8 BOM, mirroring `read_text(encoding="utf-8-sig")`.
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Parse capture-collector JSONL: skip blank lines, require a string `path`
/// per row. Returns records in file order.
pub fn parse_capture_log(text: &str) -> Result<Vec<CaptureRecord>, ProbeError> {
    let text = strip_bom(text);
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).map_err(|e| ProbeError::MalformedRow {
            line: line_no,
            reason: e.to_string(),
        })?;
        match value.get("path").and_then(|v| v.as_str()) {
            Some(path) => out.push(CaptureRecord {
                path: path.to_string(),
            }),
            None => {
                return Err(ProbeError::MalformedRow {
                    line: line_no,
                    reason: "missing string \"path\"".to_string(),
                });
            }
        }
    }
    Ok(out)
}

/// Sorted, de-duplicated request paths, mirroring `sorted(paths)`.
pub fn sorted_unique_paths(records: &[CaptureRecord]) -> Vec<String> {
    let set: BTreeSet<&str> = records.iter().map(|r| r.path.as_str()).collect();
    set.into_iter().map(str::to_string).collect()
}

/// Require `/v1/traces`, `/v1/logs`, and `/v1/metrics`, in that order, so the
/// first missing path matches the upstream `SystemExit` text.
pub fn validate_required_paths(paths: &[String]) -> Result<(), ProbeError> {
    for required in REQUIRED_PATHS {
        if !paths.iter().any(|p| p == required) {
            return Err(ProbeError::MissingPath(required.to_string()));
        }
    }
    Ok(())
}

/// Summary printed by the probe: `{hermes_home, requests, paths}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSummary {
    pub hermes_home: String,
    pub requests: usize,
    pub paths: Vec<String>,
}

impl ProbeSummary {
    pub fn to_json(&self) -> String {
        let paths: Vec<serde_json::Value> =
            self.paths.iter().map(|p| serde_json::Value::String(p.clone())).collect();
        serde_json::json!({
            "hermes_home": self.hermes_home,
            "requests": self.requests,
            "paths": paths,
        })
        .to_string()
    }
}

/// Pure probe tail: parse the capture log, validate required signals, and
/// build the summary. `requests` counts rows (not unique paths), matching
/// `len(rows)` upstream.
pub fn run_probe_validation(hermes_home: &str, capture_text: &str) -> Result<ProbeSummary, ProbeError> {
    let records = parse_capture_log(capture_text)?;
    let paths = sorted_unique_paths(&records);
    validate_required_paths(&paths)?;
    Ok(ProbeSummary {
        hermes_home: hermes_home.to_string(),
        requests: records.len(),
        paths,
    })
}

/// Live-operation seam: OTLP HTTP, emitter flush, sleep, status writes, and
/// the capture-log read belong to the caller. The module never touches the
/// network, spawns threads, or reads the filesystem itself.
pub trait ProbeExecutor {
    fn write_status(&mut self, update: &RuntimeStatusUpdate);
    fn flush_emitter(&mut self, timeout_secs: f64);
    fn sleep_secs(&mut self, secs: f64);
    fn shutdown_export(&mut self);
    fn read_capture_log(&self) -> Result<String, String>;
}
