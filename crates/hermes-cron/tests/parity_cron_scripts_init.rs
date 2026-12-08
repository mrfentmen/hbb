//! Rust parity tests for `cron.scripts.__init__` @ a6d60ed.
//!
//! Oracle: source-as-oracle (docstring-only package marker — no upstream test
//! exercises it directly). Upstream's only observable value is
//! `cron.scripts.__doc__`; the Rust port publishes it as
//! `hermes_cron::scripts::PACKAGE_DOC`.

// TIER: unit — the package docstring is preserved verbatim.
// PARITY: cron/scripts/__init__.py @ a6d60ed
#[test]
fn scripts_package_doc_matches_upstream() {
    assert_eq!(
        hermes_cron::scripts::PACKAGE_DOC,
        "Scripts shipped with the cron subsystem (runnable via ``python3 -m cron.scripts.<name>``)."
    );
}

// TIER: unit — the documented runnable-module convention stays in the doc.
// PARITY: cron/scripts/__init__.py @ a6d60ed (``python3 -m cron.scripts.<name>``)
#[test]
fn scripts_package_doc_keeps_module_run_convention() {
    let doc = hermes_cron::scripts::PACKAGE_DOC;
    assert!(doc.contains("Scripts shipped with the cron subsystem"), "{doc}");
    assert!(doc.contains("python3 -m cron.scripts.<name>"), "{doc}");
}
