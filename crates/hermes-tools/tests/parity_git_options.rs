//! Parity oracles for `approval/detection/git_options.py` @ a6d60ed.
//!
//! Upstream behavior contracts come from
//! `tests/approval/test_approval_git_global_options.py`: escaped spaces and
//! quotes stay inside their word, command substitutions are one word, and the
//! global-option run exposes the subcommand. Full flag/not-flag verdicts live
//! in `approval/detection/patterns.py` (not this module); these tests pin
//! what `git_options` owns: the grammar fragments and `join_escaped_word_chars`.

use fancy_regex::Regex;
use hermes_tools::git_options::{
    git, git_parens, git_push, git_push_args, git_word, join_escaped_word_chars, GIT_NO_VALUE,
    GIT_SUBST_DEPTH,
};

// ── Constants ─────────────────────────────────────────────────────────────

#[test]
fn subst_depth_is_four() {
    assert_eq!(GIT_SUBST_DEPTH, 4);
}

#[test]
fn no_value_options_match_upstream() {
    assert_eq!(
        GIT_NO_VALUE,
        r#"(?:--no-pager|--paginate|--bare|--no-replace-objects|--no-lazy-fetch|--no-optional-locks|--no-advice|--(?:literal|glob|noglob|icase)-pathspecs|--(?:html|man|info)-path|--version|--help|-[pPvh])"#
    );
}

// ── Grammar composition ───────────────────────────────────────────────────

#[test]
fn parens_nest_to_depth() {
    let parens = git_parens();
    assert!(parens.starts_with(r"\((?>[^()\n]|"), parens);
    assert!(parens.ends_with(r")*+\)"), parens);
    assert_eq!(parens.matches("(?>").count(), GIT_SUBST_DEPTH - 1);
}

#[test]
fn word_rejects_trailing_git() {
    let word = git_word();
    assert!(word.ends_with(r"(?<!\bgit)"), word);
    assert!(word.contains(&git_parens()), "word embeds the subst group");
    assert!(word.contains(r"`[^`\n]*`"), word);
}

#[test]
fn git_prefix_lists_value_options() {
    let git = git();
    assert!(git.starts_with(r"\bgit(?>\s+"), git);
    for opt in [
        "--git-dir",
        "--work-tree",
        "--namespace",
        "--exec-path",
        "--super-prefix",
        "--config-env",
        "--attr-source",
    ] {
        assert!(git.contains(opt), "missing {opt}");
    }
    assert!(git.contains(GIT_NO_VALUE), "embeds the no-value list");
    assert!(git.contains(&git_word()), "embeds the word grammar");
}

#[test]
fn push_appends_subcommand() {
    assert_eq!(git_push(), format!(r"{}push\b", git()));
}

#[test]
fn push_args_embeds_push_guard() {
    let args = git_push_args();
    assert!(args.starts_with("(?:(?>"), args);
    assert!(args.ends_with(")*"), args);
    assert!(
        args.contains(&format!("(?!{})", git_push())),
        "nested push restarts its own search"
    );
}

// ── join_escaped_word_chars ───────────────────────────────────────────────

#[test]
fn join_escaped_space_stays_in_word() {
    // Upstream: `git -C my\ repo push --force` is flagged (tab-completion word).
    assert_eq!(
        join_escaped_word_chars(r"git -C my\ repo push --force"),
        r"git -C my_repo push --force"
    );
}

#[test]
fn join_escaped_separators_stay_literal() {
    assert_eq!(join_escaped_word_chars(r"a\;b\&c\|d"), "a_b_c_d");
}

#[test]
fn join_escaped_tab_quote_backtick() {
    assert_eq!(join_escaped_word_chars("a\\\tb"), "a_b");
    assert_eq!(join_escaped_word_chars("a\\\"b"), "a_b");
    assert_eq!(join_escaped_word_chars("a\\'b"), "a_b");
    assert_eq!(join_escaped_word_chars("a\\`b"), "a_b");
}

#[test]
fn join_single_quotes_keep_backslash() {
    // Inside single quotes a backslash is literal: only separators join there.
    assert_eq!(join_escaped_word_chars(r"'a\'"), r"'a\'");
    assert_eq!(join_escaped_word_chars(r"'a\;b'"), r"'a_b'");
    assert_eq!(join_escaped_word_chars(r"'a\ b'"), r"'a\ b'");
}

#[test]
fn join_double_quotes_fold_escaped_quote() {
    // Upstream: `-c user.name="John \"Big John\" Doe"` keeps one word.
    assert_eq!(join_escaped_word_chars("\"a\\\"b\""), "\"a_b\"");
}

#[test]
fn join_backslash_newline_kept() {
    // Inner `\\(.)` has no dot-all: `\<newline>` is never joined.
    assert_eq!(join_escaped_word_chars("a\\\nb"), "a\\\nb");
}

#[test]
fn join_unclosed_quote_left_alone() {
    assert_eq!(join_escaped_word_chars("'abc"), "'abc");
    assert_eq!(join_escaped_word_chars("\"abc"), "\"abc");
}

#[test]
fn join_backslash_pair_kept() {
    assert_eq!(join_escaped_word_chars("a\\\\b"), "a\\\\b");
}

#[test]
fn join_substitution_untouched() {
    assert_eq!(
        join_escaped_word_chars("git -C $(git rev-parse --show-toplevel) push"),
        "git -C $(git rev-parse --show-toplevel) push"
    );
}

// ── Grammar behavior through fancy-regex ───────────────────────────────────

fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("git grammar compiles")
}

#[test]
fn git_prefix_matches_global_options() {
    let re = compiled(&git());
    for (cmd, verb) in [
        ("git -C /tmp/x reset", "reset"),
        ("git -c core.pager=cat reset", "reset"),
        ("git --work-tree /tmp/x reset", "reset"),
        ("git --no-pager -C /tmp/x reset", "reset"),
        ("git -C \"/tmp/g space\" reset", "reset"),
        ("git -C $(git rev-parse --show-toplevel) reset", "reset"),
        ("git -C `git rev-parse --show-toplevel` reset", "reset"),
        ("git status", "status"),
    ] {
        let m = re.find(cmd).expect("search runs").expect("prefix matches");
        assert_eq!(m.start(), 0, "{cmd}");
        assert!(cmd[m.end()..].starts_with(verb), "{cmd}");
    }
}

#[test]
fn push_args_span_one_segment() {
    let args = compiled(&format!("^(?:{0})", git_push_args()));
    // Quoted `;` does not end the segment: the whole arg run matches.
    let quoted = "-o 'ci;skip' -f";
    let m = args.find(quoted).expect("search runs").expect("matches");
    assert_eq!(m.as_str(), quoted);
    // An unquoted `&&` ends it: the match stops before the separator.
    let chained = "-f origin main && grep -f patterns log";
    let m = args.find(chained).expect("search runs").expect("matches");
    assert!(!m.as_str().contains('&'), "{}", m.as_str());
    assert!(chained[m.end()..].contains("&&"), "stops at the separator");
}

#[test]
fn nested_push_restarts_its_own_search() {
    // `git push git push ...` stays linear downstream because the args scan
    // stops at a nested push; here pin the guard that makes it stop.
    let args = compiled(&git_push_args());
    let m = args
        .find(" git push --force")
        .expect("search runs")
        .expect("matches");
    assert_eq!(m.as_str(), " ");
}
