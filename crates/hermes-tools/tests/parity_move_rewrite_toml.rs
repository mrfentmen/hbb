//! Parity oracles for `scripts/move/rewrite_toml.py` @ a6d60ed.
//!
//! Upstream: whole module (198 LOC), no dedicated test file — source-as-oracle.
//! Pins entry-point rewrites, package-data keys, package-list drops, the
//! `[tool.hermes] update-startup-files` keep-both/new-only/drop-idempotent
//! rules, `STARTUP_WIDTH` wrapping, shim prefixes, and flag wording.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::move_rewrite_toml::{
    current_name, flags_for_line, parse_data_key, parse_entry_module, parse_header_table,
    parse_package_row, parse_required_names, quoted_string_inners, rewrite_line, rewrite_pyproject,
    rewrite_pyproject_lines, rewrite_startup, shimmed_packages_from_maps, startup_entries,
    startup_span, wrapped, MovedPaths, Plan,
};
use std::collections::{HashMap, HashSet};

fn renames(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn plan_basic() -> Plan {
    Plan {
        renames: renames(&[("old.mod", "new.mod"), ("old.pkg", "new.pkg")]),
        moves: HashMap::new(),
        moved: MovedPaths::default(),
        names: HashMap::from([
            ("old.mod".to_string(), set(&["run", "main"])),
            ("old.pkg".to_string(), HashSet::new()),
        ]),
        config_keys: HashSet::new(),
    }
}

// --- current_name -----------------------------------------------------------

#[test]
fn current_name_longest_prefix_wins() {
    let r = renames(&[("a", "x"), ("a.b", "y")]);
    assert_eq!(current_name("a.b.c", &r).as_deref(), Some("y.c"));
    assert_eq!(current_name("a.z", &r).as_deref(), Some("x.z"));
    assert_eq!(current_name("q", &r), None);
}

#[test]
fn current_name_exact_and_suffix() {
    let r = renames(&[("old.mod", "new.mod")]);
    assert_eq!(current_name("old.mod", &r).as_deref(), Some("new.mod"));
    assert_eq!(current_name("old.mod.attr", &r).as_deref(), Some("new.mod.attr"));
}

// --- header / entry / data-key / package-row parsers ------------------------

#[test]
fn header_table_names() {
    assert_eq!(parse_header_table("[project.scripts]\n").as_deref(), Some("project.scripts"));
    assert_eq!(parse_header_table("[[tool.x]]\n").as_deref(), Some("tool.x"));
    assert_eq!(parse_header_table("[\"tool.hermes\"] # c\n").as_deref(), Some("tool.hermes"));
    assert_eq!(parse_header_table("x = 1\n"), None);
}

#[test]
fn entry_module_positions() {
    let line = "hermes = \"old.mod:main\"\n";
    let (s, e, m) = parse_entry_module(line).expect("entry");
    assert_eq!(m, "old.mod");
    assert_eq!(&line[s..e], "old.mod");
    assert!(parse_entry_module("x = 1\n").is_none());
}

#[test]
fn data_key_parts() {
    let (indent, key, sep, end) = parse_data_key("  \"old.mod\" = [\"a\"]\n").expect("key");
    assert_eq!(indent, "  ");
    assert_eq!(key, "old.mod");
    assert_eq!(sep, " =");
    assert!(end > 0);
}

#[test]
fn package_row_pkg() {
    assert_eq!(parse_package_row("\"old.pkg\"\n").as_deref(), Some("old.pkg"));
    assert_eq!(parse_package_row("  'old.pkg.*' ,  # keep\n").as_deref(), Some("old.pkg"));
    assert_eq!(parse_package_row("x = 1\n"), None);
}

// --- rewrite_line ------------------------------------------------------------

#[test]
fn entry_value_follows_module_keeping_attr() {
    let plan = plan_basic();
    let (new, changed) = rewrite_line("hermes = \"old.mod:main\"\n", "project.scripts", &plan, &HashSet::new());
    assert!(changed);
    assert_eq!(new.as_deref(), Some("hermes = \"new.mod:main\"\n"));
}

#[test]
fn entry_points_prefix_table_rewrites() {
    let plan = plan_basic();
    let (new, changed) = rewrite_line(
        "h = 'old.mod:run'\n",
        "project.entry-points.console",
        &plan,
        &HashSet::new(),
    );
    assert!(changed);
    assert_eq!(new.as_deref(), Some("h = 'new.mod:run'\n"));
}

#[test]
fn package_data_key_rewrites() {
    let plan = plan_basic();
    let (new, changed) = rewrite_line(
        "  \"old.mod\" = [\"a\"]\n",
        "tool.setuptools.package-data",
        &plan,
        &HashSet::new(),
    );
    assert!(changed);
    assert_eq!(new.as_deref(), Some("  \"new.mod\" = [\"a\"]\n"));
}

#[test]
fn package_row_drops_when_not_shimmed() {
    let plan = plan_basic();
    let (new, changed) = rewrite_line("\"old.pkg\"\n", "tool.setuptools.packages.find", &plan, &HashSet::new());
    assert!(changed);
    assert_eq!(new, None);
}

#[test]
fn package_row_stays_when_shimmed() {
    let plan = plan_basic();
    let shimmed = set(&["old.pkg"]);
    let (new, changed) = rewrite_line("\"old.pkg\"\n", "tool.setuptools.packages.find", &plan, &shimmed);
    assert!(!changed);
    assert_eq!(new.as_deref(), Some("\"old.pkg\"\n"));
}

// --- startup_span ------------------------------------------------------------

#[test]
fn startup_span_single_and_multi() {
    let single = vec![
        "[tool.hermes]\n".to_string(),
        "update-startup-files = [\"a/b.py\"]\n".to_string(),
    ];
    assert_eq!(startup_span(&single), Some((1, 1)));
    let multi = vec![
        "[tool.hermes]\n".to_string(),
        "update-startup-files = [\n".to_string(),
        "  \"a/b.py\",\n".to_string(),
        "]\n".to_string(),
    ];
    assert_eq!(startup_span(&multi), Some((1, 3)));
    let none = vec!["[project]\n".to_string(), "name = \"x\"\n".to_string()];
    assert_eq!(startup_span(&none), None);
}

// --- rewrite_startup ----------------------------------------------------------

#[test]
fn startup_replaces_old_with_new_when_no_file_stays() {
    let block = vec![
        "update-startup-files = [\n".to_string(),
        "  \"a/b.py\",\n".to_string(),
        "]\n".to_string(),
    ];
    let moved = HashMap::from([("a/b.py".to_string(), "c/b.py".to_string())]);
    let (lines, count) = rewrite_startup(&block, &moved, &HashSet::new());
    assert_eq!(count, 1);
    assert!(lines.join("").contains("\"c/b.py\""));
    assert!(!lines.join("").contains("\"a/b.py\""));
}

#[test]
fn startup_keeps_both_while_file_stays() {
    let block = vec!["  \"a/b.py\",\n".to_string()];
    let moved = HashMap::from([("a/b.py".to_string(), "c/b.py".to_string())]);
    let generated = set(&["a/b.py"]);
    let (lines, count) = rewrite_startup(&block, &moved, &generated);
    assert_eq!(count, 1);
    let joined = lines.join("");
    assert!(joined.contains("\"a/b.py\""));
    assert!(joined.contains("\"c/b.py\""));
}

#[test]
fn startup_drops_old_when_new_already_present() {
    let block = vec!["  \"a/b.py\", \"c/b.py\",\n".to_string()];
    let moved = HashMap::from([("a/b.py".to_string(), "c/b.py".to_string())]);
    let (lines, count) = rewrite_startup(&block, &moved, &HashSet::new());
    assert_eq!(count, 1);
    let joined = lines.join("");
    assert!(!joined.contains("\"a/b.py\""));
    assert!(joined.contains("\"c/b.py\""));
}

#[test]
fn startup_second_run_is_idempotent() {
    let block = vec!["  \"a/b.py\", \"c/b.py\",\n".to_string()];
    let moved = HashMap::from([("a/b.py".to_string(), "c/b.py".to_string())]);
    let generated = set(&["a/b.py"]);
    let (lines, count) = rewrite_startup(&block, &moved, &generated);
    assert_eq!(count, 0);
    assert_eq!(lines, block);
}

// --- wrapped ------------------------------------------------------------------

#[test]
fn wrapped_keeps_short_lines() {
    let line = "  \"a.py\",\n".to_string();
    assert_eq!(wrapped(&line), vec![line]);
}

#[test]
fn wrapped_splits_long_plain_rows() {
    let mut body = String::from("  ");
    for i in 0..30 {
        body.push_str(&format!("\"file{i:02}.py\", "));
    }
    body.push('\n');
    assert!(body.len() > 120);
    let rows = wrapped(&body);
    assert!(rows.len() > 1);
    for r in &rows {
        let (b, _) = (r.trim_end_matches(|c| c == '\n' || c == '\r'), "");
        assert!(b.len() <= 120 + 8, "row too long: {b:?}");
    }
    let joined = rows.join("");
    for i in 0..30 {
        assert!(joined.contains(&format!("file{i:02}.py")));
    }
}

#[test]
fn wrapped_leaves_non_rows_alone() {
    let line = "  \"a.py\",  # comment\n".to_string();
    assert_eq!(wrapped(&line), vec![line]);
}

// --- shimmed / required_names --------------------------------------------------

#[test]
fn shimmed_covers_prefixes() {
    let required = HashMap::from([
        ("old.pkg".to_string(), "package".to_string()),
        ("other".to_string(), "module".to_string()),
    ]);
    let combined = renames(&[("old.pkg", "new.pkg")]);
    let out = shimmed_packages_from_maps(&required, &combined);
    assert!(out.contains("old"));
    assert!(out.contains("old.pkg"));
    assert!(!out.contains("other"));
}

#[test]
fn required_names_filters_kinds() {
    let text = "REQUIRED_NAMES = {\n    \"a\": \"package\",\n    \"b\": \"weird\",\n}\n";
    let got = parse_required_names(text);
    assert_eq!(got.get("a").map(String::as_str), Some("package"));
    assert!(!got.contains_key("b"));
}

// --- flags ---------------------------------------------------------------------

#[test]
fn flags_module_value() {
    let plan = plan_basic();
    let flags = flags_for_line("x = \"old.mod\"\n", 7, "", &plan);
    assert_eq!(flags.len(), 1);
    assert_eq!(
        flags[0],
        "pyproject.toml:7  toml  old.mod  TOML value names a moved module; fix by hand"
    );
}

#[test]
fn flags_config_key_suppressed() {
    let mut plan = plan_basic();
    plan.names.insert("agent".to_string(), set(&["max_turns"]));
    plan.config_keys.insert("agent.max_turns".to_string());
    let flags = flags_for_line("x = \"agent.max_turns\"\n", 1, "", &plan);
    assert!(flags.is_empty());
}

#[test]
fn flags_moved_path() {
    let mut plan = plan_basic();
    plan.moved = MovedPaths {
        paths: vec![("tools/foo.py".to_string(), "agent/foo.py".to_string())],
        emptied: HashSet::new(),
    };
    let flags = flags_for_line("x = \"tools/foo.py\"\n", 3, "", &plan);
    assert_eq!(flags.len(), 1);
    assert!(flags[0].contains("tools/foo.py"));
    assert!(flags[0].contains("agent/foo.py"));
}

// --- find_path ------------------------------------------------------------------

#[test]
fn find_path_file_and_folder() {
    let moved = MovedPaths {
        paths: vec![
            ("tools/foo.py".to_string(), "agent/foo.py".to_string()),
            ("tools/sub/a.py".to_string(), "agent/sub/a.py".to_string()),
        ],
        emptied: HashSet::from(["tools/sub".to_string()]),
    };
    assert_eq!(
        moved.find_path("tools/foo.py"),
        Some(("tools/foo.py".to_string(), "agent/foo.py".to_string()))
    );
    assert_eq!(
        moved.find_path("tools/sub/"),
        Some(("tools/sub/".to_string(), "agent/sub/".to_string()))
    );
    assert_eq!(moved.find_path("other/x.py"), None);
}

// --- rewrite_pyproject_lines -----------------------------------------------------

#[test]
fn lines_rewrite_entry_and_drop_package() {
    let plan = plan_basic();
    let lines = vec![
        "[project.scripts]\n".to_string(),
        "h = \"old.mod:run\"\n".to_string(),
        "[tool.setuptools.packages.find]\n".to_string(),
        "\"old.pkg\"\n".to_string(),
    ];
    let (out, count, flags) = rewrite_pyproject_lines(lines, &plan, &HashSet::new(), &HashSet::new());
    assert_eq!(count, 2);
    assert!(flags.is_empty());
    let joined = out.join("");
    assert!(joined.contains("\"new.mod:run\""));
    assert!(!joined.contains("\"old.pkg\""));
}

#[test]
fn quoted_and_startup_entry_helpers() {
    assert_eq!(quoted_string_inners("x = \"a\" y = 'b'\n"), vec!["a".to_string(), "b".to_string()]);
    assert_eq!(startup_entries("[\"a/b.py\", \"c\"]"), vec!["a/b.py".to_string(), "c".to_string()]);
}

// --- filesystem -------------------------------------------------------------------

#[test]
fn rewrite_pyproject_missing_file_is_empty() {
    let dir = std::env::temp_dir().join(format!("hermes_toml_missing_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let plan = plan_basic();
    let (count, flags) = rewrite_pyproject(&dir, &plan, false).expect("ok");
    assert_eq!(count, 0);
    assert!(flags.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rewrite_pyproject_filesystem_rewrites_entry() {
    let dir = std::env::temp_dir().join(format!("hermes_toml_fs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("pyproject.toml"), "[project.scripts]\nh = \"old.mod:run\"\n").expect("write");
    let plan = plan_basic();
    let (count, flags) = rewrite_pyproject(&dir, &plan, false).expect("dry");
    assert_eq!(count, 1);
    assert!(flags.is_empty());
    // File untouched on dry run.
    let before = std::fs::read_to_string(dir.join("pyproject.toml")).expect("read");
    assert!(before.contains("old.mod"));
    let (count2, _) = rewrite_pyproject(&dir, &plan, true).expect("write");
    assert_eq!(count2, 1);
    let after = std::fs::read_to_string(dir.join("pyproject.toml")).expect("read");
    assert!(after.contains("new.mod"));
    let _ = std::fs::remove_dir_all(&dir);
}
