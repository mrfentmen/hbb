//! Parity oracles for `scripts/code_health/measure.py` @ a6d60ed.
//!
//! The upstream `tests/scripts/test_code_health.py` exercises the measurer
//! through a real git repo with the pinned ruff and node. Agent sessions
//! never execute project tooling (RULES §0.1), so these oracles pin the same
//! observable behavior with explicit [`MeasureBackends`] fakes: scope
//! routing, comment/docstring blanking, child-adjusted CC, hit identity,
//! regex-on-executable-lines, CRLF parity and the fail-closed error paths.
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::code_health_measure::{
    AppliesMode, FileMeasure, Measurer, MeasureBackends, RuffFile, ScopeIndex, SyntaxError,
    TsFileData, TsUnitData, Unit, executable_lines, in_scope, load_regex_rules, own_complexity,
    python_comments, rule_applies, rule_applies_after_a_move, rule_by_id, source_lines, Span,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

struct StubBackends {
    ruff: HashMap<String, RuffFile>,
    ts: HashMap<String, TsFileData>,
    units: HashMap<String, Unit>,
    spans: Vec<Span>,
    py_hits: Vec<(String, usize)>,
    syntax_error: Option<SyntaxError>,
}

impl StubBackends {
    fn empty() -> Self {
        Self {
            ruff: HashMap::new(),
            ts: HashMap::new(),
            units: HashMap::new(),
            spans: Vec::new(),
            py_hits: Vec::new(),
            syntax_error: None,
        }
    }
}

impl MeasureBackends for StubBackends {
    fn ruff_results(&self, _root: &Path, py_paths: &[String]) -> HashMap<String, RuffFile> {
        py_paths
            .iter()
            .filter_map(|path| self.ruff.get(path).map(|file| (path.clone(), file.clone())))
            .collect()
    }

    fn ts_results(&self, _root: &Path, ts_paths: &[String]) -> HashMap<String, TsFileData> {
        ts_paths
            .iter()
            .filter_map(|path| self.ts.get(path).map(|data| (path.clone(), data.clone())))
            .collect()
    }

    fn structure(&self, fm: &mut FileMeasure, _text: &str) -> Result<ScopeIndex, SyntaxError> {
        if let Some(err) = &self.syntax_error {
            return Err(err.clone());
        }
        fm.units = self.units.clone();
        Ok(ScopeIndex::new(self.spans.clone()))
    }

    fn python_rule_hits(&self, _text: &str) -> Vec<(String, usize)> {
        self.py_hits.clone()
    }
}

fn unit(qualname: &str, line: usize, parent: Option<&str>) -> Unit {
    Unit {
        qualname: qualname.to_string(),
        line,
        metrics: HashMap::new(),
        body_hash: "hash".to_string(),
        parent: parent.map(str::to_string),
        end_line: Some(line + 5),
    }
}

fn span(start: usize, end: usize, qualname: &str) -> Span {
    Span { start, end, qualname: qualname.to_string() }
}

const PATTERNS_JSON: &str = r#"{"patterns": [
{"id": "P05", "pattern_regex": "subprocess\\.run\\([^)]*env\\s*=\\s*os\\.environ"},
{"id": "P06", "pattern_regex": "os\\.getenv\\(\\s*[\"']DISCORD_"}
]}"#;

fn repo_with_patterns() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp repo");
    let patterns = dir.path().join("scripts/ci/profile_scope_patterns.json");
    std::fs::create_dir_all(patterns.parent().unwrap()).expect("pattern dirs");
    std::fs::write(&patterns, PATTERNS_JSON).expect("patterns file");
    dir
}

fn measurer_for(dir: &tempfile::TempDir) -> Measurer {
    Measurer::new(
        dir.path().to_path_buf(),
        vec!["ruff".to_string()],
        HashSet::new(),
        HashSet::new(),
    )
    .expect("regex rules load")
}

#[test]
fn in_scope_routes_by_extension_and_excludes() {
    assert_eq!(in_scope("pkg/a.py"), Some("py"));
    assert_eq!(in_scope("tests/a.py"), Some("py"));
    assert_eq!(in_scope("website/a.py"), None);
    assert_eq!(in_scope("x/node_modules/a.py"), None);
    assert_eq!(in_scope("src/a.ts"), Some("ts"));
    assert_eq!(in_scope("src/a.tsx"), Some("ts"));
    assert_eq!(in_scope("src/a.mts"), Some("ts"));
    assert_eq!(in_scope("src/a.cts"), Some("ts"));
    assert_eq!(in_scope("src/a.d.ts"), None);
    assert_eq!(in_scope("src/dist/a.ts"), None);
    assert_eq!(in_scope("src/a.generated.ts"), None);
    assert_eq!(in_scope("README.md"), None);
    assert_eq!(in_scope("pkg/a.pyi"), None);
}

#[test]
fn rule_lookup_covers_measure_surface() {
    for code in ["S110", "BLE001", "PLC0415", "HX006", "HX013", "PS-P05", "PS-P06"] {
        assert!(rule_by_id(code).is_some(), "rule {code} must be routed");
    }
    assert!(rule_by_id("NOPE").is_none());
}

#[test]
fn rule_applies_honors_include_and_exclude() {
    let plc = rule_by_id("PLC0415").unwrap();
    assert!(rule_applies(plc, "tools/x.py"));
    assert!(!rule_applies(plc, "agent/x.py"));
    assert!(!rule_applies(plc, "tests/tools_x.py"));

    let hx013 = rule_by_id("HX013").unwrap();
    assert!(rule_applies(hx013, "tests/a.py"));
    assert!(!rule_applies(hx013, "pkg/a.py"));

    let f821 = rule_by_id("F821").unwrap();
    assert!(!rule_applies(f821, "tui_gateway/x.py"));
    assert!(rule_applies(f821, "tools/x.py"));

    let s110 = rule_by_id("S110").unwrap();
    assert!(rule_applies(s110, "pkg/a.py"));
    assert!(!rule_applies(s110, "tests/a.py"));
}

#[test]
fn base_side_counts_outside_include_scopes() {
    let plc = rule_by_id("PLC0415").unwrap();
    assert!(!rule_applies(plc, "agent/x.py"));
    assert!(rule_applies_after_a_move(plc, "agent/x.py"));
    let s110 = rule_by_id("S110").unwrap();
    assert!(!rule_applies_after_a_move(s110, "tests/a.py"));
}

#[test]
fn comments_collected_and_hashes_in_strings_ignored() {
    let text = concat!(
        "import os  # trailing\n",
        "# full line\n",
        "x = os.getenv(\"DISCORD_TOKEN # not-a-comment\")\n",
    );
    let comments = python_comments(text);
    assert_eq!(comments.get(&1).map(String::as_str), Some("# trailing"));
    assert_eq!(comments.get(&2).map(String::as_str), Some("# full line"));
    assert_eq!(comments.len(), 2, "hash inside a string is not a comment");
}

#[test]
fn executable_lines_blank_comments_and_bare_strings() {
    let text = concat!(
        "import os\n",
        "# a comment naming env=os.environ\n",
        "\"\"\"module prose\"\"\"\n",
        "TOKEN = os.getenv(\"DISCORD_TOKEN\")\n",
    );
    let lines = executable_lines(text);
    assert_eq!(lines.len(), 4);
    assert!(lines[1].trim().is_empty(), "comment line is blanked");
    assert!(lines[2].trim().is_empty(), "bare string statement is prose");
    assert!(
        lines[3].contains("DISCORD_TOKEN"),
        "string literal arguments stay visible: {:?}",
        lines[3]
    );
}

#[test]
fn executable_lines_comment_mentioning_an_op_does_not_count() {
    let text = "import subprocess\n# subprocess.run(cmd, env=os.environ) in a comment\n";
    let lines = executable_lines(text);
    assert!(!lines[1].contains("subprocess"));
    assert!(lines[0].contains("import subprocess"));
}

#[test]
fn executable_lines_crlf_matches_lf() {
    let lf = "def f():\n    x = 1  # hello\n    return x\n";
    let crlf = lf.replace('\n', "\r\n");
    assert_eq!(executable_lines(&crlf), executable_lines(lf));
}

#[test]
fn executable_lines_unparseable_stays_visible() {
    let text = "def f(:\n    x = \"unterminated\n";
    assert_eq!(executable_lines(text), source_lines(text));
}

#[test]
fn own_complexity_subtracts_direct_children_only() {
    let mut fm = FileMeasure::new("pkg/a.py".to_string(), vec!["x".to_string(); 12]);
    fm.units.insert("outer".to_string(), unit("outer", 1, None));
    fm.units.insert("outer.inner".to_string(), unit("outer.inner", 3, Some("outer")));
    fm.units.insert("plain".to_string(), unit("plain", 8, None));
    let cc: HashMap<usize, i64> = [(1, 5), (3, 2)].into_iter().collect();
    own_complexity(&mut fm, &cc);
    assert_eq!(fm.units["outer"].metrics.get("CC"), Some(&3));
    assert_eq!(fm.units["outer.inner"].metrics.get("CC"), Some(&2));
    assert!(!fm.units["plain"].metrics.contains_key("CC"));
}

#[test]
fn code_line_strips_comment_and_normalizes() {
    let mut fm = FileMeasure::new(
        "pkg/a.py".to_string(),
        vec!["x   =  1  # hello world".to_string()],
    );
    fm.comments.insert(1, "# hello world".to_string());
    assert_eq!(fm.code_line(1), "x = 1");
    assert_eq!(fm.code_line(99), "");
}

#[test]
fn add_hit_counts_identical_lines_once_per_occurrence() {
    let mut fm = FileMeasure::new(
        "pkg/a.py".to_string(),
        vec![
            "try:".to_string(),
            "    pass".to_string(),
            "except Exception:".to_string(),
            "    pass".to_string(),
            "try:".to_string(),
            "    pass".to_string(),
            "except Exception:".to_string(),
            "    pass".to_string(),
        ],
    );
    fm.add_hit("S110".to_string(), "<module>".to_string(), 4);
    fm.add_hit("S110".to_string(), "<module>".to_string(), 8);
    assert_eq!(fm.hits.len(), 1);
    let (hit, count) = fm.hits.iter().next().unwrap();
    assert_eq!(*count, 2);
    assert_eq!(hit.text, "pass");
    assert_eq!(fm.hit_lines[hit], vec![4, 8]);
}

#[test]
fn scope_index_picks_innermost_span() {
    let index = ScopeIndex::new(vec![
        span(1, 100, "<module>"),
        span(10, 50, "outer"),
        span(20, 30, "outer.inner"),
    ]);
    assert_eq!(index.scope(25), "outer.inner");
    assert_eq!(index.scope(40), "outer");
    assert_eq!(index.scope(5), "<module>");
    assert_eq!(index.scope(101), "<module>");
}

#[test]
fn regex_rules_load_and_match() {
    let dir = repo_with_patterns();
    let rules = load_regex_rules(dir.path()).expect("load");
    assert_eq!(rules.len(), 2);
    let ids: Vec<&str> = rules.iter().map(|rule| rule.rule_id.as_str()).collect();
    assert!(ids.contains(&"PS-P05"));
    assert!(ids.contains(&"PS-P06"));
    let p05 = rules.iter().find(|rule| rule.rule_id == "PS-P05").unwrap();
    assert!(p05.path_re.is_none());
    assert!(p05.pattern.is_match("subprocess.run(cmd, env=os.environ)"));
    assert!(!p05.pattern.is_match("subprocess.run(cmd, timeout=1)"));
}

#[test]
fn measurer_applies_ruff_ast_and_regex_hits() {
    let dir = repo_with_patterns();
    std::fs::create_dir_all(dir.path().join("pkg")).expect("pkg dir");
    let text = concat!(
        "import subprocess\n",
        "import os\n",
        "\n",
        "\n",
        "def other():\n",
        "    subprocess.run(cmd, env=os.environ)\n",
        "    try:\n",
        "        pass\n",
        "    except Exception:\n",
        "        pass\n",
    );
    std::fs::write(dir.path().join("pkg/a.py"), text).expect("write file");
    std::fs::write(dir.path().join("notes.txt"), "x").expect("write notes");

    let mut ruff_cc = HashMap::new();
    ruff_cc.insert(5, 4i64);
    let mut ruff = HashMap::new();
    ruff.insert(
        "pkg/a.py".to_string(),
        RuffFile {
            cc_by_line: ruff_cc,
            hits: vec![("S110".to_string(), 10)],
            errors: Vec::new(),
        },
    );
    let mut units = HashMap::new();
    units.insert("other".to_string(), unit("other", 5, None));
    let stub = StubBackends {
        ruff,
        ts: HashMap::new(),
        units,
        spans: vec![span(5, 10, "other")],
        py_hits: vec![("HX006".to_string(), 6)],
        syntax_error: None,
    };
    let measurer = measurer_for(&dir);
    let paths = vec!["pkg/a.py".to_string(), "notes.txt".to_string()];
    let result = measurer.measure(None, &paths, &stub);

    assert!(!result.contains_key("notes.txt"), "out-of-scope files are not measured");
    let fm = result.get("pkg/a.py").expect("measured");
    assert!(fm.error.is_none(), "unexpected error: {:?}", fm.error);
    assert_eq!(fm.metrics.get("FILE_LINES"), Some(&10));
    assert_eq!(fm.units["other"].metrics.get("CC"), Some(&4));

    let scopes: HashMap<&str, Vec<usize>> = fm
        .hit_lines
        .iter()
        .map(|(hit, lines)| (hit.rule.as_str(), lines.clone()))
        .collect();
    assert_eq!(scopes.get("S110"), Some(&vec![10]));
    assert_eq!(scopes.get("HX006"), Some(&vec![6]));
    assert_eq!(scopes.get("PS-P05"), Some(&vec![6]));
    for (hit, _) in fm.hit_lines.iter() {
        assert_eq!(hit.scope, "other");
    }
}

#[test]
fn measurer_regex_ignores_comments_and_bare_strings() {
    let dir = repo_with_patterns();
    let text = concat!(
        "# subprocess.run(cmd, env=os.environ)\n",
        "\"\"\"subprocess.run(cmd, env=os.environ)\"\"\"\n",
    );
    let mut ruff = HashMap::new();
    ruff.insert(
        "pkg/p.py".to_string(),
        RuffFile { cc_by_line: HashMap::new(), hits: Vec::new(), errors: Vec::new() },
    );
    let stub = StubBackends { ruff, ..StubBackends::empty() };
    let measurer = measurer_for(&dir);
    let mut contents = HashMap::new();
    contents.insert("pkg/p.py".to_string(), text.to_string());
    let result = measurer.measure_in(dir.path(), &contents, &stub, AppliesMode::Head);
    let fm = result.get("pkg/p.py").expect("measured");
    assert!(fm.error.is_none(), "unexpected error: {:?}", fm.error);
    assert!(
        !fm.hits.keys().any(|hit| hit.rule == "PS-P05"),
        "comment and prose mentions are not operations: {:?}",
        fm.hits.keys().collect::<Vec<_>>()
    );
}

#[test]
fn measurer_ruff_failure_is_a_gap_not_a_pass() {
    let dir = repo_with_patterns();
    let text = "def f(:\n    pass\n";
    let mut ruff = HashMap::new();
    ruff.insert(
        "pkg/c.py".to_string(),
        RuffFile {
            cc_by_line: HashMap::new(),
            hits: Vec::new(),
            errors: vec!["line 1: unexpected token".to_string(), "extra".to_string()],
        },
    );
    let stub = StubBackends { ruff, ..StubBackends::empty() };
    let measurer = measurer_for(&dir);
    let mut contents = HashMap::new();
    contents.insert("pkg/c.py".to_string(), text.to_string());
    let result = measurer.measure_in(dir.path(), &contents, &stub, AppliesMode::Head);
    let fm = result.get("pkg/c.py").expect("measured");
    let err = fm.error.clone().expect("ruff failure must error");
    assert!(err.contains("ruff could not measure it: line 1"), "got: {err}");
    assert!(!fm.units.values().any(|unit| unit.metrics.contains_key("CC")));
}

#[test]
fn measurer_missing_ruff_result_is_a_gap() {
    let dir = repo_with_patterns();
    let stub = StubBackends::empty();
    let measurer = measurer_for(&dir);
    let mut contents = HashMap::new();
    contents.insert("pkg/c.py".to_string(), "x = 1\n".to_string());
    let result = measurer.measure_in(dir.path(), &contents, &stub, AppliesMode::Head);
    let fm = result.get("pkg/c.py").expect("measured");
    assert_eq!(fm.error.as_deref(), Some("ruff could not measure it: no result"));
}

#[test]
fn measurer_syntax_error_stops_before_backends() {
    let dir = repo_with_patterns();
    let stub = StubBackends {
        syntax_error: Some(SyntaxError::new("bad syntax", Some(2))),
        ..StubBackends::empty()
    };
    let measurer = measurer_for(&dir);
    let mut contents = HashMap::new();
    contents.insert("pkg/c.py".to_string(), "def f(:\n    pass\n".to_string());
    let result = measurer.measure_in(dir.path(), &contents, &stub, AppliesMode::Head);
    let fm = result.get("pkg/c.py").expect("measured");
    assert_eq!(fm.error.as_deref(), Some("does not parse: bad syntax (line 2)"));
    assert!(fm.hits.is_empty());
}

#[test]
fn measurer_base_side_keeps_include_violations() {
    let dir = repo_with_patterns();
    let text = concat!(
        "from subprocess import run as execute\n",
        "\n",
        "\n",
        "def f(c):\n",
        "    return execute(c)\n",
    );
    std::fs::create_dir_all(dir.path().join("pkg")).expect("pkg dir");
    std::fs::write(dir.path().join("pkg/c.py"), text).expect("write file");
    let mut ruff = HashMap::new();
    ruff.insert(
        "pkg/c.py".to_string(),
        RuffFile {
            cc_by_line: HashMap::new(),
            hits: vec![("PLC0415".to_string(), 1)],
            errors: Vec::new(),
        },
    );
    let stub = StubBackends { ruff, ..StubBackends::empty() };
    let measurer = measurer_for(&dir);
    let paths = vec!["pkg/c.py".to_string()];

    let head = measurer.measure(None, &paths, &stub);
    assert!(
        !head["pkg/c.py"].hits.keys().any(|hit| hit.rule == "PLC0415"),
        "tools-only rule stays silent outside tools/"
    );
    let base = measurer.measure_base(None, &paths, &stub);
    assert_eq!(base["pkg/c.py"].hits.len(), 1);
    assert!(base["pkg/c.py"].hits.keys().all(|hit| hit.rule == "PLC0415"));
}

#[test]
fn typescript_units_comments_and_errors() {
    let dir = repo_with_patterns();
    let measurer = measurer_for(&dir);
    let stub = StubBackends {
        ts: [(
            "src/a.ts".to_string(),
            TsFileData {
                units: vec![TsUnitData {
                    q: "f".to_string(),
                    line: 2,
                    cc: 3,
                    func_lines: 10,
                    nesting: 1,
                    hash: "h".to_string(),
                    end: Some(11),
                }],
                comments: vec![(1, "// hello".to_string())],
                error: None,
            },
        )]
        .into_iter()
        .collect(),
        ..StubBackends::empty()
    };
    let mut contents = HashMap::new();
    contents.insert("src/a.ts".to_string(), "// hello\nfunction f() {}\n".to_string());
    contents.insert("src/missing.ts".to_string(), "export {};\n".to_string());
    let result = measurer.measure_in(dir.path(), &contents, &stub, AppliesMode::Head);

    let fm = result.get("src/a.ts").expect("measured");
    assert!(fm.error.is_none());
    assert_eq!(fm.comments.get(&1).map(String::as_str), Some("// hello"));
    let metrics = &fm.units["f"].metrics;
    assert_eq!(metrics.get("CC"), Some(&3));
    assert_eq!(metrics.get("FUNC_LINES"), Some(&10));
    assert_eq!(metrics.get("NESTING"), Some(&1));

    let missing = result.get("src/missing.ts").expect("measured");
    assert_eq!(
        missing.error.as_deref(),
        Some("the TypeScript measurer returned nothing for it")
    );

    let stub_err = StubBackends {
        ts: [(
            "src/a.ts".to_string(),
            TsFileData { units: Vec::new(), comments: Vec::new(), error: Some("boom".to_string()) },
        )]
        .into_iter()
        .collect(),
        ..StubBackends::empty()
    };
    let result = measurer.measure_in(dir.path(), &contents, &stub_err, AppliesMode::Head);
    assert_eq!(result["src/a.ts"].error.as_deref(), Some("boom"));
}

#[test]
fn measurer_loads_two_regex_rules() {
    let dir = repo_with_patterns();
    let measurer = measurer_for(&dir);
    let ids: Vec<&str> =
        measurer.regex_rules.iter().map(|rule| rule.rule_id.as_str()).collect();
    assert_eq!(ids, vec!["PS-P05", "PS-P06"]);
}
