//! Parity oracles for `skills/productivity/pdf/scripts/pdf_page_image.py`
//! @ a6d60ed (99 LOC). Upstream coverage is `test_page_image_export`
//! (render pages 1-2 at 72 DPI, assert two files and A4-ish pixel size) and
//! `test_page_image_bad_range` (`--pages 9` against a 2-page report exits
//! 4); the contract here is the script itself: 1-based spec parsing with
//! dedup and sort, exact stderr messages, exit codes, the encrypted-input
//! gate, `{prefix}{n:03d}.png` naming, and both result-JSON shapes.
//! Byte-level PDF I/O and rendering stay behind the
//! [`PdfPageImageBackend`] seam (frozen `Cargo.toml` carries no PDF
//! crate); tests drive the pure parts plus a `tests/`-local stub, which
//! never ships in production.

use hermes_tools::pdf_page_image::{
    available_backends, check_encrypted, missing_hints, no_backend_json, output_filename,
    output_path, parse_pages, plan_outputs, success_json, validate_request, EncryptedInput,
    PageImageRequestError, ParsePagesError, PdfPageImageBackend, DEFAULT_PAGES_SPEC,
    DEFAULT_PREFIX, ENCRYPTED_MESSAGE, EXIT_BAD_PAGES, EXIT_ENCRYPTED, EXIT_MISSING_DEPENDENCY,
    EXIT_SUCCESS, MISSING_PYPDF_MESSAGE,
};
use std::path::{Path, PathBuf};

#[test]
fn spec_forms_match_upstream_semantics() {
    // '1-3,5,9-' against 10 pages: inclusive, 1-based, sorted.
    assert_eq!(
        parse_pages("1-3,5,9-", 10).expect("in range"),
        vec![1, 2, 3, 5, 9, 10]
    );
    assert_eq!(parse_pages("2", 4).expect("single"), vec![2]);
    assert_eq!(parse_pages("-3", 5).expect("open start"), vec![1, 2, 3]);
    assert_eq!(parse_pages("4-", 6).expect("open end"), vec![4, 5, 6]);
    assert_eq!(parse_pages("1-", 2).expect("default spec"), vec![1, 2]);
    assert_eq!(DEFAULT_PAGES_SPEC, "1-");
    // Duplicates collapse and output sorts (upstream collects a set).
    assert_eq!(parse_pages("3,1-2,2", 4).expect("dedup"), vec![1, 2, 3]);
    assert_eq!(
        parse_pages(" 1-2 , 4 ", 4).expect("trims parts"),
        vec![1, 2, 4]
    );
    assert_eq!(
        parse_pages("1,,2", 4).expect("skips empties"),
        vec![1, 2]
    );
    assert!(parse_pages("", 4).expect("empty yields none").is_empty());
}

#[test]
fn reversed_range_contributes_nothing_like_upstream_range() {
    // Upstream range(3, 1 + 1) is empty: no pages, no error.
    assert!(parse_pages("3-1", 4).expect("empty range").is_empty());
    // A lone dash spans the whole document.
    assert_eq!(parse_pages("-", 3).expect("full span"), vec![1, 2, 3]);
}

#[test]
fn out_of_range_reports_sorted_pages_with_exit_four() {
    // test_page_image_bad_range: `--pages 9` against the 2-page report.
    let err = parse_pages("9", 2).expect_err("must reject");
    assert_eq!(
        err,
        ParsePagesError::OutOfRange {
            page_count: 2,
            bad: vec![9],
        }
    );
    assert_eq!(err.exit_code(), 4);
    assert_eq!(err.exit_code(), EXIT_BAD_PAGES);
    assert_eq!(err.message(), "pages out of range 1-2: [9]");
    assert_eq!(err.stderr(), "Error: pages out of range 1-2: [9]");
    assert_eq!(err.to_string(), "Error: pages out of range 1-2: [9]");
    // Multiple bad pages sort ascending in the message.
    let err = parse_pages("0,9,5", 4).expect_err("must reject");
    assert_eq!(err.message(), "pages out of range 1-4: [0, 9]");
}

#[test]
fn bad_integer_rejected_with_exit_four() {
    let err = parse_pages("abc", 4).expect_err("must reject");
    assert_eq!(
        err,
        ParsePagesError::InvalidNumber {
            raw: "abc".to_string(),
        }
    );
    assert_eq!(err.exit_code(), 4);
    assert_eq!(
        err.stderr(),
        "Error: invalid literal for int() with base 10: 'abc'"
    );
    parse_pages("1-x", 4).expect_err("bad range end must reject");
}

#[test]
fn encrypted_input_fails_with_exit_three_and_exact_message() {
    let err = check_encrypted(true, None, false).expect_err("needs password");
    assert_eq!(err, EncryptedInput);
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.exit_code(), EXIT_ENCRYPTED);
    assert_eq!(err.message(), "File is encrypted; pass --password.");
    assert_eq!(err.message(), ENCRYPTED_MESSAGE);
    assert_eq!(err.to_string(), ENCRYPTED_MESSAGE);
    // Wrong password fails the same way.
    check_encrypted(true, Some("wrong"), false).expect_err("wrong password");
    // Correct password and plain input pass.
    check_encrypted(true, Some("pw"), true).expect("correct password");
    check_encrypted(false, None, false).expect("not encrypted");
    check_encrypted(false, Some("unused"), false).expect("not encrypted");
}

#[test]
fn missing_pypdf_message_and_exit_codes_match_upstream() {
    assert_eq!(EXIT_SUCCESS, 0);
    assert_eq!(EXIT_MISSING_DEPENDENCY, 2);
    assert_eq!(EXIT_ENCRYPTED, 3);
    assert_eq!(EXIT_BAD_PAGES, 4);
    assert_eq!(
        MISSING_PYPDF_MESSAGE,
        "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
    );
}

#[test]
fn backend_preference_order_and_missing_hints_match_raster() {
    assert_eq!(available_backends(true, true), vec!["pypdfium2", "pdftoppm"]);
    assert_eq!(available_backends(true, false), vec!["pypdfium2"]);
    assert_eq!(available_backends(false, true), vec!["pdftoppm"]);
    assert!(available_backends(false, false).is_empty());
    let hints = missing_hints();
    assert_eq!(hints.len(), 2);
    assert!(hints[0].contains("pypdfium2"));
    assert!(hints[1].contains("pdftoppm"));
}

#[test]
fn output_names_use_prefix_and_zero_padded_pages() {
    assert_eq!(DEFAULT_PREFIX, "page");
    assert_eq!(output_filename("page", 1), "page001.png");
    assert_eq!(output_filename("page", 12), "page012.png");
    assert_eq!(output_filename("img-", 1234), "img-1234.png");
    assert_eq!(
        output_path("out", "page", 2),
        PathBuf::from("out/page002.png")
    );
    let planned = plan_outputs("out", "page", &[1, 2]);
    assert_eq!(
        planned,
        vec![
            PathBuf::from("out/page001.png"),
            PathBuf::from("out/page002.png"),
        ]
    );
}

#[test]
fn result_json_shapes_match_upstream_prints() {
    let files = vec!["out/page001.png".to_string(), "out/page002.png".to_string()];
    let value = success_json(72, 2, &files);
    assert_eq!(value["rendered"], serde_json::json!(true));
    assert_eq!(value["dpi"], serde_json::json!(72));
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert_eq!(value["files"], serde_json::json!(files));
    let missing = missing_hints();
    let value = no_backend_json(&missing);
    assert_eq!(value["rendered"], serde_json::json!(false));
    assert_eq!(value["missing"].as_array().expect("array").len(), 2);
}

#[test]
fn validation_rejects_missing_input_and_out_dir() {
    assert_eq!(
        validate_request("", "1-", 150, "out", "page", None).expect_err("needs input"),
        PageImageRequestError::MissingInput
    );
    assert_eq!(
        validate_request("in.pdf", "1-", 150, "", "page", None).expect_err("needs out dir"),
        PageImageRequestError::MissingOutDir
    );
    for err in [
        PageImageRequestError::MissingInput,
        PageImageRequestError::MissingOutDir,
    ] {
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.exit_code(), EXIT_MISSING_DEPENDENCY);
    }
    let req = validate_request("in.pdf", "1-2", 72, "out", "page", Some("pw")).expect("valid");
    assert_eq!(req.pdf, "in.pdf");
    assert_eq!(req.pages_spec, "1-2");
    assert_eq!(req.dpi, 72);
    assert_eq!(req.out_dir, "out");
    assert_eq!(req.prefix, "page");
    assert_eq!(req.password.as_deref(), Some("pw"));
}

#[test]
fn backend_seam_renders_pages_in_order_to_planned_paths() {
    #[derive(Debug, Default)]
    struct StubRender {
        seen: std::cell::RefCell<Vec<(u32, PathBuf)>>,
    }
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PdfPageImageBackend for StubRender {
        type Error = StubError;
        fn page_count(&self, pdf: &str, _password: Option<&str>) -> Result<usize, Self::Error> {
            assert_eq!(pdf, "report.pdf");
            Ok(2)
        }
        fn render_page(
            &self,
            pdf: &str,
            page: u32,
            dpi: i64,
            _password: Option<&str>,
            out_path: &Path,
        ) -> Result<(), Self::Error> {
            assert_eq!(pdf, "report.pdf");
            assert_eq!(dpi, 72);
            self.seen.borrow_mut().push((page, out_path.to_path_buf()));
            Ok(())
        }
    }
    let stub = StubRender::default();
    let page_count = stub.page_count("report.pdf", None).expect("stub header");
    let pages = parse_pages("1-2", page_count).expect("in range");
    let planned = plan_outputs("out", "page", &pages);
    for (page, path) in pages.iter().zip(planned.iter()) {
        stub.render_page("report.pdf", *page, 72, None, path)
            .expect("stub renders");
    }
    assert_eq!(
        stub.seen.borrow().clone(),
        vec![
            (1, PathBuf::from("out/page001.png")),
            (2, PathBuf::from("out/page002.png")),
        ]
    );
}
