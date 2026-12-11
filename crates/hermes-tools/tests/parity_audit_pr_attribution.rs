//! Parity oracles for `scripts/audit_pr_attribution.py` @ a6d60ed.
//!
//! Upstream ships no test file for this script, so every case below is
//! derived from the module itself: its docstring rule list, the two noreply
//! patterns, the `is_mapped` checks, the `gh api` response shapes consumed
//! by `resolve_login`, and the exact `main()` messages and exit codes.

use std::collections::HashMap;
use std::path::PathBuf;

use hermes_tools::audit_pr_attribution::{
    bare_login_warning, bare_noreply_login, find_unmapped, is_id_noreply, is_mapped, is_skipped,
    manual_mapping_line, manual_mapping_line_with_author, mapped_line, parse_gh_search_login,
    parse_gh_user_login, parse_new_emails, render_report, resolve_login_from_parts, unmapped_line,
    ALL_MAPPED_MESSAGE, BARE_HOW, DONE_MESSAGE, REPORT_TAIL_MESSAGE, RESOLVE_FAIL_MESSAGE,
    SEARCH_HOW,
};

// ── test helpers ────────────────────────────────────────────────────

fn pair(email: &str, author: &str) -> (String, String) {
    (email.to_string(), author.to_string())
}

fn tmp_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_audit_pr_{}_{name}",
        std::process::id()
    ))
}

fn init_root(name: &str) -> PathBuf {
    let root = tmp_root(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn write(root: &PathBuf, rel: &str, content: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, content).unwrap();
}

// ── skip substrings ──────────────────────────────────────────────

#[test]
fn skip_substrings_are_mapped_without_any_files() {
    let root = init_root("skip");
    for email in [
        "teknium_user@example.com",
        "xtekniumx@example.com",
        "ci@noreply@github.com",
        "dependabot@example.com",
        "github-actions@example.com",
        "bot@anthropic.com",
        "agent@cursor.com",
    ] {
        assert!(is_skipped(email), "{email} must be skipped");
        assert!(is_mapped(&root, email), "{email} must be mapped");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bare_noreply_is_not_skipped() {
    // "noreply.github.com" (dots) must not trip the "noreply@github.com" skip.
    assert!(!is_skipped("octocat@users.noreply.github.com"));
    let root = init_root("bare_not_skip");
    assert!(!is_mapped(&root, "octocat@users.noreply.github.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ordinary_email_is_neither_skipped_nor_mapped() {
    let root = init_root("ordinary");
    assert!(!is_skipped("dev@example.com"));
    assert!(!is_mapped(&root, "dev@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

// ── ID+login noreply ─────────────────────────────────────────────

#[test]
fn id_noreply_matches() {
    assert!(is_id_noreply("12345+octocat@users.noreply.github.com"));
    assert!(is_id_noreply("1+a@users.noreply.github.com"));
    let root = init_root("id_mapped");
    assert!(is_mapped(&root, "12345+octocat@users.noreply.github.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn id_noreply_rejects() {
    assert!(!is_id_noreply("octocat@users.noreply.github.com"));
    assert!(!is_id_noreply("dev@example.com"));
    assert!(!is_id_noreply(
        "12345+octocat@users.noreply.github.com.evil.com"
    ));
}

// ── bare noreply login ────────────────────────────────────────────

#[test]
fn bare_noreply_login_accepts() {
    assert_eq!(
        bare_noreply_login("octocat@users.noreply.github.com"),
        Some("octocat".to_string())
    );
    assert_eq!(
        bare_noreply_login("bryan@users.noreply.github.com"),
        Some("bryan".to_string())
    );
    assert_eq!(
        bare_noreply_login("a@users.noreply.github.com"),
        Some("a".to_string())
    );
    // Case is preserved; upstream matching is case-sensitive.
    assert_eq!(
        bare_noreply_login("OctoCat@users.noreply.github.com"),
        Some("OctoCat".to_string())
    );
    // Interior single hyphens are fine.
    assert_eq!(
        bare_noreply_login("a-b-c@users.noreply.github.com"),
        Some("a-b-c".to_string())
    );
    // 39 chars (1 + 38) is the GitHub login limit.
    let max = format!("{}@users.noreply.github.com", "a".repeat(39));
    assert_eq!(bare_noreply_login(&max), Some("a".repeat(39)));
}

#[test]
fn bare_noreply_login_rejects() {
    // Lookahead equivalence: trailing / doubled hyphens never match.
    assert_eq!(bare_noreply_login("a-@users.noreply.github.com"), None);
    assert_eq!(bare_noreply_login("a--b@users.noreply.github.com"), None);
    assert_eq!(bare_noreply_login("-a@users.noreply.github.com"), None);
    // 40 chars exceeds the limit.
    let over = format!("{}@users.noreply.github.com", "a".repeat(40));
    assert_eq!(bare_noreply_login(&over), None);
    assert_eq!(bare_noreply_login("a_b@users.noreply.github.com"), None);
    assert_eq!(bare_noreply_login("a+b@users.noreply.github.com"), None);
    assert_eq!(bare_noreply_login("@users.noreply.github.com"), None);
    assert_eq!(bare_noreply_login("dev@example.com"), None);
    assert_eq!(
        bare_noreply_login("octocat@users.noreply.github.com.evil.com"),
        None
    );
    // Domain match is case-sensitive, like upstream `re`.
    assert_eq!(bare_noreply_login("octocat@USERS.NOREPLY.GITHUB.COM"), None);
}

// ── new_emails parsing ────────────────────────────────────────────

#[test]
fn parse_new_emails_dedups_trims_sorts() {
    assert_eq!(
        parse_new_emails("b@x.com\n\na@x.com\nb@x.com\n   \n  c@x.com  \n"),
        vec![
            "a@x.com".to_string(),
            "b@x.com".to_string(),
            "c@x.com".to_string()
        ]
    );
    assert!(parse_new_emails("").is_empty());
    assert!(parse_new_emails("\n  \n").is_empty());
}

// ── contributors/emails + authors_legacy mapping ─────────────────

#[test]
fn emails_dir_match_is_case_insensitive() {
    let root = init_root("emails_case");
    write(&root, "contributors/emails/User@Example.COM", b"someone\n");
    assert!(is_mapped(&root, "user@example.com"));
    assert!(is_mapped(&root, "USER@EXAMPLE.COM"));
    assert!(!is_mapped(&root, "other@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn emails_dir_entry_must_be_a_file() {
    let root = init_root("emails_dir");
    std::fs::create_dir_all(root.join("contributors/emails/someone@example.com")).unwrap();
    assert!(!is_mapped(&root, "someone@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn authors_legacy_quoted_match_is_case_insensitive() {
    let root = init_root("authors_quoted");
    write(
        &root,
        "scripts/releases/authors_legacy.py",
        b"AUTHOR_MAP = {\n    \"user@example.com\": \"someone\",\n}\n",
    );
    assert!(is_mapped(&root, "USER@EXAMPLE.COM"));
    assert!(!is_mapped(&root, "other@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn authors_legacy_requires_quotes() {
    let root = init_root("authors_unquoted");
    write(
        &root,
        "scripts/releases/authors_legacy.py",
        b"# user@example.com mentioned bare\n",
    );
    assert!(!is_mapped(&root, "user@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn authors_legacy_missing_file_is_unmapped() {
    let root = init_root("authors_missing");
    assert!(!is_mapped(&root, "user@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn authors_legacy_bom_is_tolerated() {
    // Upstream reads utf-8-sig.
    let root = init_root("authors_bom");
    let mut content = vec![0xEF, 0xBB, 0xBF];
    content.extend_from_slice(b"\"user@example.com\": \"someone\",\n");
    write(&root, "scripts/releases/authors_legacy.py", &content);
    assert!(is_mapped(&root, "user@example.com"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn find_unmapped_preserves_sorted_order() {
    let root = init_root("find_order");
    write(&root, "contributors/emails/b@x.com", b"bee\n");
    let emails = vec![
        "a@x.com".to_string(),
        "b@x.com".to_string(),
        "c@x.com".to_string(),
    ];
    assert_eq!(
        find_unmapped(&root, &emails),
        vec!["a@x.com".to_string(), "c@x.com".to_string()]
    );
    let _ = std::fs::remove_dir_all(&root);
}

// ── gh response parsing ───────────────────────────────────────────

#[test]
fn parse_gh_user_login_cases() {
    assert_eq!(
        parse_gh_user_login(r#"{"login":"octocat","id":1}"#),
        Some("octocat".to_string())
    );
    assert_eq!(parse_gh_user_login(r#"{}"#), None);
    assert_eq!(parse_gh_user_login(r#"{"login":""}"#), None);
    assert_eq!(parse_gh_user_login("not json"), None);
    assert_eq!(parse_gh_user_login(""), None);
}

#[test]
fn parse_gh_search_login_cases() {
    assert_eq!(
        parse_gh_search_login(r#"{"items":[{"login":"first"},{"login":"second"}]}"#),
        Some("first".to_string())
    );
    assert_eq!(parse_gh_search_login(r#"{"items":[]}"#), None);
    assert_eq!(parse_gh_search_login(r#"{"total_count":0}"#), None);
    assert_eq!(parse_gh_search_login("not json"), None);
}

// ── resolve_login precedence ──────────────────────────────────────

fn value(json: &str) -> serde_json::Value {
    serde_json::from_str(json).unwrap()
}

#[test]
fn bare_verified_user_wins_over_search() {
    let user = value(r#"{"login":"octocat"}"#);
    let search = value(r#"{"items":[{"login":"someone-else"}]}"#);
    assert_eq!(
        resolve_login_from_parts(
            "octocat@users.noreply.github.com",
            Some(&user),
            Some(&search)
        ),
        Some(("octocat".to_string(), BARE_HOW.to_string()))
    );
}

#[test]
fn bare_falls_back_to_search_without_user() {
    let search = value(r#"{"items":[{"login":"found"}]}"#);
    assert_eq!(
        resolve_login_from_parts("octocat@users.noreply.github.com", None, Some(&search)),
        Some(("found".to_string(), SEARCH_HOW.to_string()))
    );
    assert_eq!(
        resolve_login_from_parts("octocat@users.noreply.github.com", None, None),
        None
    );
}

#[test]
fn bare_with_loginless_user_falls_back_to_search() {
    let user = value(r#"{"id":1}"#);
    let search = value(r#"{"items":[{"login":"found"}]}"#);
    assert_eq!(
        resolve_login_from_parts(
            "octocat@users.noreply.github.com",
            Some(&user),
            Some(&search)
        ),
        Some(("found".to_string(), SEARCH_HOW.to_string()))
    );
}

#[test]
fn plain_email_uses_search_only() {
    let search = value(r#"{"items":[{"login":"found"}]}"#);
    assert_eq!(
        resolve_login_from_parts("dev@example.com", None, Some(&search)),
        Some(("found".to_string(), SEARCH_HOW.to_string()))
    );
    assert_eq!(resolve_login_from_parts("dev@example.com", None, None), None);
}

// ── exact messages ────────────────────────────────────────────────

#[test]
fn messages_match_upstream_exactly() {
    assert_eq!(
        ALL_MAPPED_MESSAGE,
        "✅ All contributor emails on this branch are mapped."
    );
    assert_eq!(
        REPORT_TAIL_MESSAGE,
        "\nRun with --fix to auto-create mapping files, or manually:"
    );
    assert_eq!(RESOLVE_FAIL_MESSAGE, "\nCould not auto-resolve; map manually:");
    assert_eq!(
        DONE_MESSAGE,
        "\nDone — remember to `git add contributors && git commit`."
    );
    assert_eq!(
        unmapped_line("dev@example.com", "Dev Name"),
        "⚠️  unmapped: dev@example.com (Dev Name)"
    );
    assert_eq!(
        mapped_line("dev@example.com", "devlogin", SEARCH_HOW),
        "✔ mapped dev@example.com -> devlogin  [GitHub email search]"
    );
    assert_eq!(
        bare_login_warning("bryan", "Bryan P"),
        "  ⚠ local part is user-controlled — confirm @bryan really is the contributor (git name: 'Bryan P') before pushing."
    );
    assert_eq!(
        manual_mapping_line("dev@example.com"),
        "    python3 scripts/add_contributor.py dev@example.com <github-username>"
    );
    assert_eq!(
        manual_mapping_line_with_author("dev@example.com", "Dev Name"),
        "    python3 scripts/add_contributor.py dev@example.com <github-username>  # Dev Name"
    );
    assert_eq!(BARE_HOW, "bare-noreply local part (verified user exists)");
    assert_eq!(SEARCH_HOW, "GitHub email search");
}

// ── report control flow + exit codes ──────────────────────────────

#[test]
fn report_all_mapped() {
    let (code, lines) = render_report(&[], false, &HashMap::new());
    assert_eq!(code, 0);
    assert_eq!(lines, vec![ALL_MAPPED_MESSAGE.to_string()]);
    let (code, _) = render_report(&[], true, &HashMap::new());
    assert_eq!(code, 0);
}

#[test]
fn report_only_lists_unmapped_then_manuals() {
    let unmapped = vec![pair("b@x.com", "Bee"), pair("a@x.com", "Ay")];
    let (code, lines) = render_report(&unmapped, false, &HashMap::new());
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        vec![
            "⚠️  unmapped: b@x.com (Bee)".to_string(),
            "⚠️  unmapped: a@x.com (Ay)".to_string(),
            REPORT_TAIL_MESSAGE.to_string(),
            "    python3 scripts/add_contributor.py b@x.com <github-username>".to_string(),
            "    python3 scripts/add_contributor.py a@x.com <github-username>".to_string(),
        ]
    );
}

#[test]
fn report_fix_all_resolved_warns_only_for_bare() {
    let unmapped = vec![
        pair("bryan@users.noreply.github.com", "Bryan P"),
        pair("dev@example.com", "Dev Name"),
    ];
    let resolved = HashMap::from([
        (
            "bryan@users.noreply.github.com".to_string(),
            ("hydraxman".to_string(), BARE_HOW.to_string()),
        ),
        (
            "dev@example.com".to_string(),
            ("devlogin".to_string(), SEARCH_HOW.to_string()),
        ),
    ]);
    let (code, lines) = render_report(&unmapped, true, &resolved);
    assert_eq!(code, 0);
    assert_eq!(
        lines,
        vec![
            "✔ mapped bryan@users.noreply.github.com -> hydraxman  [bare-noreply local part (verified user exists)]".to_string(),
            "  ⚠ local part is user-controlled — confirm @hydraxman really is the contributor (git name: 'Bryan P') before pushing.".to_string(),
            "✔ mapped dev@example.com -> devlogin  [GitHub email search]".to_string(),
            DONE_MESSAGE.to_string(),
        ]
    );
}

#[test]
fn report_fix_partial_failure_lists_manuals() {
    let unmapped = vec![pair("dev@example.com", "Dev Name"), pair("x@y.zz", "X")];
    let resolved = HashMap::from([(
        "dev@example.com".to_string(),
        ("devlogin".to_string(), SEARCH_HOW.to_string()),
    )]);
    let (code, lines) = render_report(&unmapped, true, &resolved);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        vec![
            "✔ mapped dev@example.com -> devlogin  [GitHub email search]".to_string(),
            RESOLVE_FAIL_MESSAGE.to_string(),
            "    python3 scripts/add_contributor.py x@y.zz <github-username>  # X".to_string(),
        ]
    );
}

#[test]
fn report_fix_none_resolved() {
    let unmapped = vec![pair("x@y.zz", "X")];
    let (code, lines) = render_report(&unmapped, true, &HashMap::new());
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        vec![
            RESOLVE_FAIL_MESSAGE.to_string(),
            "    python3 scripts/add_contributor.py x@y.zz <github-username>  # X".to_string(),
        ]
    );
}
