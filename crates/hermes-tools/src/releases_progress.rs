//! Progress logging for release automation.
//!
//! PARITY: `scripts/releases/progress.py` @ a6d60ed (78 LOC, whole module).
//!
//! Everything goes to stderr, flushed, so stdout stays the machine-readable
//! result (the sequencer prints its steps as JSON there). On GitHub Actions
//! the `::group::` / `::notice::` lines render as collapsible sections and
//! annotations; locally they read as plain prefixed lines.
//!
//! Module name: the upstream leaf `progress` is too generic for the shared
//! `hermes-tools` namespace, so this port lives at
//! `hermes_tools::releases_progress`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `log` uses `print(..., flush=True)`; [`log`] uses `eprintln!`
//!   (stderr is line-flushed by the standard library).
//! - Python `group` is a timing context manager; here the exact stderr lines
//!   are pure formatters ([`format_group_open`], [`format_group_success`],
//!   [`format_group_failure`], [`format_group_end`]) and call sites measure
//!   with [`Instant`]. The failure line's `BaseException` catch-and-reraise
//!   maps to the caller logging [`format_group_failure`] before propagating
//!   its own `Result::Err`.
//! - Python `logged_run` tags the wrapper with `_progress_logged` so wrapping
//!   twice is identity; [`LoggedRun`] already is the wrapper type, so
//!   [`LoggedRun::rewrap`] is identity by value and a second log pass cannot
//!   happen.
//! - The failure kind is the Python exception class name upstream; here it is
//!   the short Rust error type name (`foo::Bar` renders as `Bar`).
//! - An empty title (`Some("")`) renders without the title part, matching
//!   Python's falsy-`title` branch.
//! - Truncation counts Unicode scalar values, matching Python `len`/slicing.

use std::fmt::Display;
use std::time::Instant;

/// Long argv values (release bodies, JSON payloads) are cut in command logs.
///
/// PARITY: `_ARG_LIMIT = 160`.
pub const ARG_LIMIT: usize = 160;

/// Write a line to stderr, flushed.
///
/// PARITY: `log`.
pub fn log(message: &str) {
    eprintln!("{message}");
}

/// Render a GitHub Actions notice annotation (or a plain line locally).
///
/// PARITY: `notice`.
pub fn format_notice(message: &str, title: Option<&str>) -> String {
    match title.filter(|t| !t.is_empty()) {
        Some(t) => format!("::notice title={t}::{message}"),
        None => format!("::notice::{message}"),
    }
}

/// Render a GitHub Actions warning annotation.
///
/// PARITY: `warning`.
pub fn format_warning(message: &str, title: Option<&str>) -> String {
    match title.filter(|t| !t.is_empty()) {
        Some(t) => format!("::warning title={t}::{message}"),
        None => format!("::warning::{message}"),
    }
}

/// Render a GitHub Actions error annotation.
///
/// PARITY: `error`.
pub fn format_error(message: &str, title: Option<&str>) -> String {
    match title.filter(|t| !t.is_empty()) {
        Some(t) => format!("::error title={t}::{message}"),
        None => format!("::error::{message}"),
    }
}

/// Emit a notice annotation to stderr.
///
/// PARITY: `notice`.
pub fn notice(message: &str, title: Option<&str>) {
    log(&format_notice(message, title));
}

/// Emit a warning annotation to stderr.
///
/// PARITY: `warning`.
pub fn warning(message: &str, title: Option<&str>) {
    log(&format_warning(message, title));
}

/// Emit an error annotation to stderr.
///
/// PARITY: `error`.
pub fn error(message: &str, title: Option<&str>) {
    log(&format_error(message, title));
}

/// Render the collapsible-section opener.
///
/// PARITY: `group` entry (`log(f"::group::{title}")`).
pub fn format_group_open(title: &str) -> String {
    format!("::group::{title}")
}

/// Render the collapsible-section closer.
///
/// PARITY: `group` exit (`log("::endgroup::")`, both arms).
pub fn format_group_end() -> &'static str {
    "::endgroup::"
}

/// Render a successful section close with its elapsed time.
///
/// PARITY: `group` exit (`log(f"✓ {title} ({elapsed:.1f}s)")`).
pub fn format_group_success(title: &str, elapsed_secs: f64) -> String {
    format!("✓ {title} ({elapsed_secs:.1}s)")
}

/// Render a failed section close with its elapsed time and cause.
///
/// PARITY: `group` except arm
/// (`log(f"✗ {title} failed after {elapsed:.1f}s: {kind}: {exc}")`).
pub fn format_group_failure(title: &str, elapsed_secs: f64, kind: &str, message: &str) -> String {
    format!("✗ {title} failed after {elapsed_secs:.1}s: {kind}: {message}")
}

/// Truncate one argv value to [`ARG_LIMIT`] chars and escape newlines.
///
/// PARITY: the per-arg body of `describe_command`.
fn truncate_arg(text: &str) -> String {
    let count = text.chars().count();
    let shown = if count > ARG_LIMIT {
        let head: String = text.chars().take(ARG_LIMIT).collect();
        format!("{head}…(+{} chars)", count - ARG_LIMIT)
    } else {
        text.to_string()
    };
    shown.replace('\n', "\\n")
}

/// Render an argv list for command logs: long values cut, newlines escaped.
///
/// PARITY: `describe_command`.
pub fn describe_command<S: AsRef<str>>(argv: &[S]) -> String {
    argv.iter()
        .map(|arg| truncate_arg(arg.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Count the `(N lines)` figure: 0 for empty output, else newlines + 1.
///
/// PARITY: `lines = result.count("\n") + 1 if result else 0` (a trailing
/// newline counts as one more line, exactly as upstream).
pub fn count_output_lines(output: &str) -> usize {
    if output.is_empty() {
        0
    } else {
        output.matches('\n').count() + 1
    }
}

fn line_word(count: usize) -> &'static str {
    if count == 1 {
        "line"
    } else {
        "lines"
    }
}

/// Render the `  $ ...` command-echo line.
///
/// PARITY: `logged_run` wrapper (`log(f"  $ {describe_command(argv)}")`).
pub fn format_run_start<S: AsRef<str>>(argv: &[S]) -> String {
    format!("  $ {}", describe_command(argv))
}

/// Render the `    ↳ ok in ... (...)` outcome line.
///
/// PARITY: `logged_run` success arm
/// (`log(f"    ↳ ok in {elapsed:.1f}s ({lines} line{s})")`).
pub fn format_run_ok(elapsed_secs: f64, output: &str) -> String {
    let lines = count_output_lines(output);
    format!(
        "    ↳ ok in {elapsed_secs:.1}s ({lines} {})",
        line_word(lines)
    )
}

/// Render the `    ↳ failed after ...` outcome line.
///
/// PARITY: `logged_run` except arm
/// (`log(f"    ↳ failed after {elapsed:.1f}s: {kind}: {exc}")`).
pub fn format_run_failure(elapsed_secs: f64, kind: &str, message: &str) -> String {
    format!("    ↳ failed after {elapsed_secs:.1}s: {kind}: {message}")
}

/// Short Rust type name (`foo::Bar` renders as `Bar`).
///
/// PARITY SEAM: upstream interpolates the Python exception class name; the
/// caller supplies `E`, so the Rust error type name takes that slot.
fn short_type_name<T>() -> String {
    std::any::type_name::<T>()
        .rsplit("::")
        .next()
        .unwrap_or("?")
        .to_string()
}

/// A `run(argv) -> String` command runner with progress logging.
///
/// PARITY: `logged_run`. Wrap once with [`LoggedRun::new`]; wrapping is
/// structural, so [`LoggedRun::rewrap`] (the `_progress_logged` identity
/// case) returns the value unchanged instead of nesting a second log pass.
/// Failures log and propagate unchanged, exactly like the `raise` in the
/// upstream except arm.
pub struct LoggedRun<F> {
    run: F,
}

impl<F> LoggedRun<F> {
    /// Wrap a `run(argv) -> Result<String, E>` callable.
    pub fn new(run: F) -> Self {
        Self { run }
    }

    /// Identity for an already-wrapped runner (upstream's `_progress_logged`
    /// early return). Consumes and returns the same value, adding no log pass.
    pub fn rewrap(self) -> Self {
        self
    }

    /// Borrow the wrapped callable.
    pub fn inner(&self) -> &F {
        &self.run
    }

    /// Unwrap back to the raw callable.
    pub fn into_inner(self) -> F {
        self.run
    }

    /// Run `argv`, emitting the echo and outcome lines to `emit`.
    pub fn call<E: Display>(
        &self,
        argv: &[String],
        emit: &mut dyn FnMut(&str),
    ) -> Result<String, E>
    where
        F: Fn(&[String]) -> Result<String, E>,
    {
        emit(&format_run_start(argv));
        let started = Instant::now();
        match (self.run)(argv) {
            Ok(output) => {
                emit(&format_run_ok(started.elapsed().as_secs_f64(), &output));
                Ok(output)
            }
            Err(err) => {
                emit(&format_run_failure(
                    started.elapsed().as_secs_f64(),
                    &short_type_name::<E>(),
                    &err.to_string(),
                ));
                Err(err)
            }
        }
    }

    /// Run `argv`, emitting the echo and outcome lines to stderr.
    ///
    /// PARITY: the upstream call shape `run = logged_run(run); run(argv)`.
    pub fn call_stderr<E: Display>(&self, argv: &[String]) -> Result<String, E>
    where
        F: Fn(&[String]) -> Result<String, E>,
    {
        self.call(argv, &mut |line| log(line))
    }
}
