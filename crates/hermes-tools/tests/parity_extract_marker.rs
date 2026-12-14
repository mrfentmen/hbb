//! Parity oracles for `skills/productivity/pdf/scripts/extract_marker.py`
//! @ a6d60ed (88 LOC). No dedicated upstream test file exists; the contract
//! here is the script itself: CLI validation, config selection, the JSON
//! result shape, image output paths, the save note, the exact disk-check
//! messages with exit codes, and the executor seam.

use hermes_tools::extract_marker::{
    check_disk_space, config_dict, plan_image_paths, result_json, saved_images_message,
    validate_request, ConvertRequestError, DiskCheck, MarkerBackend, OutputFormat,
    RenderedDocument, EXIT_DISK_SHORTAGE, EXIT_SUCCESS, EXIT_USAGE_ERROR, REQUIRED_FREE_GB,
};

#[test]
fn check_flag_needs_no_path() {
    assert!(validate_request(None, None, false, false, true)
        .expect("check short-circuits")
        .is_none());
}

#[test]
fn missing_path_without_check_is_usage_error() {
    let err = validate_request(None, None, false, false, false).expect_err("path required");
    assert_eq!(err, ConvertRequestError::MissingPath);
    assert_eq!(err.to_string(), "path is required unless --check is given");
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.exit_code(), EXIT_USAGE_ERROR);
    let empty = validate_request(Some(""), None, false, false, false).expect_err("empty path");
    assert_eq!(empty, ConvertRequestError::MissingPath);
}

#[test]
fn request_carries_format_and_llm_flags() {
    let md = validate_request(Some("doc.pdf"), None, false, false, false)
        .expect("valid")
        .expect("request");
    assert_eq!(md.path, "doc.pdf");
    assert_eq!(md.output_dir, None);
    assert_eq!(md.output_format, OutputFormat::Markdown);
    assert!(!md.use_llm);
    let js = validate_request(Some("deck.pptx"), Some("./out"), true, true, false)
        .expect("valid")
        .expect("request");
    assert_eq!(js.output_format, OutputFormat::Json);
    assert_eq!(js.output_dir.as_deref(), Some("./out"));
    assert!(js.use_llm);
    assert_eq!(OutputFormat::from_json_flag(true), OutputFormat::Json);
    assert_eq!(OutputFormat::from_json_flag(false), OutputFormat::Markdown);
}

#[test]
fn config_dict_sets_use_llm_only_when_flagged() {
    assert_eq!(config_dict(false), serde_json::json!({}));
    assert_eq!(config_dict(true), serde_json::json!({ "use_llm": true }));
}

#[test]
fn result_json_shape_matches_upstream_print() {
    let meta = serde_json::json!({ "pages": 3 });
    let value = result_json("# Title", &meta);
    assert_eq!(value["markdown"], serde_json::json!("# Title"));
    assert_eq!(value["metadata"], meta);
}

#[test]
fn image_paths_join_output_dir_and_note_matches_stderr() {
    let names = vec!["img_0.png".to_string(), "img_1.png".to_string()];
    assert_eq!(
        plan_image_paths("./output", &names),
        vec!["./output/img_0.png".to_string(), "./output/img_1.png".to_string()]
    );
    assert!(plan_image_paths("./output", &[]).is_empty());
    assert_eq!(
        saved_images_message("./output", 2),
        "Saved 2 image(s) to ./output/"
    );
}

#[test]
fn disk_check_refuses_under_5gb_with_exact_lines() {
    assert_eq!(REQUIRED_FREE_GB, 5.0);
    let short = check_disk_space(4.9);
    assert_eq!(short.exit_code(), 1);
    assert_eq!(short.exit_code(), EXIT_DISK_SHORTAGE);
    match &short {
        DiskCheck::Shortage { lines } => {
            assert_eq!(
                lines[0],
                "⚠️  Only 4.9GB free. marker-pdf needs ~5GB for PyTorch + models."
            );
            assert_eq!(
                lines[1],
                "Use pymupdf instead (scripts/extract_pymupdf.py) or free up disk space."
            );
        }
        DiskCheck::Ok { .. } => panic!("4.9GB must be a shortage"),
    }
}

#[test]
fn disk_check_passes_at_exactly_5gb() {
    let ok = check_disk_space(5.0);
    assert_eq!(ok.exit_code(), 0);
    assert_eq!(ok.exit_code(), EXIT_SUCCESS);
    match &ok {
        DiskCheck::Ok { message } => {
            assert_eq!(message, "✓ 5.0GB free — sufficient for marker-pdf");
        }
        DiskCheck::Shortage { .. } => panic!("exactly 5.0GB passes upstream `< 5`"),
    }
}

#[test]
fn backend_seam_returns_rendered_document() {
    #[derive(Debug)]
    struct StubMarker;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl MarkerBackend for StubMarker {
        type Error = StubError;
        fn convert(
            &self,
            request: &hermes_tools::extract_marker::ConvertRequest,
        ) -> Result<RenderedDocument, Self::Error> {
            assert_eq!(request.path, "doc.pdf");
            assert!(request.use_llm);
            Ok(RenderedDocument {
                markdown: "# Doc".to_string(),
                metadata: serde_json::json!({}),
                images: vec![("img_0.png".to_string(), vec![1, 2, 3])],
            })
        }
    }
    let request = validate_request(Some("doc.pdf"), Some("./out"), false, true, false)
        .expect("valid")
        .expect("request");
    let rendered = StubMarker.convert(&request).expect("stub converts");
    assert_eq!(rendered.markdown, "# Doc");
    assert_eq!(rendered.images.len(), 1);
    let value = result_json(&rendered.markdown, &rendered.metadata);
    assert_eq!(value["markdown"], serde_json::json!("# Doc"));
    let paths = plan_image_paths(
        "./out",
        &rendered
            .images
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
    );
    assert_eq!(paths, vec!["./out/img_0.png".to_string()]);
}
