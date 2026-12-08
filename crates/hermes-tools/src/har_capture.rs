//! HAR capture plan, ported from
//! `optional-skills/web-development/har-derived-api-client/scripts/har_capture.py`
//! @ a6d60ed (72 LOC).
//!
//! Pure part: action-spec parsing (`run_action`'s `split(":", 2)` dispatch),
//! capture-config defaults (`--wait 3.0`, `record_har_content="embed"`,
//! `channel="chromium"`), and the per-action run loop.
//!
//! Executor seam: launching Chromium via Playwright (`sync_playwright`,
//! `record_har_path`, `wait_for_load_state("networkidle")`, HAR flush on
//! `context.close()`) needs a real browser backend that the frozen
//! `crates/hermes-tools/Cargo.toml` cannot provide. A future executor owns
//! that backend and drives it through [`PageDriver`]; this module never
//! touches a browser. Failing-action semantics are load-bearing upstream
//! ("a failing action raises before the HAR is flushed -- you get no
//! file"): [`run_actions`] returns on the first driver error, so the caller
//! must not flush a HAR when it returns `Err`.

/// Default trailing idle seconds (`--wait 3.0`) so late XHRs land in the HAR.
pub const DEFAULT_WAIT_SECS: f64 = 3.0;
/// `page.wait_for_load_state("networkidle", timeout=15000)` per action.
pub const NETWORK_IDLE_TIMEOUT_MS: u64 = 15_000;
/// `record_har_content="embed"` keeps response bodies in the HAR.
pub const RECORD_HAR_CONTENT: &str = "embed";
/// `p.chromium.launch(channel="chromium")`.
pub const BROWSER_CHANNEL: &str = "chromium";

/// One parsed `--action` spec. Mirrors `run_action`'s five kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `fill:SELECTOR:TEXT`
    Fill { selector: String, text: String },
    /// `press:SELECTOR:KEY`
    Press { selector: String, key: String },
    /// `click:SELECTOR`
    Click { selector: String },
    /// `goto:URL` (the URL is rejoined, so `http://...` survives).
    Goto { url: String },
    /// `sleep:SECONDS`
    Sleep { seconds: f64 },
}

/// Typed failures for action parsing, config validation, and driver errors.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum HarCaptureError {
    /// Upstream `raise ValueError(f"unknown action: {spec}")`.
    #[error("unknown action: {0}")]
    UnknownAction(String),
    /// Upstream `IndexError` from `parts[1]`/`parts[2]` on a short spec.
    #[error("action '{spec}' of kind '{kind}' is missing its argument")]
    MissingField { kind: String, spec: String },
    /// Upstream `float(parts[1])` failure inside `sleep:`.
    #[error("action '{spec}' has an invalid sleep duration '{value}'")]
    InvalidSleep { spec: String, value: String },
    /// `--wait` must be finite and non-negative (`time.sleep` rejects else).
    #[error("invalid wait seconds: {0}")]
    InvalidWait(f64),
    /// A driver (browser) call failed; aborts the run before any HAR flush.
    #[error("driver failed: {0}")]
    Driver(String),
}

/// Parse one `--action` spec with upstream's `split(":", 2)` semantics.
pub fn parse_action_spec(spec: &str) -> Result<Action, HarCaptureError> {
    let mut parts = spec.splitn(3, ':');
    let kind = parts.next().unwrap_or("");
    match kind {
        "fill" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let text = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            Ok(Action::Fill {
                selector: selector.to_string(),
                text: text.to_string(),
            })
        }
        "press" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let key = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            Ok(Action::Press {
                selector: selector.to_string(),
                key: key.to_string(),
            })
        }
        "click" => {
            let selector = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            Ok(Action::Click {
                selector: selector.to_string(),
            })
        }
        "goto" => {
            let first = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let url = match parts.next() {
                Some(rest) => format!("{first}:{rest}"),
                None => first.to_string(),
            };
            Ok(Action::Goto { url })
        }
        "sleep" => {
            let raw = parts
                .next()
                .ok_or_else(|| HarCaptureError::MissingField {
                    kind: kind.to_string(),
                    spec: spec.to_string(),
                })?;
            let seconds: f64 = raw.parse().map_err(|_| HarCaptureError::InvalidSleep {
                spec: spec.to_string(),
                value: raw.to_string(),
            })?;
            Ok(Action::Sleep { seconds })
        }
        _ => Err(HarCaptureError::UnknownAction(spec.to_string())),
    }
}

/// Validated capture plan: positional `url` + `har_path`, `--wait`,
/// `--headed`, and the parsed `--action` list in order.
#[derive(Debug, Clone, PartialEq)]
pub struct HarCaptureConfig {
    pub url: String,
    pub har_path: String,
    pub wait_secs: f64,
    pub headed: bool,
    pub actions: Vec<Action>,
}

impl HarCaptureConfig {
    /// Build a plan; parses every action spec in order. `wait_secs=None`
    /// selects upstream's `--wait 3.0` default.
    pub fn new(
        url: impl Into<String>,
        har_path: impl Into<String>,
        wait_secs: Option<f64>,
        headed: bool,
        action_specs: &[&str],
    ) -> Result<Self, HarCaptureError> {
        let wait_secs = wait_secs.unwrap_or(DEFAULT_WAIT_SECS);
        if !wait_secs.is_finite() || wait_secs < 0.0 {
            return Err(HarCaptureError::InvalidWait(wait_secs));
        }
        let mut actions = Vec::with_capacity(action_specs.len());
        for spec in action_specs {
            actions.push(parse_action_spec(spec)?);
        }
        Ok(Self {
            url: url.into(),
            har_path: har_path.into(),
            wait_secs,
            headed,
            actions,
        })
    }
}

/// Executor seam for the real browser. The future Playwright/Chromium owner
/// implements this; `record_har_path`, `domcontentloaded` + `networkidle`
/// waits, the trailing `time.sleep(wait)`, and the HAR flush on
/// `context.close()` all live there, not here.
pub trait PageDriver {
    fn fill(&mut self, selector: &str, text: &str) -> Result<(), HarCaptureError>;
    fn press(&mut self, selector: &str, key: &str) -> Result<(), HarCaptureError>;
    fn click(&mut self, selector: &str) -> Result<(), HarCaptureError>;
    fn goto(&mut self, url: &str) -> Result<(), HarCaptureError>;
    fn sleep_secs(&mut self, seconds: f64) -> Result<(), HarCaptureError>;
    /// `wait_for_load_state("networkidle")`; failures are swallowed by
    /// [`run_actions`] because some pages never fully idle.
    fn wait_for_network_idle(&mut self) -> Result<(), HarCaptureError>;
}

/// Run the parsed actions in order. Mirrors upstream's loop: each action,
/// then a best-effort `networkidle` wait. The first action/driver error
/// aborts with `Err` (no HAR flush); idle-wait errors are ignored.
pub fn run_actions(driver: &mut impl PageDriver, actions: &[Action]) -> Result<(), HarCaptureError> {
    for action in actions {
        match action {
            Action::Fill { selector, text } => driver.fill(selector, text)?,
            Action::Press { selector, key } => driver.press(selector, key)?,
            Action::Click { selector } => driver.click(selector)?,
            Action::Goto { url } => driver.goto(url)?,
            Action::Sleep { seconds } => driver.sleep_secs(*seconds)?,
        }
        let _ = driver.wait_for_network_idle();
    }
    Ok(())
}
