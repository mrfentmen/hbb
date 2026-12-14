//! Data shapes shared by the code-health measurers and the comparison.
//!
//! PARITY: `scripts/code_health/model.py` @ a6d60ed (whole module, 80 LOC).
//!
//! Upstream uses frozen/hashable `Hit` as a `Counter` key; here `Hit` derives
//! `Hash` + `Eq` and the counters are `HashMap`s with the same observable
//! behavior (counts plus per-hit reporting lines). `Counter[Hit]` has no
//! removal API in use upstream, so none is ported.

use std::collections::HashMap;

/// Scope label for module-level hits.
pub const MODULE_SCOPE: &str = "<module>";

/// One function (Python def, TS function/method/arrow) and its metrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub qualname: String,
    pub line: i64,
    pub metrics: HashMap<String, i64>,
    pub body_hash: String,
    /// Nearest enclosing function (nested defs are their own units).
    pub parent: Option<String>,
    /// Last line of the unit. `None` when the measurer does not report it
    /// (the comparison then estimates the span).
    pub end_line: Option<i64>,
}

impl Unit {
    pub fn new(
        qualname: impl Into<String>,
        line: i64,
        metrics: HashMap<String, i64>,
        body_hash: impl Into<String>,
    ) -> Self {
        Self {
            qualname: qualname.into(),
            line,
            metrics,
            body_hash: body_hash.into(),
            parent: None,
            end_line: None,
        }
    }
}

/// A pattern-rule fingerprint: never a line number, so edits above don't move it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hit {
    pub rule: String,
    pub scope: String,
    pub text: String,
}

impl Hit {
    pub fn new(rule: impl Into<String>, scope: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            rule: rule.into(),
            scope: scope.into(),
            text: text.into(),
        }
    }
}

/// Per-file measurement: metrics, units, rule hits, and source context.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileMeasure {
    pub path: String,
    pub metrics: HashMap<String, i64>,
    pub units: HashMap<String, Unit>,
    pub hits: HashMap<Hit, usize>,
    /// Line numbers of each hit occurrence, for reporting only.
    pub hit_lines: HashMap<Hit, Vec<i64>>,
    /// 1-based line -> source text, for messages.
    pub lines: Vec<String>,
    /// 1-based line -> text of the real comment tokens on it (allow
    /// directives live only here, so a string literal that happens to say
    /// "health: allow" waives nothing).
    pub comments: HashMap<i64, String>,
    /// Why this file could not be measured (unparseable, measurer failure):
    /// a measurement gap must fail the check, never read as "no findings".
    pub error: Option<String>,
}

impl FileMeasure {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Default::default()
        }
    }

    /// The line's code with its comment removed and whitespace normalised:
    /// the identity of a violation, so editing or dropping a comment (an
    /// allow included) never makes old debt look new.
    pub fn code_line(&self, line_no: i64) -> String {
        let mut line = self.source_line(line_no).to_string();
        if let Some(comment) = self.comments.get(&line_no) {
            if !comment.is_empty() && line.contains(comment.as_str()) {
                if let Some(idx) = line.rfind(comment.as_str()) {
                    line.truncate(idx);
                }
            }
        }
        line.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub fn add_hit(&mut self, rule: impl Into<String>, scope: impl Into<String>, line_no: i64) {
        let hit = Hit::new(rule, scope, self.code_line(line_no));
        *self.hits.entry(hit.clone()).or_insert(0) += 1;
        self.hit_lines.entry(hit).or_default().push(line_no);
    }

    pub fn source_line(&self, line_no: i64) -> &str {
        if line_no >= 1 && (line_no as usize) <= self.lines.len() {
            &self.lines[(line_no as usize) - 1]
        } else {
            ""
        }
    }
}

/// One reportable violation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub rule: String,
    pub scope: String,
    pub line: i64,
    pub detail: String,
    pub blocking: bool,
    pub allowed_reason: Option<String>,
}

impl Finding {
    pub fn new(
        path: impl Into<String>,
        rule: impl Into<String>,
        scope: impl Into<String>,
        line: i64,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            rule: rule.into(),
            scope: scope.into(),
            line,
            detail: detail.into(),
            blocking: true,
            allowed_reason: None,
        }
    }
}
