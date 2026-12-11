//! Parity oracles for `scripts/check_profile_create_entry.py` @ a6d60ed.
//!
//! Upstream oracle: the script's own docstring plus its `scan_file`/`main`
//! branches (no dedicated `tests/scripts/test_check_profile_create_entry.py`
//! exists; `tests/scripts/test_code_health_cli.py` only lists the file).
//! These tests pin the fast path, every reference shape the docstring names
//! (call, import, alias, attribute, string constant), the definition
//! exemption for `hermes_cli/profiles.py`, per-line suppression, comment
//! silence, word boundaries, the allowlist, and the walk gates.

use hermes_tools::check_profile_create_entry::{
    check_many, finding, is_allowed_file, is_candidate_file, ok_summary, scan_text,
    should_skip_dir, ENTRY_HINT, NAME, SUPPRESS,
};

// ── Fast path: files without the name are clean ──────────────────────

#[test]
fn fast_path_without_name_is_clean() {
    assert!(scan_text("tools/x.py", "def provision():\n    return 1\n").is_empty());
    // A bare mention of a longer identifier never enters the scan hits.
    assert!(scan_text("tools/x.py", "my_create_profile = 1\n").is_empty());
}

// ── Reference shapes: call, import, alias, attribute, constant ───────

#[test]
fn direct_call_and_attribute_are_flagged() {
    assert_eq!(
        scan_text("hermes_cli/other.py", "profiles.create_profile(\"demo\")\n"),
        vec![finding("hermes_cli/other.py", 1)]
    );
    assert_eq!(
        scan_text("hermes_cli/other.py", "x = create_profile(name)\n"),
        vec![finding("hermes_cli/other.py", 1)]
    );
}

#[test]
fn imports_and_aliases_are_flagged() {
    assert_eq!(
        scan_text(
            "hermes_cli/other.py",
            "from hermes_cli.profiles import create_profile\n"
        ),
        vec![finding("hermes_cli/other.py", 1)]
    );
    assert_eq!(
        scan_text(
            "hermes_cli/other.py",
            "from hermes_cli.profiles import create_profile as cp\n"
        ),
        vec![finding("hermes_cli/other.py", 1)]
    );
    assert_eq!(
        scan_text("hermes_cli/other.py", "import create_profile\n"),
        vec![finding("hermes_cli/other.py", 1)]
    );
}

#[test]
fn exact_string_constant_is_flagged() {
    assert_eq!(
        scan_text("hermes_cli/other.py", "x = \"create_profile\"\n"),
        vec![finding("hermes_cli/other.py", 1)]
    );
    assert_eq!(
        scan_text("hermes_cli/other.py", "x = 'create_profile'\n"),
        vec![finding("hermes_cli/other.py", 1)]
    );
    // A longer string value is not the constant upstream flags.
    assert!(scan_text("hermes_cli/other.py", "x = \"use create_profile now\"\n").is_empty());
}

// ── Definition exemption: profiles.py may only define it ────────────

#[test]
fn definition_lines_are_exempt() {
    assert!(scan_text("hermes_cli/profiles.py", "def create_profile(\n").is_empty());
    assert!(scan_text(
        "hermes_cli/profiles.py",
        "def create_profile(name: str, clone_from=None):\n"
    )
    .is_empty());
    // A use on any other line still flags, even in the defining file.
    assert_eq!(
        scan_text(
            "hermes_cli/profiles.py",
            "def create_profile(name):\n    return create_profile(name)\n"
        ),
        vec![finding("hermes_cli/profiles.py", 2)]
    );
}

// ── Suppression, comments, docstrings, boundaries ────────────────────

#[test]
fn suppression_marker_silences_the_line() {
    assert!(scan_text(
        "hermes_cli/other.py",
        "x = create_profile(name)  # profile-create: ok -- delegated entry\n"
    )
    .is_empty());
    // Other lines still flag.
    assert_eq!(
        scan_text(
            "hermes_cli/other.py",
            "x = create_profile(a)  # profile-create: ok -- why\ny = create_profile(b)\n"
        ),
        vec![finding("hermes_cli/other.py", 2)]
    );
    assert_eq!(SUPPRESS, "# profile-create: ok");
}

#[test]
fn comments_and_prose_strings_do_not_flag() {
    assert!(scan_text("hermes_cli/other.py", "# uses create_profile directly\n").is_empty());
    assert!(scan_text(
        "hermes_cli/other.py",
        "x = 1  # create_profile\n"
    )
    .is_empty());
    // Docstring prose mentioning the name is a constant whose value is not
    // exactly the name, so it stays silent (multiline-aware).
    let doc = "\"\"\"Fail when anything uses create_profile directly.\"\"\"\nimport os\n";
    assert!(scan_text("hermes_cli/other.py", doc).is_empty());
    let multi = "\"\"\"\nUses create_profile\nacross lines.\n\"\"\"\nx = 1\n";
    assert!(scan_text("hermes_cli/other.py", multi).is_empty());
}

#[test]
fn word_boundaries_hold() {
    for src in [
        "my_create_profile(x)\n",
        "create_profile2(x)\n",
        "xcreate_profile(x)\n",
        "x = _create_profile\n",
    ] {
        assert!(scan_text("hermes_cli/other.py", src).is_empty(), "{src:?}");
    }
    // Attribute and call boundaries still flag.
    assert_eq!(
        scan_text("a.py", "self.create_profile()\n"),
        vec![finding("a.py", 1)]
    );
}

#[test]
fn findings_use_exact_format_and_line_numbers() {
    let src = "import os\nx = create_profile(a)\n# create_profile\ny = create_profile(b)\n";
    assert_eq!(
        scan_text("pkg/mod.py", src),
        vec![finding("pkg/mod.py", 2), finding("pkg/mod.py", 4)]
    );
    assert_eq!(finding("pkg/mod.py", 2), "pkg/mod.py:2: uses create_profile directly");
    assert_eq!(NAME, "create_profile");
}

// ── Allowlist, gates, summaries ──────────────────────────────────────

#[test]
fn allowlist_covers_the_entry_point_and_this_check() {
    assert!(is_allowed_file("hermes_cli/profile_provision.py"));
    assert!(is_allowed_file("repo/hermes_cli/profile_provision.py"));
    assert!(is_allowed_file("scripts/check_profile_create_entry.py"));
    assert!(is_allowed_file("/abs/repo/scripts/check_profile_create_entry.py"));
    assert!(!is_allowed_file("hermes_cli/profiles.py"));
    assert!(!is_allowed_file("hermes_cli/other.py"));
}

#[test]
fn check_many_skips_allowed_files_and_keeps_order() {
    let problems = check_many([
        ("hermes_cli/profile_provision.py", "x = create_profile(a)\n"),
        ("hermes_cli/other.py", "x = create_profile(a)\n"),
        ("scripts/check_profile_create_entry.py", "x = create_profile(a)\n"),
        ("hermes_cli/clean.py", "x = 1\n"),
    ]);
    assert_eq!(problems, vec![finding("hermes_cli/other.py", 1)]);
}

#[test]
fn walk_gates_mirror_skip_top_and_skip_any() {
    // SKIP_ANY at every level, dot dirs always.
    assert!(should_skip_dir("tests", false));
    assert!(should_skip_dir("tests", true));
    assert!(should_skip_dir("node_modules", false));
    assert!(should_skip_dir("__pycache__", true));
    assert!(should_skip_dir("venv", false));
    assert!(should_skip_dir(".git", false));
    // SKIP_TOP only as a direct child of the root.
    assert!(should_skip_dir("website", true));
    assert!(should_skip_dir("apps", true));
    assert!(should_skip_dir("native", true));
    assert!(!should_skip_dir("website", false));
    assert!(!should_skip_dir("hermes_cli", true));
    assert!(!should_skip_dir("scripts", true));
    // Only .py files are candidates.
    assert!(is_candidate_file("check_profile_create_entry.py"));
    assert!(!is_candidate_file("check_profile_create_entry.rs"));
    assert!(!is_candidate_file("notes.txt"));
}

#[test]
fn summaries_match_upstream_shapes() {
    assert_eq!(ok_summary(12), "check_profile_create_entry: OK (12 files)");
    assert_eq!(
        ENTRY_HINT,
        "Create profiles through hermes_cli.profile_provision.provision_profile:"
    );
}
