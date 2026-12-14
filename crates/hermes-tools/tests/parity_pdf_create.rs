//! Parity oracles for `skills/productivity/pdf/scripts/pdf_create.py` @ a6d60ed
//! (130 LOC). Upstream coverage is `test_create_and_meta` /
//! `test_extract_text` / `test_extract_tables` (a 7-element report spec with
//! title, author, headings, paragraph marker, header table, image, and
//! pagebreak yields a 2-page PDF with `Page 1` footers); the contract here is
//! the script itself: page-size and level normalization, element planning,
//! skip/warning arms, image sizing, exit codes, messages, and result JSON.

use hermes_tools::pdf_create::{
    footer_position, is_truthy_json, page_dimensions, page_number_text, page_numbers_enabled,
    parse_heading_level, parse_image_dim, plan_build, python_repr, repeat_header_rows,
    resolve_image_size, resolve_page_size, result_json, unknown_type_warning, validate_request,
    BuildPlan, CreateRequestError, PageSize, PdfCreateBackend, PlannedElement, SpecError,
    EXIT_MISSING_DEPENDENCY, EXIT_SUCCESS, MISSING_REPORTLAB_MESSAGE,
};
use serde_json::json;

fn report_spec() -> serde_json::Value {
    json!({
        "title": "Quarterly Example Report",
        "author": "example-author",
        "elements": [
            {"type": "heading", "text": "Quarterly Example Report", "level": 1},
            {"type": "paragraph", "text": "UNIQUEMARK42 introduction paragraph."},
            {"type": "table", "rows": [["Region", "Units"], ["North", "1250"]], "header": true},
            {"type": "image", "path": "sample.png", "width": 200},
            {"type": "pagebreak"},
            {"type": "heading", "text": "Appendix", "level": 2},
            {"type": "paragraph", "text": "Second page content."},
        ],
    })
}

#[test]
fn report_spec_plans_every_element_in_order() {
    let plan = plan_build(&report_spec()).expect("report spec plans");
    assert_eq!(plan.title, "Quarterly Example Report");
    assert_eq!(plan.author, "example-author");
    assert_eq!(plan.page_size, PageSize::A4);
    assert!(plan.page_numbers);
    assert_eq!(plan.element_count, 7);
    assert!(plan.warnings.is_empty());
    assert_eq!(plan.elements.len(), 7);
    assert_eq!(
        plan.elements[0],
        PlannedElement::Heading { level: 1, text: "Quarterly Example Report".to_string() },
    );
    let paragraph_text = match &plan.elements[1] {
        PlannedElement::Paragraph { text } => text.clone(),
        other => panic!("expected paragraph, got {other:?}"),
    };
    assert!(paragraph_text.contains("UNIQUEMARK42"));
    let (table_rows, table_header) = match &plan.elements[2] {
        PlannedElement::Table { rows, header } => (rows.len(), *header),
        other => panic!("expected table, got {other:?}"),
    };
    assert_eq!(table_rows, 2);
    assert!(table_header);
    assert_eq!(
        plan.elements[3],
        PlannedElement::Image { path: "sample.png".to_string(), width: Some(200.0), height: None },
    );
    assert_eq!(plan.elements[4], PlannedElement::PageBreak);
    assert_eq!(
        plan.elements[5],
        PlannedElement::Heading { level: 2, text: "Appendix".to_string() },
    );
    assert!(matches!(&plan.elements[6], PlannedElement::Paragraph { .. }));
}

#[test]
fn page_size_letter_is_case_insensitive_and_a4_is_default() {
    assert_eq!(resolve_page_size(None), PageSize::A4);
    assert_eq!(resolve_page_size(Some(&json!("letter"))), PageSize::Letter);
    assert_eq!(resolve_page_size(Some(&json!("Letter"))), PageSize::Letter);
    assert_eq!(resolve_page_size(Some(&json!(" LETTER "))), PageSize::Letter);
    assert_eq!(resolve_page_size(Some(&json!("A4"))), PageSize::A4);
    assert_eq!(resolve_page_size(Some(&json!("a3"))), PageSize::A4);
    let (w, h) = page_dimensions(PageSize::Letter);
    assert_eq!((w, h), (612.0, 792.0));
    let (w, h) = page_dimensions(PageSize::A4);
    assert!((w - 595.2755905511812).abs() < 1e-9);
    assert!((h - 841.8897637795276).abs() < 1e-9);
    let (x, y) = footer_position(PageSize::Letter);
    assert_eq!((x, y), (306.0, 36.0));
    assert_eq!(page_number_text(1), "Page 1");
    assert_eq!(page_number_text(12), "Page 12");
}

#[test]
fn page_numbers_default_true_and_header_defaults_repeat() {
    assert!(page_numbers_enabled(&json!({})));
    assert!(page_numbers_enabled(&json!({"page_numbers": true})));
    assert!(!page_numbers_enabled(&json!({"page_numbers": false})));
    assert_eq!(repeat_header_rows(None), 1);
    assert_eq!(repeat_header_rows(Some(&json!(true))), 1);
    assert_eq!(repeat_header_rows(Some(&json!(false))), 0);
    assert!(is_truthy_json(None, true));
    assert!(!is_truthy_json(Some(&json!(0)), true));
}

#[test]
fn heading_levels_clamp_to_one_through_three() {
    assert_eq!(parse_heading_level(None, 0).expect("default"), 1);
    assert_eq!(parse_heading_level(Some(&json!(1)), 0).expect("one"), 1);
    assert_eq!(parse_heading_level(Some(&json!(3)), 0).expect("three"), 3);
    assert_eq!(parse_heading_level(Some(&json!(0)), 0).expect("clamp low"), 1);
    assert_eq!(parse_heading_level(Some(&json!(9)), 0).expect("clamp high"), 3);
    assert_eq!(parse_heading_level(Some(&json!(-2)), 0).expect("clamp negative"), 1);
    assert_eq!(parse_heading_level(Some(&json!("2")), 0).expect("numeric string"), 2);
    assert_eq!(parse_heading_level(Some(&json!(2.9)), 0).expect("float truncates"), 2);
    assert_eq!(
        parse_heading_level(Some(&json!("oops")), 0).expect_err("invalid errors"),
        SpecError::InvalidHeadingLevel(0)
    );
    assert_eq!(
        parse_heading_level(Some(&json!([1])), 4).expect_err("array errors"),
        SpecError::InvalidHeadingLevel(4)
    );
}

#[test]
fn empty_table_rows_skip_but_still_count() {
    let spec = json!({
        "elements": [
            {"type": "table", "rows": []},
            {"type": "paragraph", "text": "kept"},
        ],
    });
    let plan = plan_build(&spec).expect("empty table skips");
    assert_eq!(plan.element_count, 2);
    assert_eq!(plan.elements.len(), 1);
    assert!(matches!(&plan.elements[0], PlannedElement::Paragraph { .. }));
}

#[test]
fn unknown_types_warn_with_repr_and_skip() {
    assert_eq!(unknown_type_warning(Some(&json!("heading"))), None);
    assert_eq!(
        unknown_type_warning(Some(&json!("mystery"))),
        Some("Warning: unknown element type 'mystery', skipped".to_string())
    );
    assert_eq!(
        unknown_type_warning(None),
        Some("Warning: unknown element type None, skipped".to_string())
    );
    assert_eq!(python_repr(&json!(true)), "True");
    assert_eq!(python_repr(&json!(null)), "None");
    let spec = json!({
        "elements": [
            {"type": "mystery"},
            {"type": "paragraph", "text": "kept"},
        ],
    });
    let plan = plan_build(&spec).expect("unknown skips");
    assert_eq!(plan.element_count, 2);
    assert_eq!(plan.elements.len(), 1);
    assert_eq!(plan.warnings, vec!["Warning: unknown element type None, skipped".to_string()]);
}

#[test]
fn image_width_only_scales_height_by_aspect() {
    let (width, height) = resolve_image_size(Some(200.0), None, Some((120.0, 80.0)));
    assert_eq!(width, Some(200.0));
    let scaled = height.expect("aspect height");
    assert!((scaled - 200.0 * 80.0 / 120.0).abs() < 1e-9);
    assert_eq!(
        resolve_image_size(Some(200.0), Some(50.0), Some((120.0, 80.0))),
        (Some(200.0), Some(50.0))
    );
    assert_eq!(resolve_image_size(Some(200.0), None, None), (Some(200.0), None));
    assert_eq!(resolve_image_size(Some(200.0), None, Some((0.0, 0.0))), (Some(200.0), None));
    assert_eq!(parse_image_dim(None, 0).expect("missing"), None);
    assert_eq!(parse_image_dim(Some(&json!(0)), 0).expect("zero is falsy"), None);
    assert_eq!(parse_image_dim(Some(&json!(200)), 0).expect("numeric"), Some(200.0));
    assert_eq!(
        parse_image_dim(Some(&json!("oops")), 3).expect_err("invalid errors"),
        SpecError::InvalidImageSize(3)
    );
}

#[test]
fn malformed_specs_fail_typed() {
    assert_eq!(plan_build(&json!([1])).expect_err("needs object"), SpecError::NotAnObject);
    assert_eq!(
        plan_build(&json!({"elements": {}})).expect_err("needs array"),
        SpecError::ElementsNotArray
    );
    assert_eq!(
        plan_build(&json!({"elements": ["x"]})).expect_err("needs objects"),
        SpecError::ElementNotObject(0)
    );
    assert_eq!(
        plan_build(&json!({"elements": [{"type": "image"}]})).expect_err("needs path"),
        SpecError::MissingImagePath(0)
    );
    assert_eq!(
        plan_build(&json!({"elements": [{"type": "table", "rows": "x"}]})).expect_err("needs rows"),
        SpecError::InvalidTableRows(0)
    );
}

#[test]
fn missing_reportlab_message_and_exit_codes_match_upstream() {
    assert_eq!(EXIT_SUCCESS, 0);
    assert_eq!(EXIT_MISSING_DEPENDENCY, 2);
    assert_eq!(
        MISSING_REPORTLAB_MESSAGE,
        "Missing dependency: 'reportlab' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
    );
}

#[test]
fn validation_rejects_empty_spec_and_output() {
    assert_eq!(
        validate_request("", "out.pdf").expect_err("needs spec"),
        CreateRequestError::MissingSpec
    );
    assert_eq!(
        validate_request("spec.json", "").expect_err("needs output"),
        CreateRequestError::MissingOutput
    );
    let req = validate_request("spec.json", "out.pdf").expect("valid");
    assert_eq!(req.spec, "spec.json");
    assert_eq!(req.output, "out.pdf");
}

#[test]
fn result_json_shape_matches_upstream_print() {
    let value = result_json("report.pdf", 7);
    assert_eq!(value["output"], json!("report.pdf"));
    assert_eq!(value["elements"], json!(7));
}

#[test]
fn backend_seam_builds_planned_story() {
    #[derive(Debug)]
    struct StubCreate;
    #[derive(Debug)]
    struct StubError;
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("stub")
        }
    }
    impl std::error::Error for StubError {}
    impl PdfCreateBackend for StubCreate {
        type Error = StubError;
        fn build_pdf(&self, plan: &BuildPlan, output: &str) -> Result<(), Self::Error> {
            assert_eq!(output, "report.pdf");
            assert_eq!(plan.element_count, 7);
            assert_eq!(plan.elements.len(), 7);
            assert_eq!(plan.page_size, PageSize::A4);
            Ok(())
        }
    }
    let plan = plan_build(&report_spec()).expect("report spec plans");
    StubCreate.build_pdf(&plan, "report.pdf").expect("stub builds");
}
