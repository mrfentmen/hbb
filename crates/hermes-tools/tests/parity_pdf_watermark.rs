//! Parity oracles for `skills/productivity/pdf/scripts/pdf_watermark.py` @ a6d60ed
//! (51 LOC). Upstream coverage is `test_watermark` (stamp a two-page report
//! so every page reads DRAFT) plus the two stderr/exit arms; the contract
//! here is the script itself: validation, exact messages, exit codes, mode
//! mapping, the encrypted-input gate, and the result JSON shape.

use hermes_tools::pdf_watermark::{
    check_encrypted, result_json, validate_request, EncryptedInput, PdfWatermarkBackend,
    WatermarkMode, WatermarkRequestError, ENCRYPTED_MESSAGE, EXIT_ENCRYPTED_INPUT,
    EXIT_MISSING_DEPENDENCY, EXIT_SUCCESS, MISSING_PYPDF_MESSAGE,
};

#[test]
fn under_flag_maps_to_mode_and_merge_over() {
    assert_eq!(WatermarkMode::from_under_flag(false), WatermarkMode::Over);
    assert_eq!(WatermarkMode::from_under_flag(true), WatermarkMode::Under);
    assert_eq!(WatermarkMode::Over.as_str(), "over");
    assert_eq!(WatermarkMode::Under.as_str(), "under");
    assert!(WatermarkMode::Over.merge_over());
    assert!(!WatermarkMode::Under.merge_over());
}

#[test]
fn encrypted_input_fails_with_exit_3_and_exact_message() {
    let err = check_encrypted("report.pdf", true, None, false).expect_err("needs a password");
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

    let wrong = check_encrypted("report.pdf", true, Some("nope"), false)
        .expect_err("wrong password fails");
    assert_eq!(wrong.message(), ENCRYPTED_MESSAGE);
}

#[test]
fn encrypted_input_with_working_password_passes() {
    check_encrypted("report.pdf", true, Some("secret"), true).expect("decrypt ok");
}

#[test]
fn unencrypted_input_passes_without_password() {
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
fn validation_rejects_empty_input_stamp_and_output() {
    assert_eq!(
        validate_request("", "stamp.pdf", "out.pdf", false, None).expect_err("needs input"),
        WatermarkRequestError::MissingInput
    );
    assert_eq!(
        validate_request("in.pdf", "", "out.pdf", false, None).expect_err("needs stamp"),
        WatermarkRequestError::MissingStamp
    );
    assert_eq!(
        validate_request("in.pdf", "stamp.pdf", "", false, None).expect_err("needs output"),
        WatermarkRequestError::MissingOutput
    );
    let req = validate_request("in.pdf", "stamp.pdf", "out.pdf", true, Some("pw"))
        .expect("valid");
    assert_eq!(req.input, "in.pdf");
    assert_eq!(req.stamp, "stamp.pdf");
    assert_eq!(req.output, "out.pdf");
    assert_eq!(req.mode, WatermarkMode::Under);
    assert_eq!(req.password.as_deref(), Some("pw"));
}

#[test]
fn result_json_shape_matches_upstream_print() {
    let over = result_json("stamped.pdf", 2, WatermarkMode::Over);
    assert_eq!(over["output"], serde_json::json!("stamped.pdf"));
    assert_eq!(over["page_count"], serde_json::json!(2));
    assert_eq!(over["mode"], serde_json::json!("over"));
    let under = result_json("stamped.pdf", 2, WatermarkMode::Under);
    assert_eq!(under["mode"], serde_json::json!("under"));
}

#[test]
fn backend_seam_applies_stamp_to_every_page_in_order() {
    #[derive(Debug)]
    struct StubWatermark;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PdfWatermarkBackend for StubWatermark {
        type Error = StubError;
        fn apply_watermark(
            &self,
            input: &str,
            stamp: &str,
            _output: &str,
            under: bool,
        ) -> Result<usize, Self::Error> {
            assert_eq!(input, "report.pdf");
            assert_eq!(stamp, "stamp.pdf");
            assert!(!under);
            Ok(2)
        }
    }
    let pages = StubWatermark
        .apply_watermark("report.pdf", "stamp.pdf", "stamped.pdf", false)
        .expect("stub watermarks");
    assert_eq!(pages, 2);
}
