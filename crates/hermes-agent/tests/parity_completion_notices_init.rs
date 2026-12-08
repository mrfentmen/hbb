//! Rust parity test for `agent/completion_notices/__init__.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream is a docstring-only facade with no dedicated
//! test package. The only observable value is `__doc__`, published as
//! `hermes_agent::completion_notices::PACKAGE_DOC`.

// TIER: unit — package docstring preserved verbatim.
// PARITY: agent/completion_notices/__init__.py @ a6d60ed
#[test]
fn completion_notices_package_doc_matches_upstream() {
    assert_eq!(
        hermes_agent::completion_notices::PACKAGE_DOC,
        "Notices a background process or a background delegation produces for the agent that started it.\n\n- ``rendering``: the text of each completion-queue event as the CLI, the gateway and the TUI hand it to the model.\n- ``awaiting``: whether a background process still has a notice on its way to its owner.\n"
    );
}
