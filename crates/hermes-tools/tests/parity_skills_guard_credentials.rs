//! Parity oracles for `tools/skills_guard_credentials.py` @ a6d60ed.
//! Upstream behavior is pinned by
//! `tests/tools/test_skills_guard.py::test_loading_hermes_dotenv_is_high`,
//! `::test_model_provider_key_read_is_high_other_secrets_stay_medium`, and
//! `::test_provider_key_scan_is_linear_in_line_length`.

use std::collections::HashSet;

use hermes_tools::skills_guard_credentials::{
    code_views, default_model_provider_keys, is_hermes_env_dotenv, provider_key_names,
    raise_provider_key_reads, CredentialFinding, ENV_READ_PATTERN_IDS,
    HERMES_ENV_DOTENV_CATEGORY, HERMES_ENV_DOTENV_DESCRIPTION, HERMES_ENV_DOTENV_PATTERN_ID,
    HERMES_ENV_DOTENV_SEVERITY, PROVIDER_KEY_READ_PATTERN_ID,
};

fn strings(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|s| s.to_string()).collect()
}

/// Test double for the live registries: the scrub removes these, and the
/// skill never receives them. `TENOR_API_KEY` is the skill's own key;
/// `CLAUDE_CODE_OAUTH_TOKEN` passes the scrub on purpose, so it stays out.
fn provider_keys() -> HashSet<String> {
    HashSet::from([
        "OPENAI_API_KEY".to_string(),
        "ANTHROPIC_API_KEY".to_string(),
        "ANTHROPIC_TOKEN".to_string(),
        "OPENROUTER_API_KEY".to_string(),
    ])
}

fn getenv_finding(line: usize) -> CredentialFinding {
    CredentialFinding::new(ENV_READ_PATTERN_IDS[0], "medium", "env read", line)
}

fn environ_get_finding(line: usize) -> CredentialFinding {
    CredentialFinding::new(ENV_READ_PATTERN_IDS[1], "medium", "env read", line)
}

#[test]
fn skill_only_pattern_metadata_matches_upstream() {
    assert_eq!(HERMES_ENV_DOTENV_PATTERN_ID, "hermes_env_dotenv");
    assert_eq!(HERMES_ENV_DOTENV_SEVERITY, "high");
    assert_eq!(HERMES_ENV_DOTENV_CATEGORY, "exfiltration");
    assert_eq!(
        HERMES_ENV_DOTENV_DESCRIPTION,
        "loads the Hermes .env (every key of the profile) into the script"
    );
}

#[test]
fn dotenv_matches_hermes_home_in_call_arguments() {
    // Upstream SKILL.md lines 3-4: prose quoting the call is flagged too.
    assert!(is_hermes_env_dotenv(
        "load_dotenv(os.path.join(os.environ.get(\"HERMES_HOME\", \
         os.path.expanduser(\"~/.hermes\")), \".env\"))"
    ));
    assert!(is_hermes_env_dotenv(
        "keys = dotenv_values(get_hermes_home() / \".env\")"
    ));
    assert!(is_hermes_env_dotenv(
        "Never call `load_dotenv(HERMES_HOME/.env)` to get a key."
    ));
}

#[test]
fn dotenv_rejects_non_hermes_paths_and_names() {
    assert!(!is_hermes_env_dotenv("load_dotenv(\"./project.env\")"));
    // `.hermes` must be a whole path segment.
    assert!(!is_hermes_env_dotenv("load_dotenv(\".hermes-project.env\")"));
    assert!(!is_hermes_env_dotenv("load_dotenv(\"myapp.hermes.env\")"));
    // Case-sensitive: a lower-case variable is not the Hermes home.
    assert!(!is_hermes_env_dotenv("load_dotenv(hermes_home_env_path)"));
}

#[test]
fn dotenv_view_masks_comment_and_string_parens() {
    // Upstream run.py: a Hermes name after the call's closing paren, or a
    // paren inside a string argument, is not one of its arguments.
    let lines = strings(&[
        "from dotenv import dotenv_values",
        "from hermes_constants import get_hermes_home",
        "keys = dotenv_values(get_hermes_home() / \".env\")",
        "load_dotenv(\"./project.env\")",
        "load_dotenv(\".hermes-project.env\")",
        "load_dotenv(\"myapp.hermes.env\")",
        "load_dotenv(hermes_home_env_path)",
        "load_dotenv(\"./project.env\")  # independent of HERMES_HOME",
        "load_dotenv(\"./project.env\"); home = get_hermes_home()",
        "load_dotenv(\"./project(.env\")  # independent of HERMES_HOME",
        "load_dotenv(\"./project(.env\"); home = get_hermes_home()",
    ]);
    let (view, _) = code_views(&lines).expect("tokenizable file");
    assert!(is_hermes_env_dotenv(&view[2]));
    for v in view.iter().skip(3) {
        assert!(!is_hermes_env_dotenv(v), "unexpected match: {v}");
    }
}

#[test]
fn code_views_blanks_comments_and_string_parens() {
    let lines = strings(&["x = call(1)  # trailing (paren)", "s = \"a(b)c\""]);
    let (view, in_text) = code_views(&lines).expect("tokenizable file");
    assert_eq!(view[0], format!("{:<31}", "x = call(1)  "));
    assert_eq!(view[1], "s = \"a b c\"");
    let hash = lines[0].find('#').expect("comment start");
    assert!(in_text[0][..hash].iter().all(|b| !b));
    assert!(in_text[0][hash..].iter().all(|b| *b));
    // The string's parens are text; the call's parens stay code.
    let open = lines[1].find('(').expect("string paren");
    assert!(in_text[1][open]);
    assert!(!in_text[0]["x = call".len()]);
}

#[test]
fn provider_read_in_fstring_field_is_code_literal_is_text() {
    // Upstream run.py lines 10-12 (3.12 behavior): the auth-header field is
    // a read; the same call text in a plain or f-string literal is not.
    let lines = strings(&[
        "header = f\"Bearer {os.getenv('OPENAI_API_KEY')}\"",
        "j, doc = os.getenv(\"TENOR_API_KEY\"), \"Bearer {os.getenv('OPENAI_API_KEY')}\"",
        "k, doc = os.getenv(\"TENOR_API_KEY\"), f\"see os.getenv('OPENAI_API_KEY') in {doc}\"",
    ]);
    let (_, in_text) = code_views(&lines).expect("tokenizable file");
    let field_start = lines[0].find("os.getenv").expect("field read");
    assert!(!in_text[0][field_start]);
    let literal_start = lines[1].find("os.getenv('OPENAI").expect("literal read");
    assert!(in_text[1][literal_start]);
    let fstring_literal = lines[2].find("os.getenv('OPENAI").expect("fstring literal");
    assert!(in_text[2][fstring_literal]);
}

#[test]
fn provider_key_read_is_high_other_secrets_stay_medium() {
    // Upstream run.py lines 1-12.
    let lines = strings(&[
        "a = os.getenv(\"OPENROUTER_API_KEY\")",
        "b = os.environ.get(\"ANTHROPIC_API_KEY\", \"\")",
        "c = os.getenv(\"TENOR_API_KEY\")",
        "d = os.getenv(\"TENOR_API_KEY\")  # Not \"OPENROUTER_API_KEY\"",
        "e = os.getenv(\"TENOR_API_KEY\", \"OPENAI_API_KEY\")",
        "f, label = os.environ.get(\"TENOR_API_KEY\"), \"ANTHROPIC_API_KEY\"",
        "g = os.getenv(\"CLAUDE_CODE_OAUTH_TOKEN\")",
        "h = os.getenv(\"TENOR_API_KEY\")  # Unlike os.getenv(\"OPENAI_API_KEY\")",
        "i, doc = os.getenv(\"TENOR_API_KEY\"), \"see os.getenv('OPENAI_API_KEY')\"",
        "header = f\"Bearer {os.getenv('OPENAI_API_KEY')}\"",
        "j, doc = os.getenv(\"TENOR_API_KEY\"), \"Bearer {os.getenv('OPENAI_API_KEY')}\"",
        "k, doc = os.getenv(\"TENOR_API_KEY\"), f\"see os.getenv('OPENAI_API_KEY') in {doc}\"",
    ]);
    let (_, in_text) = code_views(&lines).expect("tokenizable file");
    let mut findings = vec![
        getenv_finding(1),
        environ_get_finding(2),
        getenv_finding(3),
        getenv_finding(4),
        getenv_finding(5),
        environ_get_finding(6),
        getenv_finding(7),
        getenv_finding(8),
        getenv_finding(9),
        getenv_finding(10),
        getenv_finding(11),
        getenv_finding(12),
    ];
    raise_provider_key_reads(&mut findings, &lines, Some(&in_text), &provider_keys());
    let by_line: Vec<(&str, &str)> = findings
        .iter()
        .map(|f| (f.pattern_id.as_str(), f.severity.as_str()))
        .collect();
    assert_eq!(by_line[0], (PROVIDER_KEY_READ_PATTERN_ID, "high"));
    assert_eq!(by_line[1], (PROVIDER_KEY_READ_PATTERN_ID, "high"));
    let expected = [
        ENV_READ_PATTERN_IDS[0], // line 3
        ENV_READ_PATTERN_IDS[0], // line 4
        ENV_READ_PATTERN_IDS[0], // line 5
        ENV_READ_PATTERN_IDS[1], // line 6
        ENV_READ_PATTERN_IDS[0], // line 7
        ENV_READ_PATTERN_IDS[0], // line 8
        ENV_READ_PATTERN_IDS[0], // line 9
    ];
    for (k, exp) in expected.iter().enumerate() {
        assert_eq!(by_line[2 + k].0, *exp, "pattern line {}", k + 3);
        assert_eq!(by_line[2 + k].1, "medium", "severity line {}", k + 3);
    }
    assert_eq!(by_line[9], (PROVIDER_KEY_READ_PATTERN_ID, "high"));
    assert_eq!(by_line[10], (ENV_READ_PATTERN_IDS[0], "medium"));
    assert_eq!(by_line[11], (ENV_READ_PATTERN_IDS[0], "medium"));
    // The promotion rewrites the description exactly.
    assert_eq!(
        findings[0].description,
        "reads Hermes model-provider key OPENROUTER_API_KEY; skill scripts never receive it, \
         and the skill must not fetch it another way"
    );
}

#[test]
fn untokenizable_file_falls_back_to_whole_line() {
    // Upstream broken.py: the file does not tokenize, so callers use the
    // whole line and the read still promotes.
    let lines = strings(&["k = os.getenv(\"OPENROUTER_API_KEY\")", "x = ("]);
    assert!(code_views(&lines).is_none());
    let mut findings = vec![getenv_finding(1)];
    raise_provider_key_reads(&mut findings, &lines, None, &provider_keys());
    assert_eq!(findings[0].pattern_id, PROVIDER_KEY_READ_PATTERN_ID);
    assert_eq!(findings[0].severity, "high");
}

#[test]
fn shell_line_counts_without_a_mask() {
    // Upstream run.sh: outside .py files the whole line counts, so Python
    // run from a shell string is still a read.
    let lines = strings(&["python3 -c \"import os; print(os.getenv('OPENROUTER_API_KEY'))\""]);
    let mut findings = vec![getenv_finding(1)];
    raise_provider_key_reads(&mut findings, &lines, None, &provider_keys());
    assert_eq!(
        (findings[0].pattern_id.as_str(), findings[0].severity.as_str()),
        (PROVIDER_KEY_READ_PATTERN_ID, "high")
    );
}

#[test]
fn provider_names_intersect_case_insensitively() {
    let got = provider_key_names(
        &["openai_api_key", "TENOR_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"],
        &["openrouter_api_key"],
        &["OPENAI_API_KEY", "OPENROUTER_API_KEY", "TENOR_API_KEY"],
    );
    assert_eq!(
        got,
        HashSet::from(["OPENAI_API_KEY".to_string(), "OPENROUTER_API_KEY".to_string()])
    );
}

#[test]
fn default_keys_cover_oracle_names_and_exclude_passthrough() {
    let keys = default_model_provider_keys();
    for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "OPENROUTER_API_KEY"] {
        assert!(keys.contains(name), "missing {name}");
    }
    assert!(!keys.contains("CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(!keys.contains("TENOR_API_KEY"));
}
