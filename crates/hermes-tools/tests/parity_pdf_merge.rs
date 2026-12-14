//! Parity oracles for `skills/productivity/pdf/scripts/pdf_merge.py` @ a6d60ed
//! (50 LOC). Upstream coverage is `test_merge_split_rotate` (merge two copies
//! with `--bookmarks` yields 4 pages) plus the two stderr/exit arms; the
//! contract here is the script itself: validation, exact messages, exit
//! codes, bookmark titles, page offsets, and the result JSON shape.

use hermes_tools::pdf_merge::{
    bookmark_title, encrypted_input_message, plan_merge, result_json, validate_request,
    EncryptedInput, MergeRequestError, PdfMergeBackend, SourcePages, EXIT_ENCRYPTED_INPUT,
    EXIT_MISSING_DEPENDENCY, EXIT_SUCCESS, MISSING_PYPDF_MESSAGE,
};

fn sources() -> Vec<SourcePages> {
    vec![
        SourcePages {
            path: "report.pdf".to_string(),
            pages: 2,
            encrypted: false,
        },
        SourcePages {
            path: "report.pdf".to_string(),
            pages: 2,
            encrypted: false,
        },
    ]
}

#[test]
fn merge_two_copies_yields_four_pages() {
    let plan = plan_merge(&sources(), false).expect("unencrypted");
    assert_eq!(plan.total_pages, 4);
    assert!(plan.bookmarks.is_empty());
}

#[test]
fn bookmarks_use_basename_without_extension_at_start_pages() {
    let plan = plan_merge(&sources(), true).expect("unencrypted");
    assert_eq!(plan.total_pages, 4);
    assert_eq!(plan.bookmarks.len(), 2);
    assert_eq!(plan.bookmarks[0].title, "report");
    assert_eq!(plan.bookmarks[0].start_page, 0);
    assert_eq!(plan.bookmarks[1].title, "report");
    assert_eq!(plan.bookmarks[1].start_page, 2);
}

#[test]
fn bookmark_title_strips_dirs_and_extension() {
    assert_eq!(bookmark_title("a/b/report.pdf"), "report");
    assert_eq!(bookmark_title("my.file.pdf"), "my.file");
    assert_eq!(bookmark_title("noext"), "noext");
    assert_eq!(bookmark_title(".pdf"), ".pdf");
    assert_eq!(bookmark_title("a/b/c.d/e"), "e");
}

#[test]
fn encrypted_input_fails_with_exit_3_and_exact_message() {
    let locked = vec![
        SourcePages {
            path: "ok.pdf".to_string(),
            pages: 1,
            encrypted: false,
        },
        SourcePages {
            path: "locked.pdf".to_string(),
            pages: 0,
            encrypted: true,
        },
    ];
    let err = plan_merge(&locked, true).expect_err("encrypted stops the merge");
    assert_eq!(
        err,
        EncryptedInput {
            path: "locked.pdf".to_string()
        }
    );
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.exit_code(), EXIT_ENCRYPTED_INPUT);
    assert_eq!(
        err.message(),
        "Error: locked.pdf is encrypted; decrypt it first with pdf_secure.py --decrypt"
    );
    assert_eq!(err.to_string(), encrypted_input_message("locked.pdf"));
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
fn validation_rejects_empty_inputs_and_output() {
    assert_eq!(
        validate_request(&[], "out.pdf", false).expect_err("needs inputs"),
        MergeRequestError::NoInputs
    );
    assert_eq!(
        validate_request(&["a.pdf".to_string()], "", false).expect_err("needs output"),
        MergeRequestError::MissingOutput
    );
    let req = validate_request(&["a.pdf".to_string(), "b.pdf".to_string()], "out.pdf", true)
        .expect("valid");
    assert_eq!(req.inputs.len(), 2);
    assert_eq!(req.output, "out.pdf");
    assert!(req.bookmarks);
}

#[test]
fn result_json_shape_matches_upstream_print() {
    let value = result_json("merged.pdf", 2, 4);
    assert_eq!(value["output"], serde_json::json!("merged.pdf"));
    assert_eq!(value["inputs"], serde_json::json!(2));
    assert_eq!(value["page_count"], serde_json::json!(4));
}

#[test]
fn backend_seam_merges_in_order_and_counts_pages() {
    #[derive(Debug)]
    struct StubMerge;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PdfMergeBackend for StubMerge {
        type Error = StubError;
        fn merge_pdfs(
            &self,
            inputs: &[String],
            _output: &str,
            _bookmarks: bool,
        ) -> Result<usize, Self::Error> {
            assert_eq!(inputs, &["a.pdf".to_string(), "b.pdf".to_string()]);
            Ok(inputs.len() * 2)
        }
    }
    let pages = StubMerge
        .merge_pdfs(&["a.pdf".to_string(), "b.pdf".to_string()], "out.pdf", true)
        .expect("stub merges");
    assert_eq!(pages, 4);
}
