//! Parity oracles for `tools/code_execution_lifecycle.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_execute_code_lifecycle_inert_text.py`: a cell
//! that only prints or writes the lifecycle command as documentation stays
//! inert, while a cell that can reach a process (or hides bindings in a
//! nested scope, branch, loop, or comprehension) is still refused. The cron
//! `LifecycleCommandScan` is injected as a fake here (allowed: test doubles
//! live in `tests/`, never in production); production wires the real
//! gateway/cron scanner.

use hermes_tools::code_execution_lifecycle::{
    build_gateway_rejection, is_inert_import, is_inert_python, is_safe_builtin,
    is_sink_attribute, lifecycle_guard_rejection, HOST_INTERPRETER_KILL_REJECTION,
    MAX_MATCH_CHARS, LifecycleCommandScan,
};

const CMD: &str = "sudo systemctl restart hermes-gateway.service";

/// Fake cron scan: any text naming the gateway unit carries a lifecycle
/// command; nothing here models the interpreter-image (Branch E) pass
/// except when a test opts in via `host_kill`.
struct FakeScan {
    host_kill: bool,
}

impl LifecycleCommandScan for FakeScan {
    fn contains_gateway_lifecycle_command(&self, text: &str) -> bool {
        text.contains("hermes-gateway")
    }

    fn contains_host_interpreter_kill(&self, text: &str) -> bool {
        self.host_kill && text.contains("hermes-gateway")
    }

    fn first_gateway_lifecycle_match(&self, text: &str) -> Option<String> {
        if text.contains("hermes-gateway") {
            Some(CMD.to_string())
        } else {
            None
        }
    }
}

fn doc_scan() -> FakeScan {
    FakeScan { host_kill: false }
}

fn blocked(code: &str) -> Option<String> {
    lifecycle_guard_rejection(code, &doc_scan())
}

#[test]
fn documentation_only_cell_is_not_refused() {
    let cases = [
        format!("print(\"this script only prints; the command is: {CMD}\")"),
        format!("doc = \"Runbook:\\n    {CMD}\\n\"\nopen(\"runbook.md\", \"w\", encoding=\"utf-8\").write(doc)"),
        format!(
            "import json, pathlib\npathlib.Path(\"notes.md\").write_text(json.dumps({{\"fix\": \"{CMD}\"}}))"
        ),
        format!("with open(\"runbook.md\", \"w\") as fh:\n    fh.write(\"{CMD}\")"),
    ];
    for code in &cases {
        assert!(is_inert_python(code), "expected inert: {code}");
        assert_eq!(blocked(code), None, "expected no rejection: {code}");
    }
}

#[test]
fn cell_that_can_reach_a_process_is_still_refused() {
    let cases = [
        format!("import os\nos.system(\"{CMD}\")"),
        format!("import subprocess\nsubprocess.run(\"{CMD}\", shell=True)"),
        format!("os.system(\"{CMD}\")"),
        format!("sh(\"{CMD}\")"),
        format!("sh = sh\nsh(\"{CMD}\")"),
        format!("from hermes_tools import terminal\nterminal(\"{CMD}\")"),
        format!("exec(\"import os; os.system('{CMD}')\")"),
        format!("import pathlib\npathlib.os.system(\"{CMD}\")"),
        format!("print(\"{CMD}\""),
        format!("import hermes_tools\nhermes_tools.terminal(\"{CMD}\")"),
        format!("with sh(\"{CMD}\"):\n    pass"),
        format!(
            "with open(\"notes.md\") as fh:\n    sh = sh\n    sh(\"{CMD}\")"
        ),
        format!("p = ().__class__.__base__.__subclasses__()\nprint(\"{CMD}\")"),
    ];
    for code in &cases {
        assert!(!is_inert_python(code), "expected reaching: {code}");
        assert!(
            blocked(code).is_some(),
            "expected rejection: {code}"
        );
    }
}

#[test]
fn scoped_or_conditional_bindings_never_count_as_inert() {
    let cases = [
        format!("def g(sh): pass\nsh(\"{CMD}\")"),
        format!("g = lambda sh: 0\nsh(\"{CMD}\")"),
        format!("[0 for sh in []]\nsh(\"{CMD}\")"),
        format!("def g():\n    sh = 1\nsh(\"{CMD}\")"),
        format!("class K:\n    sh = 1\nsh(\"{CMD}\")"),
        format!("if 0:\n    sh = None\nsh(\"{CMD}\")"),
        format!("for sh in []:\n    pass\nsh(\"{CMD}\")"),
        format!("g = (x for x in [0])\ng.gi_frame.f_globals[\"sh\"](\"{CMD}\")"),
        format!(
            "import typing\ndef f(x: \"sh()\"): pass\ntyping.get_type_hints(f)\nprint(\"{CMD}\")"
        ),
        format!("def fmt(line):\n    return \"- \" + line\nprint(fmt(\"{CMD}\"))"),
    ];
    for code in &cases {
        assert!(!is_inert_python(code), "expected reaching: {code}");
        assert!(
            blocked(code).is_some(),
            "expected rejection: {code}"
        );
    }
}

#[test]
fn parser_exhaustion_is_scanned_as_before() {
    let parens = format!("{}{CMD}{}", "(".repeat(5000), ")".repeat(5000));
    let dotted = format!("a{} \nprint(\"{CMD}\")", ".b".repeat(200_000));
    for code in [&parens, &dotted] {
        assert!(!is_inert_python(code));
        assert!(blocked(code).is_some());
    }
}

#[test]
fn rejection_names_the_matched_command() {
    let code = format!("import os\nos.system(\"{CMD}\")");
    let rejection = blocked(&code).expect("must refuse gateway restart");
    assert!(rejection.contains("cannot restart or stop the gateway"));
    assert!(rejection.contains("systemctl restart hermes-gateway"));
}

#[test]
fn host_interpreter_kill_returns_the_host_rejection() {
    let scan = FakeScan { host_kill: true };
    let code = format!("import os\nos.system(\"{CMD}\")");
    let rejection = lifecycle_guard_rejection(&code, &scan).expect("must refuse");
    assert_eq!(rejection, HOST_INTERPRETER_KILL_REJECTION);
    assert!(rejection.contains("proc_"));
}

#[test]
fn no_lifecycle_match_returns_none() {
    let code = "import os\nos.system(\"echo hi\")";
    assert!(!code.contains("hermes-gateway"));
    assert_eq!(blocked(code), None);
}

#[test]
fn match_trigger_truncated_to_max_chars() {
    let long = "x".repeat(MAX_MATCH_CHARS + 80);
    let rejection = build_gateway_rejection(Some(&long));
    let trigger: String = long.chars().take(MAX_MATCH_CHARS).collect();
    assert!(rejection.contains(&format!("Matched `{trigger}` in the script.")));
    assert!(!rejection.contains(&long));
    assert!(build_gateway_rejection(None).contains("Run the lifecycle command"));
}

#[test]
fn allowlist_and_sink_spot_checks() {
    assert!(is_inert_import("json"));
    assert!(is_inert_import("pathlib"));
    assert!(!is_inert_import("os"));
    assert!(!is_inert_import("subprocess"));
    assert!(!is_inert_import("hermes_tools"));
    assert!(is_safe_builtin("print"));
    assert!(is_safe_builtin("open"));
    assert!(!is_safe_builtin("exec"));
    assert!(!is_safe_builtin("eval"));
    assert!(is_sink_attribute("os"));
    assert!(is_sink_attribute("system"));
    assert!(is_sink_attribute("__class__"));
    assert!(is_sink_attribute("get_type_hints"));
    assert!(!is_sink_attribute("write"));
    assert!(!is_sink_attribute("dumps"));
}

#[test]
fn empty_cell_is_inert() {
    assert!(is_inert_python(""));
    assert_eq!(blocked(""), None);
}
