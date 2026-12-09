//! Measure a set of files in one tree (a revision or the working tree).
//!
//! PARITY: `scripts/code_health/measure.py` @ a6d60ed (209 LOC, ported 1:1
//! for the working-tree and blob paths the measurer owns).
//!
//! The measurer turns file text into [`FileMeasure`]s: line tables, comment
//! tables, function units, child-adjusted CC, ruff hits, AST-checker hits
//! and regex hits on executable lines. Blob reads, temp staging, pattern
//! loading and every line-level transform below are real; the language
//! backends that need a Python AST, the pinned ruff binary or node
//! (`py_structure`, `py_rules`, `ruff_runner`, `ts_measure`) arrive as
//! [`MeasureBackends`] so this module never shells out itself and never
//! parses Python with a regex.
//!
//! SEAMS (documented):
//! * `structure` / `python_rule_hits`: the `py_structure.measure_structure`
//!   and `py_rules.CHECKERS` ports own the canonical tree; until they land,
//!   callers supply them. The applying logic (scopes, `rule_applies`, hit
//!   recording) is here and is real.
//! * `ruff_results` / `ts_results`: the `ruff_runner.run_ruff` and
//!   `ts_measure.measure_ts` ports own the subprocesses; callers supply
//!   their outputs. Unknown ruff codes are ignored (the select list is built
//!   from [`RULES`], so an unknown code means pin drift the runner owns).
//! * [`original_path`]: the `MOVES` table lives in the compat port; with an
//!   empty table it is the identity, which is what this returns.
//! * Titles, fixes and `blocking` live in the config port; [`Rule`] carries
//!   only the routing fields measurement needs (`source`, `include`,
//!   `exclude`, `pattern_id`).
//! * The Python tokenizer is reimplemented on `char`s: AST byte offsets do
//!   not exist here, so there is no `char_col` equivalent. Line splitting is
//!   on `\n` (`\r\n` normalized); the other `str.splitlines` breaks stay
//!   inline and are never blanked, so blanked text keeps its line numbers.
//! * `def f(): "doc"` on one line stays visible (a `:` never opens a
//!   statement here): fail-closed toward the rules. Bare f-strings are never
//!   blanked (upstream they are `JoinedStr`, not `Constant`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Repo-relative path of the regex-pattern data file.
pub const PATTERNS_FILE: &str = "scripts/ci/profile_scope_patterns.json";
/// Scope name for hits at module top level (mirrors `model.MODULE_SCOPE`).
pub const MODULE_SCOPE: &str = "<module>";

const TESTS: &[&str] = &["tests/*", "*/tests/*", "tests-js/*", "*/conftest.py"];
const SINGLE_PROFILE: &[&str] = &[
    "tests/*",
    "*/tests/*",
    "tests-js/*",
    "*/conftest.py",
    "scripts/*",
    "skills/*",
    "optional-skills/*",
    "evals/*",
    "setup.py",
];
const NO_PATHS: &[&str] = &[];
const PY_EXCLUDE: &[&str] = &["website/*", "*/node_modules/*", "node_modules/*"];
const TS_EXCLUDE: &[&str] = &[
    "website/*",
    "*/node_modules/*",
    "node_modules/*",
    "*.d.ts",
    "*/dist/*",
    "*/build/*",
    "*/generated/*",
    "*.generated.ts",
];
const F821_EXCLUDE: &[&str] = &["tui_gateway/*"];
const HX001_EXCLUDE: &[&str] = &[
    "tests/*",
    "*/tests/*",
    "tests-js/*",
    "*/conftest.py",
    "scripts/*",
    "skills/*",
    "optional-skills/*",
    "evals/*",
    "setup.py",
    "hermes_constants.py",
];
const HX015_EXCLUDE: &[&str] = &[
    "tests/*",
    "*/tests/*",
    "tests-js/*",
    "*/conftest.py",
    "evals/*",
];
const HX016_EXCLUDE: &[&str] = &[
    "tests/*",
    "*/tests/*",
    "tests-js/*",
    "*/conftest.py",
    "scripts/*",
    "skills/*",
    "optional-skills/*",
    "evals/*",
    "setup.py",
    "agent/runtime_scope.py",
    "hermes_constants.py",
    "agent/secret_scope.py",
    "tools/terminal_scope.py",
];
const PLC0415_INCLUDE: &[&str] = &["tools/*"];
const HX014_INCLUDE: &[&str] = &[
    "agent/auxiliary*.py",
    "agent/context_compressor*.py",
    "agent/turn_*.py",
];
const HX017_INCLUDE: &[&str] = &["gateway/*", "plugins/platforms/*"];
const HX018_INCLUDE: &[&str] = &["utils/*"];

/// One rule's routing fields (mirrors `config.Rule` minus title/fix/blocking,
/// which the config port owns and measurement never reads).
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub source: &'static str,
    pub include: &'static [&'static str],
    pub exclude: &'static [&'static str],
    pub pattern_id: &'static str,
}

/// The rule table `measure.py` routes through (mirrors `config.RULES`).
pub static RULES: &[Rule] = &[
    Rule { id: "S110", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "BLE001", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "E722", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "F821", source: "ruff", include: NO_PATHS, exclude: F821_EXCLUDE, pattern_id: "" },
    Rule { id: "F823", source: "ruff", include: NO_PATHS, exclude: NO_PATHS, pattern_id: "" },
    Rule { id: "F811", source: "ruff", include: NO_PATHS, exclude: NO_PATHS, pattern_id: "" },
    Rule { id: "F841", source: "ruff", include: NO_PATHS, exclude: NO_PATHS, pattern_id: "" },
    Rule { id: "RUF006", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "ASYNC230", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "ASYNC240", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "S113", source: "ruff", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX006", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX007", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX008", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX009", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX001", source: "ast", include: NO_PATHS, exclude: HX001_EXCLUDE, pattern_id: "" },
    Rule { id: "HX002", source: "ast", include: NO_PATHS, exclude: SINGLE_PROFILE, pattern_id: "" },
    Rule { id: "HX004", source: "ast", include: NO_PATHS, exclude: SINGLE_PROFILE, pattern_id: "" },
    Rule { id: "HX005", source: "ast", include: NO_PATHS, exclude: SINGLE_PROFILE, pattern_id: "" },
    Rule { id: "HX012", source: "ast", include: NO_PATHS, exclude: SINGLE_PROFILE, pattern_id: "" },
    Rule {
        id: "PS-P05",
        source: "regex",
        include: NO_PATHS,
        exclude: SINGLE_PROFILE,
        pattern_id: "P05",
    },
    Rule {
        id: "PS-P06",
        source: "regex",
        include: NO_PATHS,
        exclude: SINGLE_PROFILE,
        pattern_id: "P06",
    },
    Rule { id: "HX016", source: "ast", include: NO_PATHS, exclude: HX016_EXCLUDE, pattern_id: "" },
    Rule { id: "HX003", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX010", source: "ast", include: NO_PATHS, exclude: TESTS, pattern_id: "" },
    Rule { id: "PLC0415", source: "ruff", include: PLC0415_INCLUDE, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX011", source: "ast", include: NO_PATHS, exclude: NO_PATHS, pattern_id: "" },
    Rule { id: "HX015", source: "ast", include: NO_PATHS, exclude: HX015_EXCLUDE, pattern_id: "" },
    Rule { id: "HX013", source: "ast", include: TESTS, exclude: NO_PATHS, pattern_id: "" },
    Rule { id: "HX014", source: "ast", include: HX014_INCLUDE, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX017", source: "ast", include: HX017_INCLUDE, exclude: TESTS, pattern_id: "" },
    Rule { id: "HX018", source: "ast", include: HX018_INCLUDE, exclude: TESTS, pattern_id: "" },
];

/// Look a rule up by id (mirrors `config.RULES_BY_ID`).
pub fn rule_by_id(code: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.id == code)
}

/// The path before any move. The `MOVES` table lives in the compat port;
/// with an empty table this is the identity.
pub fn original_path(path: &str) -> &str {
    path
}

/// Parse `pattern` (starting at `[`); `None` when it is not a valid class.
/// Returns whether `against` matches and how many pattern chars were used.
fn match_class(pattern: &[char], against: char) -> Option<(bool, usize)> {
    let mut i = 1usize;
    let mut negate = false;
    if i < pattern.len() && (pattern[i] == '!' || pattern[i] == '^') {
        negate = true;
        i += 1;
    }
    let mut matched = false;
    let mut first = true;
    let mut closed = false;
    while i < pattern.len() {
        if pattern[i] == ']' && !first {
            closed = true;
            i += 1;
            break;
        }
        first = false;
        if i + 2 < pattern.len() && pattern[i + 1] == '-' && pattern[i + 2] != ']' {
            let (lo, hi) = (pattern[i], pattern[i + 2]);
            if lo <= against && against <= hi {
                matched = true;
            }
            i += 3;
        } else {
            if pattern[i] == against {
                matched = true;
            }
            i += 1;
        }
    }
    if !closed {
        return None;
    }
    Some((if negate { !matched } else { matched }, i))
}

/// Match `text` against a `fnmatch`-style glob (`*`, `?`, `[...]`).
fn fnmatch(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let mut pi = 0usize;
    let mut ti = 0usize;
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < txt.len() {
        if pi < pat.len() && pat[pi] == '[' {
            match match_class(&pat[pi..], txt[ti]) {
                Some((true, used)) => {
                    pi += used;
                    ti += 1;
                }
                Some((false, _)) => {
                    if let Some(s) = star {
                        pi = s + 1;
                        mark += 1;
                        ti = mark;
                    } else {
                        return false;
                    }
                }
                None => {
                    if pat[pi] == txt[ti] {
                        pi += 1;
                        ti += 1;
                    } else if let Some(s) = star {
                        pi = s + 1;
                        mark += 1;
                        ti = mark;
                    } else {
                        return false;
                    }
                }
            }
            continue;
        }
        if pi < pat.len() && (pat[pi] == '?' || pat[pi] == txt[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

fn matches_any(path: &str, globs: &[&str]) -> bool {
    let original = original_path(path);
    globs.iter().any(|glob| fnmatch(glob, original))
}

/// Whether `rule` judges `path` on the head side (mirrors
/// `config.rule_applies`).
pub fn rule_applies(rule: &Rule, path: &str) -> bool {
    if !rule.include.is_empty() && !matches_any(path, rule.include) {
        return false;
    }
    !matches_any(path, rule.exclude)
}

/// Whether a base file's hits of `rule` are counted (mirrors
/// `config.rule_applies_after_a_move`).
pub fn rule_applies_after_a_move(rule: &Rule, path: &str) -> bool {
    !matches_any(path, rule.exclude)
}

/// Language of a tracked path, or `None` when out of scope (mirrors
/// `config.in_scope`).
pub fn in_scope(path: &str) -> Option<&'static str> {
    if path.ends_with(".py") {
        if matches_any(path, PY_EXCLUDE) {
            None
        } else {
            Some("py")
        }
    } else if path.ends_with(".ts")
        || path.ends_with(".tsx")
        || path.ends_with(".mts")
        || path.ends_with(".cts")
    {
        if matches_any(path, TS_EXCLUDE) {
            None
        } else {
            Some("ts")
        }
    } else {
        None
    }
}

/// One function and its metrics (mirrors `model.Unit`).
#[derive(Debug, Clone)]
pub struct Unit {
    pub qualname: String,
    pub line: usize,
    pub metrics: HashMap<String, i64>,
    pub body_hash: String,
    pub parent: Option<String>,
    pub end_line: Option<usize>,
}

/// A pattern-rule fingerprint (mirrors `model.Hit`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hit {
    pub rule: String,
    pub scope: String,
    pub text: String,
}

/// Everything measured about one file (mirrors `model.FileMeasure`).
#[derive(Debug, Clone, Default)]
pub struct FileMeasure {
    pub path: String,
    pub metrics: HashMap<String, i64>,
    pub units: HashMap<String, Unit>,
    pub hits: HashMap<Hit, usize>,
    pub hit_lines: HashMap<Hit, Vec<usize>>,
    pub lines: Vec<String>,
    pub comments: HashMap<usize, String>,
    pub error: Option<String>,
}

impl FileMeasure {
    pub fn new(path: String, lines: Vec<String>) -> Self {
        Self {
            path,
            lines,
            metrics: HashMap::new(),
            units: HashMap::new(),
            hits: HashMap::new(),
            hit_lines: HashMap::new(),
            comments: HashMap::new(),
            error: None,
        }
    }

    pub fn source_line(&self, line_no: usize) -> &str {
        line_no
            .checked_sub(1)
            .and_then(|index| self.lines.get(index))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// The line's code with its comment removed and whitespace normalised.
    pub fn code_line(&self, line_no: usize) -> String {
        let mut line = self.source_line(line_no).to_string();
        if let Some(comment) = self.comments.get(&line_no) {
            if !comment.is_empty() {
                if let Some(pos) = line.rfind(comment.as_str()) {
                    line.truncate(pos);
                }
            }
        }
        line.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Record one hit of `rule` in `scope` at `line_no` (mirrors
    /// `FileMeasure.add_hit`).
    pub fn add_hit(&mut self, rule: String, scope: String, line_no: usize) {
        let hit = Hit { rule, scope, text: self.code_line(line_no) };
        *self.hits.entry(hit.clone()).or_insert(0) += 1;
        self.hit_lines.entry(hit).or_default().push(line_no);
    }
}

/// One def/class span for scope lookup (mirrors `py_structure.Span`).
#[derive(Debug, Clone)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub qualname: String,
}

/// Innermost-enclosing-scope lookup (mirrors `py_structure.ScopeIndex`).
#[derive(Debug, Clone, Default)]
pub struct ScopeIndex {
    spans: Vec<Span>,
    starts: Vec<usize>,
}

impl ScopeIndex {
    pub fn new(mut spans: Vec<Span>) -> Self {
        spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
        let starts = spans.iter().map(|span| span.start).collect();
        Self { spans, starts }
    }

    pub fn scope(&self, line: usize) -> &str {
        let end = self.starts.partition_point(|start| *start <= line);
        let mut best: &str = MODULE_SCOPE;
        let mut best_size: Option<usize> = None;
        for span in self.spans.iter().take(end) {
            if span.start <= line && line <= span.end {
                let size = span.end - span.start;
                if best_size.is_none() || size <= best_size.unwrap_or(usize::MAX) {
                    best_size = Some(size);
                    best = span.qualname.as_str();
                }
            }
        }
        best
    }
}

/// Per-file ruff output (mirrors `ruff_runner.RuffFile`).
#[derive(Debug, Clone, Default)]
pub struct RuffFile {
    pub cc_by_line: HashMap<usize, i64>,
    pub hits: Vec<(String, usize)>,
    pub errors: Vec<String>,
}

/// Why Python text did not parse (the `SyntaxError` branch of `_python`).
#[derive(Debug, Clone)]
pub struct SyntaxError {
    pub msg: String,
    pub line: Option<usize>,
}

impl SyntaxError {
    pub fn new(msg: impl Into<String>, line: Option<usize>) -> Self {
        Self { msg: msg.into(), line }
    }
}

/// One TypeScript unit from `ts_units.mjs` (the `units` rows of
/// `ts_measure.measure_ts`).
#[derive(Debug, Clone)]
pub struct TsUnitData {
    pub q: String,
    pub line: usize,
    pub cc: i64,
    pub func_lines: i64,
    pub nesting: i64,
    pub hash: String,
    pub end: Option<usize>,
}

/// One TypeScript file's `measure_ts` output.
#[derive(Debug, Clone, Default)]
pub struct TsFileData {
    pub units: Vec<TsUnitData>,
    pub comments: Vec<(usize, String)>,
    pub error: Option<String>,
}

/// Which side of a comparison is measured: head judges `include` scopes,
/// base counts hits outside `include` too (moved code keeps its violations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppliesMode {
    Head,
    Base,
}

impl AppliesMode {
    fn applies(self, rule: &Rule, path: &str) -> bool {
        match self {
            AppliesMode::Head => rule_applies(rule, path),
            AppliesMode::Base => rule_applies_after_a_move(rule, path),
        }
    }
}

/// The language backends `measure.py` imports. The `py_structure`,
/// `py_rules`, `ruff_runner` and `ts_measure` ports implement this; tests
/// supply fakes (test doubles live in `tests/`, never here).
pub trait MeasureBackends {
    fn ruff_results(&self, root: &Path, py_paths: &[String]) -> HashMap<String, RuffFile>;
    fn ts_results(&self, root: &Path, ts_paths: &[String]) -> HashMap<String, TsFileData>;
    fn structure(&self, fm: &mut FileMeasure, text: &str) -> Result<ScopeIndex, SyntaxError>;
    fn python_rule_hits(&self, text: &str) -> Vec<(String, usize)>;
}

/// Characters `str.splitlines()` breaks on; never blanked, so the blanked
/// text keeps its line numbers.
const LINE_BREAKS: &[char] = &[
    '\n', '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
    '\u{2029}',
];

/// Split source into lines the way the measurer numbers them: `\n`
/// separated with one trailing break dropped and `\r\n` normalized.
pub fn source_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    if text.ends_with('\n') {
        out.pop();
    }
    out
}

struct StringToken {
    start_line: usize,
    start_col: usize,
    end_line: usize,
    end_col: usize,
    fstring: bool,
}

struct CommentToken {
    line: usize,
    start_col: usize,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sig {
    Str(usize),
    Code,
    Semi,
    Newline,
}

/// Valid Python string prefix; the value tells whether it is an f-string.
fn string_prefix_kind(word: &str) -> Option<bool> {
    let lower = word.to_ascii_lowercase();
    match lower.as_str() {
        "" | "r" | "u" | "b" => Some(false),
        "f" => Some(true),
        "fr" | "rf" | "br" | "rb" => Some(lower.contains('f')),
        _ => None,
    }
}

/// Find a triple-quote close for `quote` starting at `(line, col)`.
fn find_triple_end(
    rows: &[Vec<char>],
    mut line: usize,
    mut col: usize,
    quote: char,
) -> Option<(usize, usize)> {
    while line < rows.len() {
        let row = &rows[line];
        let mut c = col;
        while c < row.len() {
            if row[c] == '\\' {
                c += 2;
                continue;
            }
            if row[c] == quote
                && c + 2 < row.len()
                && row[c + 1] == quote
                && row[c + 2] == quote
            {
                return Some((line, c + 3));
            }
            c += 1;
        }
        line += 1;
        col = 0;
    }
    None
}

/// Minimal Python lexer: string spans, comment spans and statement-shape
/// events. `lex_error` is set for unterminated strings/quotes and unbalanced
/// brackets (sources `tokenize` would reject).
fn lex_python(rows: &[Vec<char>]) -> (Vec<StringToken>, Vec<CommentToken>, Vec<Sig>, bool) {
    let mut strings = Vec::new();
    let mut comments = Vec::new();
    let mut sigs: Vec<Sig> = Vec::new();
    let mut lex_error = false;
    let mut bracket_depth: i32 = 0;
    let mut line = 0usize;
    let mut resume_col: Option<usize> = None;
    while line < rows.len() {
        let mut col = resume_col.take().unwrap_or(0);
        let mut jump: Option<(usize, usize)> = None;
        while col < rows[line].len() {
            let ch = rows[line][col];
            if ch == '#' {
                let comment: String = rows[line][col..].iter().collect();
                comments.push(CommentToken { line, start_col: col, text: comment });
                break;
            } else if ch == ';' {
                sigs.push(Sig::Semi);
                col += 1;
            } else if ch == '(' || ch == '[' || ch == '{' {
                bracket_depth += 1;
                if !matches!(sigs.last(), Some(Sig::Code)) {
                    sigs.push(Sig::Code);
                }
                col += 1;
            } else if ch == ')' || ch == ']' || ch == '}' {
                if bracket_depth > 0 {
                    bracket_depth -= 1;
                } else {
                    lex_error = true;
                }
                if !matches!(sigs.last(), Some(Sig::Code)) {
                    sigs.push(Sig::Code);
                }
                col += 1;
            } else if ch == '\'' || ch == '"' {
                let mut prefix_start = col;
                while prefix_start > 0 && rows[line][prefix_start - 1].is_ascii_alphabetic() {
                    prefix_start -= 1;
                }
                let word: String = rows[line][prefix_start..col].iter().collect();
                let Some(is_f) = string_prefix_kind(&word) else {
                    if !matches!(sigs.last(), Some(Sig::Code)) {
                        sigs.push(Sig::Code);
                    }
                    col += 1;
                    continue;
                };
                let triple = col + 2 < rows[line].len()
                    && rows[line][col + 1] == ch
                    && rows[line][col + 2] == ch;
                if triple {
                    match find_triple_end(rows, line, col + 3, ch) {
                        Some((end_line, end_col)) => {
                            let index = strings.len();
                            strings.push(StringToken {
                                start_line: line,
                                start_col: prefix_start,
                                end_line,
                                end_col,
                                fstring: is_f,
                            });
                            sigs.push(Sig::Str(index));
                            if end_line == line {
                                col = end_col;
                            } else {
                                jump = Some((end_line, end_col));
                                break;
                            }
                        }
                        None => {
                            lex_error = true;
                            line = rows.len();
                            break;
                        }
                    }
                } else {
                    let mut end = col + 1;
                    let mut closed = false;
                    while end < rows[line].len() {
                        if rows[line][end] == '\\' {
                            end += 2;
                            continue;
                        }
                        if rows[line][end] == ch {
                            closed = true;
                            break;
                        }
                        end += 1;
                    }
                    if closed {
                        let index = strings.len();
                        strings.push(StringToken {
                            start_line: line,
                            start_col: prefix_start,
                            end_line: line,
                            end_col: end + 1,
                            fstring: is_f,
                        });
                        sigs.push(Sig::Str(index));
                        col = end + 1;
                    } else {
                        lex_error = true;
                        if !matches!(sigs.last(), Some(Sig::Code)) {
                            sigs.push(Sig::Code);
                        }
                        col += 1;
                    }
                }
            } else if ch.is_whitespace() {
                col += 1;
            } else {
                if !matches!(sigs.last(), Some(Sig::Code)) {
                    sigs.push(Sig::Code);
                }
                col += 1;
            }
        }
        if let Some((jump_line, jump_col)) = jump {
            line = jump_line;
            resume_col = Some(jump_col);
            continue;
        }
        if line >= rows.len() {
            break;
        }
        let continued = rows[line]
            .iter()
            .rev()
            .find(|c| !c.is_whitespace())
            .map(|c| *c == '\\')
            .unwrap_or(false);
        if !continued && bracket_depth == 0 {
            sigs.push(Sig::Newline);
        }
        line += 1;
    }
    if bracket_depth != 0 {
        lex_error = true;
    }
    (strings, comments, sigs, lex_error)
}

fn blank_span(
    grid: &mut [Vec<char>],
    start_line: usize,
    start_col: usize,
    end_line: usize,
    end_col: usize,
) {
    for line in start_line..=end_line {
        if line >= grid.len() {
            break;
        }
        let start = if line == start_line { start_col } else { 0 };
        let end = if line == end_line { end_col.min(grid[line].len()) } else { grid[line].len() };
        for col in start..end {
            if !LINE_BREAKS.contains(&grid[line][col]) {
                grid[line][col] = ' ';
            }
        }
    }
}

/// Map 1-based line numbers to their real comment text (mirrors
/// `_python_comments`).
pub fn python_comments(text: &str) -> HashMap<usize, String> {
    let rows: Vec<Vec<char>> =
        source_lines(text).iter().map(|line| line.chars().collect()).collect();
    let (_, comments, _, _) = lex_python(&rows);
    let mut out = HashMap::new();
    for comment in comments {
        out.entry(comment.line + 1).or_insert_with(String::new).push_str(&comment.text);
    }
    out
}

/// `text.splitlines()` with comments and bare string statements blanked out
/// (mirrors `_executable_lines`). Unparseable text is returned unblanked:
/// fail closed, every line stays visible to the rules.
pub fn executable_lines(text: &str) -> Vec<String> {
    let rows = source_lines(text);
    let grid_rows: Vec<Vec<char>> = rows.iter().map(|line| line.chars().collect()).collect();
    let (strings, comments, sigs, lex_error) = lex_python(&grid_rows);
    if lex_error {
        return rows;
    }
    let mut grid = grid_rows;
    for comment in &comments {
        if comment.line < grid.len() {
            let end = grid[comment.line].len();
            blank_span(&mut grid, comment.line, comment.start_col, comment.line, end);
        }
    }
    let mut run_start: Option<usize> = None;
    let mut pos = 0;
    while pos <= sigs.len() {
        let is_str = pos < sigs.len() && matches!(sigs[pos], Sig::Str(_));
        if is_str && run_start.is_none() {
            run_start = Some(pos);
        }
        if !is_str {
            if let Some(first) = run_start.take() {
                let prev_ok = first == 0 || matches!(sigs[first - 1], Sig::Newline | Sig::Semi);
                let next_ok = pos >= sigs.len() || matches!(sigs[pos], Sig::Newline | Sig::Semi);
                if prev_ok && next_ok {
                    let mut indexes = Vec::new();
                    for run_sig in &sigs[first..pos] {
                        if let Sig::Str(index) = run_sig {
                            indexes.push(*index);
                        }
                    }
                    if !indexes.iter().any(|index| strings[*index].fstring) {
                        for index in indexes {
                            let token = &strings[index];
                            blank_span(
                                &mut grid,
                                token.start_line,
                                token.start_col,
                                token.end_line,
                                token.end_col,
                            );
                        }
                    }
                }
            }
        }
        pos += 1;
    }
    grid.into_iter().map(|row| row.into_iter().collect()).collect()
}

/// Give each function its own CC: subtract direct children's full counts
/// (mirrors `_own_complexity`).
pub fn own_complexity(fm: &mut FileMeasure, cc_by_line: &HashMap<usize, i64>) {
    let full: HashMap<&str, i64> = fm
        .units
        .iter()
        .filter_map(|(qual, unit)| cc_by_line.get(&unit.line).map(|cc| (qual.as_str(), *cc)))
        .collect();
    let mut own: HashMap<&str, i64> = full.clone();
    for (qual, unit) in fm.units.iter() {
        if let Some(parent) = unit.parent.as_deref() {
            if let (Some(slot), Some(child)) = (own.get_mut(parent), full.get(qual.as_str())) {
                *slot -= *child;
            }
        }
    }
    for (qual, value) in own {
        if let Some(unit) = fm.units.get_mut(qual) {
            unit.metrics.insert("CC".to_string(), value);
        }
    }
}

/// One compiled regex rule (mirrors one entry of `_regex_rules`).
#[derive(Debug, Clone)]
pub struct RegexRule {
    pub rule_id: String,
    pub pattern: regex::Regex,
    pub path_re: Option<regex::Regex>,
}

fn decode_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix('\u{FEFF}').unwrap_or(text.as_ref()).to_owned()
}

/// Working-tree read (mirrors the `tree is None` arm of `gitio.read_file`).
pub fn read_working_file(repo: &Path, path: &str) -> Option<String> {
    std::fs::read(repo.join(path)).ok().map(|bytes| decode_text(&bytes))
}

/// Blob read through `git show` (mirrors the pinned-tree arm of
/// `gitio.read_file`).
pub fn read_tree_file(repo: &Path, tree: &str, path: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["show", &format!("{tree}:{path}")])
        .current_dir(repo)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(decode_text(&output.stdout))
}

/// Load and compile the regex rules for `repo` (mirrors `_regex_rules`).
pub fn load_regex_rules(repo: &Path) -> Result<Vec<RegexRule>, String> {
    let bytes = std::fs::read(repo.join(PATTERNS_FILE))
        .map_err(|err| format!("cannot read {PATTERNS_FILE}: {err}"))?;
    let data: serde_json::Value = serde_json::from_str(decode_text(&bytes).as_str())
        .map_err(|err| format!("cannot parse {PATTERNS_FILE}: {err}"))?;
    let patterns = data
        .get("patterns")
        .and_then(|value| value.as_array())
        .ok_or_else(|| format!("{PATTERNS_FILE} has no patterns array"))?;
    let mut by_id: HashMap<&str, (&str, Option<&str>)> = HashMap::new();
    for entry in patterns {
        let Some(id) = entry.get("id").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(pattern) = entry.get("pattern_regex").and_then(|value| value.as_str()) else {
            continue;
        };
        by_id.insert(id, (pattern, entry.get("path_regex").and_then(|value| value.as_str())));
    }
    let mut out = Vec::new();
    for rule in RULES.iter().filter(|rule| rule.source == "regex") {
        let Some((pattern, path)) = by_id.get(rule.pattern_id) else {
            return Err(format!(
                "pattern {:?} for rule {:?} is missing from {PATTERNS_FILE}",
                rule.pattern_id, rule.id
            ));
        };
        out.push(RegexRule {
            rule_id: rule.id.to_string(),
            pattern: regex::Regex::new(pattern)
                .map_err(|err| format!("bad pattern_regex for {:?}: {err}", rule.pattern_id))?,
            path_re: path
                .map(|expr| {
                    regex::Regex::new(expr)
                        .map_err(|err| format!("bad path_regex for {:?}: {err}", rule.pattern_id))
                })
                .transpose()?,
        });
    }
    Ok(out)
}

/// File measurer (mirrors `measure.Measurer`). `known_env` and `first_party`
/// feed the `py_rules.Ctx` port through [`MeasureBackends`].
pub struct Measurer {
    pub repo: PathBuf,
    pub ruff: Vec<String>,
    pub known_env: HashSet<String>,
    pub first_party: HashSet<String>,
    pub regex_rules: Vec<RegexRule>,
}

impl Measurer {
    pub fn new(
        repo: PathBuf,
        ruff: Vec<String>,
        known_env: HashSet<String>,
        first_party: HashSet<String>,
    ) -> Result<Self, String> {
        let regex_rules = load_regex_rules(&repo)?;
        Ok(Self { repo, ruff, known_env, first_party, regex_rules })
    }

    /// Measure `paths` at `tree` (`None` = working tree).
    pub fn measure(
        &self,
        tree: Option<&str>,
        paths: &[String],
        backends: &dyn MeasureBackends,
    ) -> HashMap<String, FileMeasure> {
        self.inner(tree, paths, backends, AppliesMode::Head)
    }

    /// Measure the base side: hits count outside `include` too.
    pub fn measure_base(
        &self,
        tree: Option<&str>,
        paths: &[String],
        backends: &dyn MeasureBackends,
    ) -> HashMap<String, FileMeasure> {
        self.inner(tree, paths, backends, AppliesMode::Base)
    }

    fn collect_contents(
        &self,
        tree: Option<&str>,
        paths: &[String],
    ) -> HashMap<String, String> {
        let mut contents = HashMap::new();
        for path in paths {
            if in_scope(path).is_none() {
                continue;
            }
            let text = match tree {
                None => read_working_file(&self.repo, path),
                Some(rev) => read_tree_file(&self.repo, rev, path),
            };
            if let Some(text) = text {
                contents.insert(path.clone(), text);
            }
        }
        contents
    }

    fn inner(
        &self,
        tree: Option<&str>,
        paths: &[String],
        backends: &dyn MeasureBackends,
        mode: AppliesMode,
    ) -> HashMap<String, FileMeasure> {
        let contents = self.collect_contents(tree, paths);
        match tree {
            None => self.measure_in(&self.repo, &contents, backends, mode),
            Some(_) => match tempfile::tempdir() {
                Ok(dir) => {
                    for (path, text) in &contents {
                        let dest = dir.path().join(path);
                        if let Some(parent) = dest.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        // Best effort: a file ruff cannot see reports "no
                        // result" through the backend, never a clean pass.
                        let _ = std::fs::write(&dest, text);
                    }
                    self.measure_in(dir.path(), &contents, backends, mode)
                }
                Err(err) => contents
                    .iter()
                    .map(|(path, text)| {
                        let mut fm = FileMeasure::new(path.clone(), source_lines(text));
                        fm.error =
                            Some(format!("could not stage tree for measurement: {err}"));
                        (path.clone(), fm)
                    })
                    .collect(),
            },
        }
    }

    /// Measure already-read `contents` with `root` as the backend cwd
    /// (mirrors `_measure_in`).
    pub fn measure_in(
        &self,
        root: &Path,
        contents: &HashMap<String, String>,
        backends: &dyn MeasureBackends,
        mode: AppliesMode,
    ) -> HashMap<String, FileMeasure> {
        let mut result: HashMap<String, FileMeasure> = contents
            .iter()
            .map(|(path, text)| {
                let lines = source_lines(text);
                (path.clone(), FileMeasure::new(path.clone(), lines))
            })
            .collect();
        let mut py: Vec<String> = contents
            .keys()
            .filter(|path| in_scope(path) == Some("py"))
            .cloned()
            .collect();
        py.sort();
        let mut ts: Vec<String> = contents
            .keys()
            .filter(|path| in_scope(path) == Some("ts"))
            .cloned()
            .collect();
        ts.sort();
        let ruff_out = if py.is_empty() {
            HashMap::new()
        } else {
            backends.ruff_results(root, &py)
        };
        for path in &py {
            if let Some(fm) = result.get_mut(path) {
                if let Some(text) = contents.get(path) {
                    self.apply_python(fm, text, ruff_out.get(path), backends, mode);
                }
            }
        }
        let ts_out =
            if ts.is_empty() { HashMap::new() } else { backends.ts_results(root, &ts) };
        for path in &ts {
            if let Some(fm) = result.get_mut(path) {
                self.apply_typescript(fm, ts_out.get(path));
            }
        }
        result
    }

    /// Measure one Python file (mirrors `_python`).
    fn apply_python(
        &self,
        fm: &mut FileMeasure,
        text: &str,
        ruff_file: Option<&RuffFile>,
        backends: &dyn MeasureBackends,
        mode: AppliesMode,
    ) {
        fm.metrics.insert("FILE_LINES".to_string(), fm.lines.len() as i64);
        fm.comments = python_comments(text);
        let scopes = match backends.structure(fm, text) {
            Ok(scopes) => scopes,
            Err(err) => {
                let at = err.line.map(|line| line.to_string()).unwrap_or_else(|| "?".to_string());
                fm.error = Some(format!("does not parse: {} (line {at})", err.msg));
                return;
            }
        };
        match ruff_file {
            Some(ruff) if ruff.errors.is_empty() => {
                own_complexity(fm, &ruff.cc_by_line);
                for (code, row) in &ruff.hits {
                    if let Some(rule) = rule_by_id(code) {
                        if mode.applies(rule, &fm.path) {
                            fm.add_hit(rule.id.to_string(), scopes.scope(*row).to_string(), *row);
                        }
                    }
                }
            }
            Some(ruff) => {
                let detail = ruff.errors.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
                fm.error = Some(format!("ruff could not measure it: {detail}"));
            }
            None => {
                fm.error = Some("ruff could not measure it: no result".to_string());
            }
        }
        for (rule_id, row) in backends.python_rule_hits(text) {
            if let Some(rule) = rule_by_id(&rule_id) {
                if mode.applies(rule, &fm.path) {
                    fm.add_hit(rule.id.to_string(), scopes.scope(row).to_string(), row);
                }
            }
        }
        self.apply_regex(fm, &scopes, text, mode);
    }

    /// Match the regex rules against executable lines (mirrors `_regex`).
    fn apply_regex(
        &self,
        fm: &mut FileMeasure,
        scopes: &ScopeIndex,
        text: &str,
        mode: AppliesMode,
    ) {
        let mut code_lines: Option<Vec<String>> = None;
        for regex_rule in &self.regex_rules {
            let Some(rule) = rule_by_id(&regex_rule.rule_id) else {
                continue;
            };
            if !mode.applies(rule, &fm.path) {
                continue;
            }
            if let Some(path_re) = &regex_rule.path_re {
                if !path_re.is_match(original_path(&fm.path)) {
                    continue;
                }
            }
            if code_lines.is_none() {
                code_lines = Some(executable_lines(text));
            }
            if let Some(lines) = code_lines.as_ref() {
                for (index, line) in lines.iter().enumerate() {
                    if regex_rule.pattern.is_match(line) {
                        fm.add_hit(
                            rule.id.to_string(),
                            scopes.scope(index + 1).to_string(),
                            index + 1,
                        );
                    }
                }
            }
        }
    }

    /// Measure one TypeScript file (mirrors `_typescript`).
    fn apply_typescript(&self, fm: &mut FileMeasure, data: Option<&TsFileData>) {
        fm.metrics.insert("FILE_LINES".to_string(), fm.lines.len() as i64);
        let Some(data) = data else {
            fm.error = Some("the TypeScript measurer returned nothing for it".to_string());
            return;
        };
        if let Some(err) = data.error.as_deref() {
            fm.error = Some(err.to_string());
            return;
        }
        fm.comments = data.comments.iter().cloned().collect();
        for unit in &data.units {
            fm.units.insert(
                unit.q.clone(),
                Unit {
                    qualname: unit.q.clone(),
                    line: unit.line,
                    metrics: [
                        ("CC".to_string(), unit.cc),
                        ("FUNC_LINES".to_string(), unit.func_lines),
                        ("NESTING".to_string(), unit.nesting),
                    ]
                    .into_iter()
                    .collect(),
                    body_hash: unit.hash.clone(),
                    parent: None,
                    end_line: unit.end,
                },
            );
        }
    }
}
