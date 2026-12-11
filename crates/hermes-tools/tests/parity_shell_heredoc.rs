//! Parity tests for approval/detection/shell_heredoc.py @ a6d60ed (332 LOC).
//!
//! Mirrors the unit-level behavior behind upstream
//! tests/approval/test_heredoc_floor_union.py and
//! tests/approval/test_heredoc_command_floors.py: quoted `cat` bodies are
//! inert data, code/runner/piped-to-shell bodies stay visible, `;`/`&&` and
//! non-filter pipes keep the body visible, and unterminated or unparsable
//! openers mask nothing.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::shell_heredoc::{
    iter_heredoc_bodies, mask_heredoc_bodies_for_shell_scan, strip_inert_heredoc_bodies,
};

fn strip(command: &str) -> String {
    strip_inert_heredoc_bodies(command, true)
}

#[test]
fn no_heredoc_is_untouched() {
    let command = "echo hi | grep x";
    assert_eq!(strip(command), command);
    assert_eq!(strip_inert_heredoc_bodies(command, false), command);
    assert_eq!(mask_heredoc_bodies_for_shell_scan(command, true), command);
    assert_eq!(mask_heredoc_bodies_for_shell_scan(command, false), command);
    assert!(iter_heredoc_bodies(command).is_empty());
}

#[test]
fn quoted_cat_body_is_masked_but_keeps_newlines() {
    assert_eq!(strip("cat <<'EOF'\nhello\nEOF"), "cat <<'EOF'\n\nEOF");
}

#[test]
fn masked_body_keeps_terminator_and_tail() {
    assert_eq!(
        strip("cat <<'EOF'\nhello\nEOF\necho done"),
        "cat <<'EOF'\n\nEOF\necho done"
    );
}

#[test]
fn multiline_body_keeps_its_newline_count() {
    assert_eq!(
        strip("cat > notes.md <<'EOF'\nintro\nline2\nEOF"),
        "cat > notes.md <<'EOF'\n\n\nEOF"
    );
}

#[test]
fn unquoted_body_stays_visible() {
    let command = "cat <<EOF\nhello\nEOF";
    assert_eq!(strip(command), command);
    assert_eq!(strip_inert_heredoc_bodies(command, false), command);
    assert_eq!(mask_heredoc_bodies_for_shell_scan(command, true), command);
}

#[test]
fn python_body_masked_only_when_code_consumers_allowed() {
    let command = "python3 - <<'EOF'\nprint(1)\nEOF";
    assert_eq!(
        strip(command),
        "python3 - <<'EOF'\n\nEOF"
    );
    assert_eq!(strip_inert_heredoc_bodies(command, false), command);
    assert_eq!(
        mask_heredoc_bodies_for_shell_scan(command, true),
        "python3 - <<'EOF'\nEOF"
    );
    assert_eq!(mask_heredoc_bodies_for_shell_scan(command, false), command);
}

#[test]
fn osascript_body_masked_only_when_code_consumers_allowed() {
    let command = "osascript <<'EOF'\nsay \"hi\"\nEOF";
    assert_eq!(strip(command), "osascript <<'EOF'\n\nEOF");
    assert_eq!(strip_inert_heredoc_bodies(command, false), command);
}

#[test]
fn pipe_to_shell_stays_visible() {
    for command in [
        "cat <<'EOF' | sh\nx\nEOF",
        "cat <<'EOF' | sudo sh\nx\nEOF",
        "cat <<'EOF' | bash\nx\nEOF",
        "cat <<'EOF' | tee run.sh\nx\nEOF",
        "cat <<'EOF' | ./grep x\ndata\nEOF",
    ] {
        assert_eq!(strip(command), command, "{command}");
        assert_eq!(
            mask_heredoc_bodies_for_shell_scan(command, false),
            command,
            "{command}"
        );
    }
}

#[test]
fn pipe_to_text_filter_is_masked() {
    for (command, masked) in [
        (
            "cat <<'EOF' | grep foo\nx\nEOF",
            "cat <<'EOF' | grep foo\n\nEOF",
        ),
        ("cat <<'EOF' | jq .\nx\nEOF", "cat <<'EOF' | jq .\n\nEOF"),
        (
            "cat <<'EOF' | head -5\nx\nEOF",
            "cat <<'EOF' | head -5\n\nEOF",
        ),
        (
            "cat <<'EOF' |& grep x\ndata\nEOF",
            "cat <<'EOF' |& grep x\n\nEOF",
        ),
        (
            "cat <<'EOF' | grep a | wc -l\nx\nEOF",
            "cat <<'EOF' | grep a | wc -l\n\nEOF",
        ),
        (
            "cat <<'EOF' 2>&1 | grep x\ndata\nEOF",
            "cat <<'EOF' 2>&1 | grep x\n\nEOF",
        ),
    ] {
        assert_eq!(strip(command), masked, "{command}");
    }
}

#[test]
fn pipe_filter_is_case_sensitive() {
    let command = "cat <<'EOF' | GREP x\ndata\nEOF";
    assert_eq!(strip(command), command);
}

#[test]
fn operator_after_heredoc_keeps_body_visible() {
    for command in [
        "cat <<'EOF'; echo hi\nx\nEOF",
        "cat <<'EOF' && echo hi\nx\nEOF",
        "cat <<'EOF' || echo hi\nx\nEOF",
        "cat <<'EOF' & echo hi\nx\nEOF",
        "cat <<'EOF' | grep x; echo hi\nx\nEOF",
    ] {
        assert_eq!(strip(command), command, "{command}");
    }
}

#[test]
fn non_consumer_owner_stays_visible() {
    for command in [
        "sh -s <<'EOF'\nx\nEOF",
        "bash <<'EOF'\nx\nEOF",
        "ssh host <<'EOF'\nx\nEOF",
        "sudo bash <<'EOF'\nx\nEOF",
        "sudo cat <<'EOF'\nx\nEOF",
        "timeout cat <<'EOF'\nx\nEOF",
    ] {
        assert_eq!(strip(command), command, "{command}");
    }
}

#[test]
fn wrappers_env_assignments_and_env_are_masked() {
    for (command, masked) in [
        (
            "timeout 600 python3 <<'EOF'\nprint(1)\nEOF",
            "timeout 600 python3 <<'EOF'\n\nEOF",
        ),
        (
            "VAR=1 cat <<'EOF'\nx\nEOF",
            "VAR=1 cat <<'EOF'\n\nEOF",
        ),
        ("env cat <<'EOF'\nx\nEOF", "env cat <<'EOF'\n\nEOF"),
        (
            "nice -n 5 cat <<'EOF'\nx\nEOF",
            "nice -n 5 cat <<'EOF'\n\nEOF",
        ),
        (
            "nohup cat <<'EOF'\nx\nEOF",
            "nohup cat <<'EOF'\n\nEOF",
        ),
    ] {
        assert_eq!(strip(command), masked, "{command}");
    }
}

#[test]
fn consumer_match_is_case_insensitive() {
    assert_eq!(strip("CAT <<'EOF'\nx\nEOF"), "CAT <<'EOF'\n\nEOF");
}

#[test]
fn quoted_command_name_stays_visible() {
    let command = "\"cat\" <<'EOF'\nx\nEOF";
    assert_eq!(strip(command), command);
}

#[test]
fn substitution_marker_in_opener_stays_visible() {
    for command in [
        "cat <<'EOF' | grep $(x)\ndata\nEOF",
        "cat <<'EOF' | grep `x`\ndata\nEOF",
        "cat <<'EOF' | grep (x)\ndata\nEOF",
    ] {
        assert_eq!(strip(command), command, "{command}");
    }
}

#[test]
fn dollar_quoted_delimiter_masks_nothing() {
    for command in ["cat <<$'E'\nx\nE\n", "cat <<$\"E\"\nx\nE\n"] {
        assert_eq!(strip(command), command, "{command}");
        assert!(iter_heredoc_bodies(command).is_empty(), "{command}");
    }
}

#[test]
fn herestring_is_not_a_heredoc() {
    let command = "cat <<<'foo'\necho hi";
    assert_eq!(strip(command), command);
    assert!(iter_heredoc_bodies(command).is_empty());
}

#[test]
fn arithmetic_shift_is_not_a_heredoc() {
    let command = "echo $((1<<2))\necho hi";
    assert_eq!(strip(command), command);
    assert!(iter_heredoc_bodies(command).is_empty());
}

#[test]
fn unterminated_body_stays_visible() {
    let command = "cat > notes.txt <<'EOF'\nno terminator here";
    assert_eq!(strip(command), command);
    assert_eq!(mask_heredoc_bodies_for_shell_scan(command, false), command);
    assert!(iter_heredoc_bodies(command).is_empty());
}

#[test]
fn opener_with_no_body_line_stays_visible() {
    let command = "cat <<'EOF'";
    assert_eq!(strip(command), command);
    assert!(iter_heredoc_bodies(command).is_empty());
}

#[test]
fn strip_tabs_form_is_masked() {
    assert_eq!(
        strip("cat <<-'EOF'\n\tdata\n\tEOF"),
        "cat <<-'EOF'\n\n\tEOF"
    );
}

#[test]
fn crlf_terminator_is_matched() {
    assert_eq!(
        strip("cat <<'EOF'\r\ndata\r\nEOF\r\n"),
        "cat <<'EOF'\r\n\nEOF\r\n"
    );
}

#[test]
fn empty_quoted_delimiter_closes_on_empty_line() {
    assert_eq!(strip("cat <<''\nx\n\n"), "cat <<''\n\n\n");
}

#[test]
fn mask_scan_drops_bodies_but_keeps_terminator() {
    assert_eq!(
        mask_heredoc_bodies_for_shell_scan(
            "cat > notes.md <<'EOF'\nintro\nline2\nEOF\ngit add notes.md",
            false
        ),
        "cat > notes.md <<'EOF'\nEOF\ngit add notes.md"
    );
}

#[test]
fn quote_in_body_does_not_hide_the_tail() {
    assert_eq!(
        strip("cat > notes.txt <<'EOF'\nit's data\nEOF\necho hi"),
        "cat > notes.txt <<'EOF'\n\nEOF\necho hi"
    );
}

#[test]
fn quote_in_comment_does_not_break_the_opener() {
    assert_eq!(
        strip("cat > notes.txt <<'EOF' # don't expand\nit's data\nEOF\necho hi"),
        "cat > notes.txt <<'EOF' # don't expand\n\nEOF\necho hi"
    );
}

#[test]
fn units_after_a_body_are_still_scanned() {
    assert_eq!(
        strip("cat <<'EOF'\nx\nEOF\ncat <<'EOF'\ny\nEOF"),
        "cat <<'EOF'\n\nEOF\ncat <<'EOF'\n\nEOF"
    );
}

#[test]
fn mixed_quoted_and_unquoted_stays_visible() {
    let command = "cat <<'A' <<B\nx\nA\ny\nB";
    assert_eq!(strip(command), command);
}

#[test]
fn quoted_operator_in_owner_stays_visible() {
    let command = "echo '<<' <<'EOF'\nx\nEOF";
    assert_eq!(strip(command), command);
}

#[test]
fn iter_yields_unit_and_body() {
    assert_eq!(
        iter_heredoc_bodies("cat <<'EOF'\nhello\nEOF"),
        vec![("cat <<'EOF'".to_string(), "hello\n".to_string())]
    );
    assert_eq!(
        iter_heredoc_bodies("cat > notes.txt <<'EOF'\nit's data\nEOF"),
        vec![(
            "cat > notes.txt <<'EOF'".to_string(),
            "it's data\n".to_string()
        )]
    );
}

#[test]
fn iter_joins_multiple_bodies_without_terminators() {
    assert_eq!(
        iter_heredoc_bodies("cat <<'A' <<'B'\nx\nA\ny\nB"),
        vec![("cat <<'A' <<'B'".to_string(), "x\ny\n".to_string())]
    );
}
