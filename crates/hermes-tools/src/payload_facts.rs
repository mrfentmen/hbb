//! Termux bionic payload facts, ported from
//! `scripts/termux/payload_facts.py` @ a6d60ed (48 LOC).
//!
//! Upstream `write_facts` records the bionic tool facts, writes
//! `native-wheels.json` from the build set, then assembles the prepared
//! fixed-prefix agent with the TUI product as the only frontend. The
//! lockfile read (`pm.lock.Lockfile`), tool binaries (`pm.registry`),
//! fact recording (`scripts.bundles.payload.record_tools`), and the agent
//! assembly (`scripts.build.agent.assemble`) are seams owned by other
//! ledger rows; this module owns the orchestration constants and every
//! pure derivation: the tool list, the target pin, build-set parsing,
//! `native-wheels.json` rendering, `dependency_site`, and the
//! `AgentInputs` path derivation with its missing-pin error.

use std::fmt;
use std::path::{Path, PathBuf};

/// Upstream `PAYLOAD_TOOLS`: every tool the bionic payload must record.
pub const PAYLOAD_TOOLS: [&str; 6] = ["python", "node", "uv", "npm", "ffmpeg", "ripgrep"];

/// Upstream hardcoded target. Never the host's version or sysconfig.
pub const TARGET: &str = "linux-arm64-bionic";

/// Upstream `scripts.build.inputs.RESOURCE_ENV` keys, in definition order.
pub const RESOURCE_ENV: [(&str, &str); 5] = [
    ("skills", "HERMES_BUNDLED_SKILLS"),
    ("optional-skills", "HERMES_OPTIONAL_SKILLS"),
    ("plugins", "HERMES_BUNDLED_PLUGINS"),
    ("locales", "HERMES_BUNDLED_LOCALES"),
    ("optional-mcps", "HERMES_OPTIONAL_MCPS"),
];

/// Upstream `write_facts` failure when the bionic Python pin or executable
/// is missing: `raise ValueError("bionic Python pin/executable missing")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadFactsError {
    MissingPythonPin,
}

impl fmt::Display for PayloadFactsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPythonPin => f.write_str("bionic Python pin/executable missing"),
        }
    }
}

impl std::error::Error for PayloadFactsError {}

/// Upstream `record_tools(payload, lock_path, target, {name: name ...})`:
/// each payload tool maps to its own store entry name, in `PAYLOAD_TOOLS` order.
pub fn tool_entries() -> [(&'static str, &'static str); 6] {
    let [a, b, c, d, e, f] = PAYLOAD_TOOLS;
    [(a, a), (b, b), (c, c), (d, d), (e, e), (f, f)]
}

/// Upstream `args.payload / "app/pm/lock.json"`.
pub fn lock_path_for(payload: &Path) -> PathBuf {
    payload.join("app").join("pm").join("lock.json")
}

/// Upstream `AgentInputs` path bundle derived in `write_facts`.
/// `repo`, `placement`, and `target` are the hardcoded values; every other
/// path derives from `payload` except `frontends.tui`, which is the
/// resolved `--tui-product` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadAgentInputs {
    pub project: PathBuf,
    pub code: PathBuf,
    pub repo: String,
    pub placement: String,
    pub target: String,
    pub python: PathBuf,
    pub site_packages: PathBuf,
    pub environment: PathBuf,
    pub tools: PathBuf,
    pub pm_runtime: PathBuf,
    pub resources: Vec<(String, PathBuf)>,
    pub tui: PathBuf,
    pub stamp: PathBuf,
}

/// Upstream `scripts.build.inputs.dependency_site`: providers know the
/// target pin; the builder's interpreter is irrelevant.
pub fn dependency_site(environment: &Path, python_version: &str, target: &str) -> PathBuf {
    let base = python_version.split('+').next().unwrap_or(python_version);
    let minor = base.rsplit_once('.').map(|(m, _)| m).unwrap_or(base);
    if target.starts_with("win32") {
        environment.join("Lib").join("site-packages")
    } else {
        environment.join(format!("lib/python{minor}/site-packages"))
    }
}

/// Derive the `AgentInputs` paths `write_facts` passes to `assemble`.
///
/// `python_version` is `Lockfile(lock_path).version("python")` and
/// `python_binary` is `get_package("python").binary(...)`; either missing
/// is the upstream `ValueError`. Callers that need existence checks pass
/// the already-resolved values in.
pub fn resolve_agent_inputs(
    payload: &Path,
    tui: &Path,
    python_version: Option<&str>,
    python_binary: Option<PathBuf>,
) -> Result<PayloadAgentInputs, PayloadFactsError> {
    let (version, python) = match (python_version, python_binary) {
        (Some(v), Some(p)) => (v, p),
        _ => return Err(PayloadFactsError::MissingPythonPin),
    };
    let repo = payload.join("app");
    let environment = payload.join("venv");
    Ok(PayloadAgentInputs {
        project: repo.join("pyproject.toml"),
        code: repo.clone(),
        repo: "app".to_string(),
        placement: "fixed".to_string(),
        target: TARGET.to_string(),
        python,
        site_packages: dependency_site(&environment, version, TARGET),
        environment: environment.clone(),
        tools: payload.join("tools"),
        pm_runtime: payload.join("pm-runtime"),
        resources: RESOURCE_ENV
            .iter()
            .map(|(name, _)| ((*name).to_string(), repo.join(name)))
            .collect(),
        tui: tui.to_path_buf(),
        stamp: repo.join("install-stamp.json"),
    })
}

/// Upstream build-set parsing: `utf-8-sig` text, one native wheel per
/// non-blank stripped line. The leading BOM is discarded.
pub fn parse_build_set(text: &str) -> Vec<String> {
    text.strip_prefix('\u{FEFF}')
        .unwrap_or(text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Escape one string exactly as Python `json.dumps` does with its defaults
/// (`ensure_ascii=True`, separators `(", ", ": ")` handled by the caller).
fn escape_json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x7f => out.push(c),
            c => {
                let n = c as u32;
                if n <= 0xffff {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    // Surrogate pair, matching json.dumps(ensure_ascii=True).
                    let v = n - 0x1_0000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (v >> 10),
                        0xdc00 + (v & 0x3ff)
                    ));
                }
            }
        }
    }
    out.push('"');
    out
}

/// Render `native-wheels.json`: `json.dumps(natives) + "\n"` with Python
/// default separators, so multi-element lists use `", "`.
pub fn render_native_wheels(natives: &[String]) -> String {
    let mut out = String::from("[");
    for (i, native) in natives.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&escape_json_string(native));
    }
    out.push_str("]\n");
    out
}
