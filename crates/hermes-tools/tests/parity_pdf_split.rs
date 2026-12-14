//! Parity oracles for `skills/productivity/pdf/scripts/pdf_split.py` @ a6d60ed
//! (84 LOC). Upstream coverage is `test_merge_split_rotate` (merge two
//! copies, split `"2-3"` with `--rotate 90` yields 2 pages at 90 degrees)
//! and `test_compress` (`"1-2"` with `--compress` keeps the text); the
//! contract here is the script itself: 1-based spec parsing, exact stderr
//! messages, exit codes, the encrypted-input gate, and the result JSON
//! shape. Byte-level PDF I/O is behind the [`PdfSplitBackend`] seam (frozen
//! `Cargo.toml` carries no PDF crate); tests drive the pure parts plus a
//! `tests/`-local stub, which never ships in production.

use hermes_tools::pdf_split::{
    check_encrypted, parse_pages, result_json, validate_request, EncryptedInput, ParsePagesError,
    PdfSplitBackend, SplitRequestError, ENCRYPTED_MESSAGE, EXIT_ENCRYPTED_INPUT,
    EXIT_MISSING_DEPENDENCY, EXIT_SUCCESS, MISSING_PYPDF_MESSAGE, ROTATE_MESSAGE,
};

#[test]
fn split_middle_range_of_merged_report() {
    // test_merge_split_rotate: merged report has 4 pages; "2-3" extracts 2.
    assert_eq!(parse_pages("2-3", 4).expect("in range"), vec![1, 2]);
}

#[test]
fn spec_forms_match_upstream_semantics() {
    // '1-3,5,9-' against 10 pages: ranges are inclusive and 1-based.
    assert_eq!(
        parse_pages("1-3,5,9-", 10).expect("in range"),
        vec![0, 1, 2, 4, 8, 9]
    );
    assert_eq!(parse_pages("2", 4).expect("single"), vec![1]);
    assert_eq!(parse_pages("-3", 5).expect("open start"), vec![0, 1, 2]);
    assert_eq!(parse_pages("4-", 6).expect("open end"), vec![3, 4, 5]);
    assert_eq!(
        parse_pages("1,,2", 4).expect("skips empties"),
        vec![0, 1]
    );
    assert_eq!(
        parse_pages(" 1-2 , 4 ", 4).expect("trims parts"),
        vec![0, 1, 3]
    );
    assert!(parse_pages("", 4).expect("empty yields none").is_empty());
}

#[test]
fn out_of_bounds_reports_part_and_page_count_with_exit_two() {
    for spec in ["0", "5", "3-2", "2-9", "9-"] {
        let err = parse_pages(spec, 4).expect_err("must reject");
        assert_eq!(
            err,
            ParsePagesError::OutOfBounds {
                part: spec.to_string(),
                page_count: 4,
            }
        );
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.exit_code(), EXIT_MISSING_DEPENDENCY);
        assert_eq!(err.stderr(), format!("Error: Page range '{spec}' out of bounds (1-4)"));
    }
    // Upstream wraps the failing part, not the whole spec.
    let err = parse_pages("1-2,9", 4).expect_err("must reject");
    assert_eq!(err.message(), "Page range '9' out of bounds (1-4)");
}

#[test]
fn bad_integer_rejected_with_exit_two() {
    let err = parse_pages("abc", 4).expect_err("must reject");
    assert_eq!(
        err,
        ParsePagesError::InvalidNumber {
            part: "abc".to_string(),
            raw: "abc".to_string(),
        }
    );
    assert_eq!(err.exit_code(), 2);
    assert_eq!(
        err.stderr(),
        "Error: invalid literal for int() with base 10: 'abc'"
    );
    parse_pages("1-x", 4).expect_err("bad range end must reject");
}

#[test]
fn rotation_gate_matches_upstream() {
    for bad in [45, 1, -45, 91] {
        let err = validate_request("in.pdf", "1-2", "out.pdf", bad, false, None)
            .expect_err("must reject");
        assert_eq!(err, SplitRequestError::BadRotate(bad));
        assert_eq!(err.exit_code(), 2);
        assert_eq!(err.stderr(), ROTATE_MESSAGE);
        assert_eq!(err.stderr(), "Error: --rotate must be a multiple of 90");
    }
    for ok in [0, 90, 180, 270, 360, -90] {
        let req = validate_request("in.pdf", "1-2", "out.pdf", ok, false, None).expect("valid");
        assert_eq!(req.rotate, ok);
    }
}

#[test]
fn encrypted_input_fails_with_exit_three_and_exact_message() {
    let err = check_encrypted("report.pdf", true, None, false).expect_err("needs password");
    assert_eq!(
        err,
        EncryptedInput {
            input: "report.pdf".to_string()
        }
    );
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.exit_code(), EXIT_ENCRYPTED_INPUT);
    assert_eq!(err.message(), "Error: input is encrypted; pass --password");
    assert_eq!(err.message(), ENCRYPTED_MESSAGE);
    assert_eq!(err.to_string(), ENCRYPTED_MESSAGE);
    // Wrong password fails the same way.
    check_encrypted("report.pdf", true, Some("wrong"), false).expect_err("wrong password");
    // Correct password and plain input pass.
    check_encrypted("report.pdf", true, Some("pw"), true).expect("correct password");
    check_encrypted("report.pdf", false, None, false).expect("not encrypted");
    check_encrypted("report.pdf", false, Some("unused"), false).expect("not encrypted");
}

#[test]
fn missing_pypdf_message_and_exit_codes_match_upstream() {
    assert_eq!(EXIT_SUCCESS, 0);
    assert_eq!(EXIT_MISSING_DEPENDENCY, 2);
    assert_eq!(EXIT_ENCRYPTED_INPUT, 3);
    assert_eq!(
        MISSING_PYPDF_MESSAGE,
        "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
    );
}

#[test]
fn validation_rejects_empty_input_pages_and_output() {
    assert_eq!(
        validate_request("", "1-2", "out.pdf", 0, false, None).expect_err("needs input"),
        SplitRequestError::MissingInput
    );
    assert_eq!(
        validate_request("in.pdf", "", "out.pdf", 0, false, None).expect_err("needs pages"),
        SplitRequestError::MissingPages
    );
    assert_eq!(
        validate_request("in.pdf", "1-2", "", 0, false, None).expect_err("needs output"),
        SplitRequestError::MissingOutput
    );
    // test_compress shape: "1-2" with --compress keeps the request intact.
    let req = validate_request("report.pdf", "1-2", "out.pdf", 0, true, None).expect("valid");
    assert_eq!(req.pdf, "report.pdf");
    assert_eq!(req.pages_spec, "1-2");
    assert_eq!(req.output, "out.pdf");
    assert!(req.compress);
    assert_eq!(req.password, None);
    let indices = parse_pages(&req.pages_spec, 2).expect("in range");
    assert_eq!(indices, vec![0, 1]);
}

#[test]
fn result_json_shape_matches_upstream_print() {
    // test_merge_split_rotate asserts page_count 2; rotated echoes --rotate.
    let value = result_json("part.pdf", 2, 90);
    assert_eq!(value["output"], serde_json::json!("part.pdf"));
    assert_eq!(value["page_count"], serde_json::json!(2));
    assert_eq!(value["rotated"], serde_json::json!(90));
    let plain = result_json("out.pdf", 2, 0);
    assert_eq!(plain["rotated"], serde_json::json!(0));
}

#[test]
fn backend_seam_extracts_in_spec_order_with_rotate_and_compress() {
    #[derive(Debug)]
    struct StubSplit;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PdfSplitBackend for StubSplit {
        type Error = StubError;
        fn split_pages(
            &self,
            input: &str,
            indices: &[usize],
            _output: &str,
            rotate: i32,
            compress: bool,
        ) -> Result<usize, Self::Error> {
            assert_eq!(input, "merged.pdf");
            assert_eq!(indices, &[1, 2]);
            assert_eq!(rotate, 90);
            assert!(!compress);
            Ok(indices.len())
        }
    }
    let indices = parse_pages("2-3", 4).expect("in range");
    let pages = StubSplit
        .split_pages("merged.pdf", &indices, "part.pdf", 90, false)
        .expect("stub splits");
    assert_eq!(pages, 2);
}
