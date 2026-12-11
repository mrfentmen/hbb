//! Parity oracles for `skills/productivity/pdf/scripts/extract_pymupdf.py`
//! @ a6d60ed (101 LOC). No dedicated upstream test file exists; the contract
//! here is the script itself: 0-indexed inclusive page specs with the Python
//! `int()` error shape, metadata > tables > images > markdown > text
//! precedence, the bare-`--images` const default, exact header / path /
//! summary lines, the metadata JSON shape, and the executor seam.

use hermes_tools::extract_pymupdf::{
    extracted_images_message, image_output_path, page_header, parse_pages_spec,
    render_tables, render_text_pages, resolve_images_dir, resolve_text_pages, select_mode,
    table_header, validate_request, DocumentMetadata, ExtractMode, FoundImage, PageTables,
    ParsePagesError, PymupdfBackend, RequestError, EXIT_RUNTIME_ERROR, EXIT_SUCCESS,
    EXIT_USAGE_ERROR, DEFAULT_IMAGES_DIR,
};

#[test]
fn no_flags_selects_text_over_all_pages() {
    assert_eq!(
        select_mode(false, false, false, false),
        ExtractMode::Text
    );
    let req = validate_request(Some("doc.pdf"), None, false, false, None, false).expect("valid");
    assert_eq!(req.path, "doc.pdf");
    assert_eq!(req.pages, None);
    assert_eq!(req.mode, ExtractMode::Text);
    assert_eq!(req.images_dir, None);
    assert_eq!(parse_pages_spec(None).expect("none means all"), None);
    assert_eq!(resolve_images_dir(None), None);
    assert_eq!(DEFAULT_IMAGES_DIR, "./images");
    assert_eq!(EXIT_SUCCESS, 0);
}

#[test]
fn mode_precedence_is_metadata_tables_images_markdown_text() {
    assert_eq!(
        select_mode(true, true, true, true),
        ExtractMode::Metadata
    );
    assert_eq!(select_mode(false, true, true, true), ExtractMode::Tables);
    assert_eq!(
        select_mode(false, false, true, true),
        ExtractMode::Images
    );
    assert_eq!(
        select_mode(false, false, false, true),
        ExtractMode::Markdown
    );
    let req = validate_request(
        Some("doc.pdf"),
        None,
        true,
        true,
        Some(Some("imgs")),
        true,
    )
    .expect("valid");
    assert_eq!(req.mode, ExtractMode::Metadata);
    assert_eq!(req.images_dir, None);
}

#[test]
fn images_flag_resolves_const_default_or_custom_dir() {
    assert_eq!(
        resolve_images_dir(Some(None)),
        Some("./images".to_string())
    );
    assert_eq!(
        resolve_images_dir(Some(Some("out/"))),
        Some("out/".to_string())
    );
    let bare = validate_request(Some("d.pdf"), None, false, false, Some(None), false)
        .expect("valid");
    assert_eq!(bare.mode, ExtractMode::Images);
    assert_eq!(bare.images_dir.as_deref(), Some("./images"));
    let custom = validate_request(
        Some("d.pdf"),
        None,
        false,
        false,
        Some(Some("out/")),
        false,
    )
    .expect("valid");
    assert_eq!(custom.images_dir.as_deref(), Some("out/"));
}

#[test]
fn missing_path_is_usage_error() {
    let err = validate_request(None, None, false, false, None, false).expect_err("path required");
    assert_eq!(err, RequestError::MissingPath);
    assert_eq!(err.to_string(), "path is required");
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.exit_code(), EXIT_USAGE_ERROR);
    let empty = validate_request(Some(""), None, false, false, None, false)
        .expect_err("empty path");
    assert_eq!(empty, RequestError::MissingPath);
}

#[test]
fn pages_spec_is_zero_indexed_and_inclusive() {
    assert_eq!(
        parse_pages_spec(Some("3")).expect("single").expect("pages"),
        vec![3]
    );
    assert_eq!(
        parse_pages_spec(Some("0-2"))
            .expect("range")
            .expect("pages"),
        vec![0, 1, 2]
    );
    assert_eq!(
        parse_pages_spec(Some("2-2"))
            .expect("degenerate")
            .expect("pages"),
        vec![2]
    );
    assert_eq!(
        parse_pages_spec(Some("4-0"))
            .expect("reversed")
            .expect("pages"),
        Vec::<i64>::new()
    );
    assert_eq!(parse_pages_spec(Some("")).expect("empty means all"), None);
}

#[test]
fn pages_bad_integer_matches_int_error_with_exit_one() {
    let err = parse_pages_spec(Some("x")).expect_err("must reject");
    assert_eq!(
        err,
        ParsePagesError::InvalidNumber {
            raw: "x".to_string()
        }
    );
    assert_eq!(
        err.to_string(),
        "invalid literal for int() with base 10: 'x'"
    );
    assert_eq!(err.exit_code(), 1);
    assert_eq!(err.exit_code(), EXIT_RUNTIME_ERROR);
    let req_err =
        validate_request(Some("d.pdf"), Some("1-x"), false, false, None, false)
            .expect_err("bad spec");
    assert_eq!(req_err.exit_code(), 1);
    assert!(matches!(req_err, RequestError::BadPages(_)));
    assert_eq!(
        req_err.to_string(),
        "invalid literal for int() with base 10: 'x'"
    );
    parse_pages_spec(Some("0-")).expect_err("open end must reject");
}

#[test]
fn text_pages_skip_out_of_range_and_map_negatives() {
    assert_eq!(
        resolve_text_pages(None, 3),
        vec![0, 1, 2]
    );
    assert_eq!(
        resolve_text_pages(Some(&[0, 9, -1, -6, 2]), 5),
        vec![0, 4, 2]
    );
    assert!(resolve_text_pages(Some(&[7, 8]), 5).is_empty());
}

#[test]
fn headers_paths_and_summary_match_upstream() {
    assert_eq!(page_header(1, 7), "\n--- Page 1/7 ---\n");
    assert_eq!(page_header(3, 3), "\n--- Page 3/3 ---\n");
    assert_eq!(table_header(2, 3), "\n--- Page 2, Table 3 ---\n");
    assert_eq!(image_output_path("out", 1, 2), "out/page1_img2.png");
    assert_eq!(
        image_output_path("./images", 2, 1),
        "./images/page2_img1.png"
    );
    assert_eq!(
        extracted_images_message("out/", 2),
        "Extracted 2 images to out//"
    );
    assert_eq!(
        extracted_images_message("./images", 0),
        "Extracted 0 images to ./images/"
    );
}

#[test]
fn metadata_json_shape_matches_upstream_dumps() {
    let meta = DocumentMetadata {
        pages: 4,
        title: "T".to_string(),
        author: "A".to_string(),
        subject: "S".to_string(),
        creator: "C".to_string(),
        producer: "P".to_string(),
        format: "PDF 1.7".to_string(),
    };
    let value = meta.metadata_json();
    assert_eq!(value["pages"], serde_json::json!(4));
    assert_eq!(value["title"], serde_json::json!("T"));
    assert_eq!(value["author"], serde_json::json!("A"));
    assert_eq!(value["subject"], serde_json::json!("S"));
    assert_eq!(value["creator"], serde_json::json!("C"));
    assert_eq!(value["producer"], serde_json::json!("P"));
    assert_eq!(value["format"], serde_json::json!("PDF 1.7"));
    let text = meta.metadata_json_string();
    assert!(text.contains("\"pages\": 4"));
    assert!(text.contains("\"title\": \"T\""));
}

#[test]
fn render_text_and_tables_join_headers_like_print() {
    let out = render_text_pages(
        &[
            (0, "hello".to_string()),
            (2, "world".to_string()),
        ],
        3,
    );
    assert_eq!(
        out,
        "\n--- Page 1/3 ---\n\nhello\n\n--- Page 3/3 ---\n\nworld\n"
    );
    let tables = vec![PageTables {
        page_index: 1,
        tables: vec!["| a |\n|---|\n| 1 |".to_string()],
    }];
    assert_eq!(
        render_tables(&tables),
        "\n--- Page 2, Table 1 ---\n\n| a |\n|---|\n| 1 |\n"
    );
    assert!(render_tables(&[]).is_empty());
}

#[test]
fn backend_seam_returns_mode_payloads() {
    #[derive(Debug)]
    struct StubPymupdf;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PymupdfBackend for StubPymupdf {
        type Error = StubError;
        fn text_pages(
            &self,
            path: &str,
            pages: Option<&[i64]>,
        ) -> Result<Vec<(usize, String)>, Self::Error> {
            assert_eq!(path, "doc.pdf");
            assert_eq!(pages, Some(&[0, 1][..]));
            Ok(vec![(0, "hello".to_string())])
        }
        fn markdown(&self, path: &str, pages: Option<&[i64]>) -> Result<String, Self::Error> {
            assert_eq!(path, "doc.pdf");
            assert!(pages.is_none());
            Ok("# Doc".to_string())
        }
        fn tables(&self, path: &str) -> Result<Vec<PageTables>, Self::Error> {
            assert_eq!(path, "doc.pdf");
            Ok(vec![PageTables {
                page_index: 0,
                tables: vec!["| a |".to_string()],
            }])
        }
        fn images(&self, path: &str) -> Result<Vec<FoundImage>, Self::Error> {
            assert_eq!(path, "doc.pdf");
            Ok(vec![FoundImage {
                page_index: 0,
                image_index: 0,
                data: vec![1, 2, 3],
            }])
        }
        fn metadata(&self, path: &str) -> Result<DocumentMetadata, Self::Error> {
            assert_eq!(path, "doc.pdf");
            Ok(DocumentMetadata {
                pages: 2,
                title: String::new(),
                author: String::new(),
                subject: String::new(),
                creator: String::new(),
                producer: String::new(),
                format: String::new(),
            })
        }
    }
    let backend = StubPymupdf;
    let req = validate_request(Some("doc.pdf"), Some("0-1"), false, false, None, false)
        .expect("valid");
    let pages = req.pages.as_deref();
    let texts = backend.text_pages(&req.path, pages).expect("stub text");
    assert_eq!(render_text_pages(&texts, 2), "\n--- Page 1/2 ---\n\nhello\n");
    assert_eq!(
        backend.markdown("doc.pdf", None).expect("stub md"),
        "# Doc"
    );
    let tables = backend.tables("doc.pdf").expect("stub tables");
    assert_eq!(tables.len(), 1);
    let images = backend.images("doc.pdf").expect("stub images");
    assert_eq!(
        image_output_path("./images", images[0].page_index + 1, images[0].image_index + 1),
        "./images/page1_img1.png"
    );
    let meta = backend.metadata("doc.pdf").expect("stub meta");
    assert_eq!(meta.pages, 2);
    assert_eq!(meta.metadata_json()["pages"], serde_json::json!(2));
}
