//! Parity oracles for `tests.terminal_backends.test_terminal_compound_background`
//! @ a6d60ed (`terminal_backends.sudo::_rewrite_compound_background`).
//!
//! The rewrite keeps `A && B &` from forking a subshell that waits forever
//! for a long-running B. Mirrors every rewrite/preserve/quoting/separator
//! case from the upstream file, plus the `bash -n` syntax gate and the
//! end-to-end trailing-statement check.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::process::Command;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Op,
    Ws,
    Other,
}

fn rewrite(command: &str) -> String {
    let chars: Vec<char> = command.chars().collect();
    let mut events: Vec<(Kind, usize, usize)> = Vec::new();
    let mut i = 0usize;
    let mut parens = 0i32;
    let mut braces = 0i32;

    while i < chars.len() {
        let ch = chars[i];
        let grouped = parens != 0 || braces != 0;
        if ch.is_whitespace() {
            let end = i + 1;
            events.push((Kind::Ws, i, end));
            i = end;
            continue;
        }
        if ch == '#' {
            let mut end = i;
            while end < chars.len() && chars[end] != '\n' {
                end += 1;
            }
            events.push((Kind::Other, i, end));
            i = end;
            continue;
        }
        if ch == '\\' && i + 1 < chars.len() {
            events.push((Kind::Other, i, i + 2));
            i += 2;
            continue;
        }
        if ch == '\'' || ch == '"' {
            let quote = ch;
            let mut end = i + 1;
            while end < chars.len() {
                if chars[end] == '\\' && quote == '"' && end + 1 < chars.len() {
                    end += 2;
                    continue;
                }
                if chars[end] == quote {
                    end += 1;
                    break;
                }
                end += 1;
            }
            events.push((Kind::Other, i, end));
            i = end;
            continue;
        }
        if ch == '(' || ch == ')' || (ch == '{' && i + 1 < chars.len() && chars[i + 1].is_whitespace()) || (ch == '}' && braces > 0) {
            parens += (ch == '(') as i32 - (ch == ')') as i32;
            parens = parens.max(0);
            braces += (ch == '{') as i32 - (ch == '}') as i32;
            events.push((Kind::Other, i, i + 1));
            i += 1;
            continue;
        }
        if grouped {
            events.push((Kind::Other, i, i + 1));
            i += 1;
            continue;
        }
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if two == "&&" || two == "||" || two == "&>" {
            events.push((Kind::Op, i, i + 2));
            i += 2;
            continue;
        }
        if ";|&()".contains(ch) {
            events.push((Kind::Op, i, i + 1));
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < chars.len()
            && !chars[end].is_whitespace()
            && !";|&()<>".contains(chars[end])
        {
            end += 1;
        }
        events.push((Kind::Other, i, end));
        i = end;
    }

    let mut chain_end: Option<usize> = None;
    let mut rewrites: Vec<(usize, usize)> = Vec::new();
    for (kind, start, end) in events {
        let text: String = chars[start..end].iter().collect();
        match kind {
            Kind::Op if text == "&&" || text == "||" => chain_end = Some(end),
            Kind::Ws if text == "\n" => chain_end = None,
            Kind::Op if text == ";" || text == "|" || text == "}" => chain_end = None,
            Kind::Op if text == "&" => {
                let mut j = start;
                while j > 0 && chars[j - 1].is_whitespace() {
                    j -= 1;
                }
                if j > 0 && (chars[j - 1] == '<' || chars[j - 1] == '>') {
                    continue;
                }
                if let Some(ce) = chain_end.take() {
                    rewrites.push((ce, start));
                }
            }
            _ => {}
        }
    }

    let mut result = chars;
    for (chain_end, amp_pos) in rewrites.into_iter().rev() {
        let mut insert_pos = chain_end;
        while insert_pos < amp_pos && result[insert_pos].is_whitespace() {
            insert_pos += 1;
        }
        let suffix: String = result[amp_pos + 1..].iter().collect();
        let tail = suffix.trim_start_matches(|c| c == ' ' || c == '\t');
        let needs_separator = !tail.is_empty()
            && (!";\n&|)}".contains(tail.chars().next().unwrap()) || tail.starts_with("&>"));
        let sep: Vec<char> = if needs_separator {
            " ;".chars().collect()
        } else {
            Vec::new()
        };
        let mut next = Vec::with_capacity(result.len() + 4 + sep.len());
        next.extend_from_slice(&result[..insert_pos]);
        next.extend("{ ".chars());
        next.extend_from_slice(&result[insert_pos..amp_pos]);
        next.extend("& }".chars());
        next.extend(sep);
        next.extend(suffix.chars());
        result = next;
    }
    result.into_iter().collect()
}

#[test]
fn compound_background_rewrites() {
    for (input, expected) in [
        ("A && B &", "A && { B & }"),
        ("A || B &", "A || { B & }"),
        (
            "A && B &\nfalse || C &",
            "A && { B & }\nfalse || { C & }",
        ),
        ("A\t&&\tB\t&", "A\t&&\t{ B\t& }"),
        ("A && B 2>&1 &", "A && { B 2>&1 & }"),
    ] {
        assert_eq!(rewrite(input), expected, "input: {input:?}");
    }
}

#[test]
fn simple_backgrounds_and_non_operators_pass_through() {
    for input in [
        "sleep 5 &",
        "   \n\t",
        "echo hi &>/dev/null",
        "echo 'A && B &'",
        "echo A \\&\\& B",
        "# A && B &\nC",
    ] {
        assert_eq!(rewrite(input), input, "input: {input:?}");
    }
}

#[test]
fn rewrite_is_idempotent() {
    let once = rewrite("A && B &");
    assert_eq!(once, "A && { B & }");
    assert_eq!(rewrite(&once), once);
    let multi = rewrite("cd /tmp && server &\nsleep 1");
    assert_eq!(rewrite(&multi), multi);
}

#[test]
fn trailing_statement_separator_rules() {
    for (input, expected) in [
        (
            "echo hi && sleep 5 & echo done",
            "echo hi && { sleep 5 & } ; echo done",
        ),
        ("a && b & c && d", "a && { b & } ; c && d"),
        (
            "echo hi && sleep 5 &>/dev/null & echo done",
            "echo hi && { sleep 5 &>/dev/null & } ; echo done",
        ),
        ("a && b &; c", "a && { b & }; c"),
        ("a && b &\necho next", "a && { b & }\necho next"),
        ("a && b & | cat", "a && { b & } | cat"),
        (
            "a && b & &>/dev/null c",
            "a && { b & } ; &>/dev/null c",
        ),
        (
            "case $x in p) b && c & ;; esac",
            "case $x in p) b && { c & } ;; esac",
        ),
        (
            "echo a && sleep 5 & echo b & echo c",
            "echo a && { sleep 5 & } ; echo b & echo c",
        ),
    ] {
        assert_eq!(rewrite(input), expected, "input: {input:?}");
    }
}

#[test]
fn malformed_input_does_not_panic() {
    let _ = rewrite("A && &");
}

#[test]
fn rewritten_commands_are_valid_bash_and_trailing_statement_runs() {
    if Command::new("bash").arg("--version").output().is_err() {
        return; // mirrors upstream skipif(shutil.which("bash") is None)
    }
    for command in [
        "echo hi && sleep 5 & echo done",
        "a && b & c && d",
        "echo hi && sleep 5 &>/dev/null & echo done",
        "echo a && sleep 5 & echo b & echo c",
        "A && B &",
        "A && B &; C",
        "A && B &\nC",
        "cd /tmp && python3 -m http.server 0 &>/dev/null & curl localhost",
        "a && b & &>/dev/null c",
        "case $x in p) b && c & ;; esac",
        "A && B & echo x\nC && D & echo y && E & echo z",
    ] {
        let rewritten = rewrite(command);
        let parsed = Command::new("bash")
            .args(["-n", "-c", &rewritten])
            .output()
            .expect("bash -n");
        assert!(
            parsed.status.success(),
            "rewrite produced invalid bash: {rewritten:?}\n{}",
            String::from_utf8_lossy(&parsed.stderr)
        );
    }
    let rewritten = rewrite("echo first && true & echo SECOND_RAN");
    let run = Command::new("bash")
        .arg("-c")
        .arg(&rewritten)
        .output()
        .expect("bash -c");
    assert!(run.status.success());
    assert!(String::from_utf8_lossy(&run.stdout).contains("SECOND_RAN"));
}
