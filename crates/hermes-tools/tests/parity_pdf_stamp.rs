//! Parity tests for skills/productivity/pdf/scripts/pdf_stamp.py @ a6d60ed (143 LOC).
//!
//! Mirrors the stamping third of upstream
//! skills/productivity/pdf/tests/test_pdf_skill.py (`test_stamp_text`,
//! `test_stamp_text_rotated_opacity`, `test_stamp_image`) plus the error
//! contract (`--pages` out of range → exit 4, encrypted → exit 3, missing
//! `pypdf`/`reportlab` → exit 2). Live PDF byte execution needs pypdf +
//! reportlab + PIL with fixture PDFs, so byte merge/write is deferred to CI:
//! these tests pin the pure layer (page selection, color, image aspect,
//! overlay spec, cache plan, result JSON, messages, exit codes) exactly.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::pdf_stamp::{
    build_overlay_spec, parse_hex_color, parse_pages, plan_overlay_sizes, resolve_image_draw_size,
    result_json, OverlayContent, StampError, StampKind, StampRequest, DEFAULT_COLOR,
    DEFAULT_FONT, DEFAULT_FONT_SIZE, DEFAULT_OPACITY, DEFAULT_PAGES_SPEC, DEFAULT_ROTATION,
    ENCRYPTED_MESSAGE, EXIT_BAD_PAGES, EXIT_ENCRYPTED, EXIT_MISSING_DEPENDENCY,
    MISSING_DEPENDENCY_MESSAGE,
};

fn text_req() -> StampRequest {
    let mut req = StampRequest::new("in.pdf", "out.pdf", 150.0, 500.0);
    req.text = Some("STAMPMARK77".to_string());
    req.font_size = 30.0;
    req.color = "#cc0000".to_string();
    req.pages_spec = "1".to_string();
    req
}

#[test]
fn defaults_mirror_argparse() {
    let req = StampRequest::new("in.pdf", "out.pdf", 1.0, 2.0);
    assert_eq!(req.pages_spec, DEFAULT_PAGES_SPEC);
    assert_eq!(req.pages_spec, "1-");
    assert_eq!(req.font, DEFAULT_FONT);
    assert_eq!(req.font, "Helvetica");
    assert_eq!(req.font_size, DEFAULT_FONT_SIZE);
    assert_eq!(req.font_size, 24.0);
    assert_eq!(req.color, DEFAULT_COLOR);
    assert_eq!(req.color, "#000000");
    assert_eq!(req.rotation, DEFAULT_ROTATION);
    assert_eq!(req.rotation, 0.0);
    assert_eq!(req.opacity, DEFAULT_OPACITY);
    assert_eq!(req.opacity, 1.0);
    assert_eq!(req.width, None);
    assert_eq!(req.height, None);
    assert!(!req.under);
    assert_eq!(req.password, None);
}

#[test]
fn kind_requires_exactly_one_of_text_or_image() {
    let mut both = text_req();
    both.image = Some("sig.png".to_string());
    assert!(both.kind().is_err());

    let neither = StampRequest::new("in.pdf", "out.pdf", 0.0, 0.0);
    assert!(neither.kind().is_err());

    assert_eq!(text_req().kind().unwrap(), StampKind::Text);
    let mut img = StampRequest::new("in.pdf", "out.pdf", 400.0, 60.0);
    img.image = Some("sig.png".to_string());
    img.width = Some(100.0);
    assert_eq!(img.kind().unwrap(), StampKind::Image);
    assert_eq!(StampKind::Text.to_string(), "text");
    assert_eq!(StampKind::Image.to_string(), "image");
}

#[test]
fn parse_pages_defaults_to_all() {
    assert_eq!(parse_pages("1-", 2).unwrap(), vec![1, 2]);
    assert_eq!(parse_pages("-", 3).unwrap(), vec![1, 2, 3]);
    assert_eq!(parse_pages("3-", 3).unwrap(), vec![3]);
    assert_eq!(parse_pages("-2", 3).unwrap(), vec![1, 2]);
    assert_eq!(parse_pages("1-3,5", 5).unwrap(), vec![1, 2, 3, 5]);
    assert_eq!(parse_pages(" 1 , 2-3 ", 3).unwrap(), vec![1, 2, 3]);
    assert_eq!(parse_pages("", 2).unwrap(), Vec::<usize>::new());
    assert_eq!(parse_pages("1,,2", 2).unwrap(), vec![1, 2]);
}

#[test]
fn stamp_text_selects_only_page_one() {
    // Upstream test_stamp_text: --pages 1 on a 2-page report.
    let stamped = parse_pages("1", 2).unwrap();
    assert_eq!(stamped, vec![1]);
    let req = text_req();
    assert_eq!(req.kind().unwrap(), StampKind::Text);
    let out = result_json("stamp_text.pdf", &stamped, StampKind::Text);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["output"], "stamp_text.pdf");
    assert_eq!(v["stamped_pages"], serde_json::json!([1]));
    assert_eq!(v["kind"], "text");
}

#[test]
fn stamp_text_rotated_opacity_spec() {
    // Upstream test_stamp_text_rotated_opacity: DRAFT 60pt, rot 45, op 0.3.
    let mut req = StampRequest::new("report.pdf", "stamp_rot.pdf", 150.0, 400.0);
    req.text = Some("DRAFT".to_string());
    req.font_size = 60.0;
    req.rotation = 45.0;
    req.opacity = 0.3;
    let spec = build_overlay_spec(&req, 595.0, 842.0, None).unwrap();
    assert_eq!(spec.x, 150.0);
    assert_eq!(spec.y, 400.0);
    assert_eq!(spec.rotation, 45.0);
    assert_eq!(spec.opacity, 0.3);
    assert_eq!(spec.page_width, 595.0);
    assert_eq!(spec.page_height, 842.0);
    match spec.content {
        OverlayContent::Text {
            text,
            font,
            font_size,
            color,
        } => {
            assert_eq!(text, "DRAFT");
            assert_eq!(font, "Helvetica");
            assert_eq!(font_size, 60.0);
            assert_eq!(color, (0, 0, 0));
        }
        other => panic!("expected text overlay, got {other:?}"),
    }
    // Default stamp covers every page (upstream omits --pages).
    assert_eq!(parse_pages("1-", 2).unwrap(), vec![1, 2]);
}

#[test]
fn stamp_image_width_only_preserves_aspect_and_hits_page_two() {
    // Upstream test_stamp_image: 120x80 PNG at width 100 on page 2.
    let (w, h) = resolve_image_draw_size(Some(100.0), None, Some((120.0, 80.0)));
    assert_eq!(w, Some(100.0));
    let h = h.expect("aspect height");
    assert!((h - 66.666_666_666_666_67).abs() < 1e-9);

    let mut req = StampRequest::new("report.pdf", "stamp_img.pdf", 400.0, 60.0);
    req.image = Some("sample.png".to_string());
    req.width = Some(100.0);
    req.pages_spec = "2".to_string();
    let stamped = parse_pages(&req.pages_spec, 2).unwrap();
    assert_eq!(stamped, vec![2]);
    let spec = build_overlay_spec(&req, 595.0, 842.0, Some((120.0, 80.0))).unwrap();
    match spec.content {
        OverlayContent::Image { path, width, height } => {
            assert_eq!(path, "sample.png");
            assert_eq!(width, Some(100.0));
            let height = height.expect("aspect height");
            assert!((height - 66.666_666_666_666_67).abs() < 1e-9);
        }
        other => panic!("expected image overlay, got {other:?}"),
    }
    // Only page 2 stamped: page 1 keeps its XObjects, page 2 gains one.
    assert!(!stamped.contains(&1));
    assert!(stamped.contains(&2));
}

#[test]
fn image_explicit_size_wins_over_aspect() {
    let (w, h) = resolve_image_draw_size(Some(100.0), Some(50.0), Some((120.0, 80.0)));
    assert_eq!((w, h), (Some(100.0), Some(50.0)));
    let (w, h) = resolve_image_draw_size(None, None, Some((120.0, 80.0)));
    assert_eq!((w, h), (None, None));
    // No natural size (no PIL): height stays unset instead of guessing.
    let (w, h) = resolve_image_draw_size(Some(100.0), None, None);
    assert_eq!((w, h), (Some(100.0), None));
}

#[test]
fn hex_color_parses_skill_shapes() {
    assert_eq!(parse_hex_color("#cc0000").unwrap(), (204, 0, 0));
    assert_eq!(parse_hex_color("#000000").unwrap(), (0, 0, 0));
    assert_eq!(parse_hex_color("#FFFFFF").unwrap(), (255, 255, 255));
    assert!(parse_hex_color("cc0000").is_err());
    assert!(parse_hex_color("#xyz").is_err());
    assert!(parse_hex_color("#cc00").is_err());
}

#[test]
fn text_overlay_carries_font_color_size() {
    let req = text_req();
    let spec = build_overlay_spec(&req, 612.0, 792.0, None).unwrap();
    assert_eq!((spec.page_width, spec.page_height), (612.0, 792.0));
    match spec.content {
        OverlayContent::Text { text, font, font_size, color } => {
            assert_eq!(text, "STAMPMARK77");
            assert_eq!(font, "Helvetica");
            assert_eq!(font_size, 30.0);
            assert_eq!(color, (204, 0, 0));
        }
        other => panic!("expected text overlay, got {other:?}"),
    }
}

#[test]
fn overlay_cache_plans_one_overlay_per_distinct_size() {
    let sizes = vec![(612.0, 792.0), (612.0, 792.0), (595.0, 842.0)];
    assert_eq!(
        plan_overlay_sizes(&sizes, &[1, 2, 3]),
        vec![(612.0, 792.0), (595.0, 842.0)]
    );
    assert_eq!(plan_overlay_sizes(&sizes, &[1]), vec![(612.0, 792.0)]);
    assert_eq!(plan_overlay_sizes(&sizes, &[3]), vec![(595.0, 842.0)]);
    assert!(plan_overlay_sizes(&sizes, &[]).is_empty());
}

#[test]
fn result_json_shape_matches_upstream_dumps() {
    let out = result_json("out.pdf", &[1, 2], StampKind::Image);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["output"], "out.pdf");
    assert_eq!(v["stamped_pages"], serde_json::json!([1, 2]));
    assert_eq!(v["kind"], "image");
    // Non-ASCII survives raw (upstream ensure_ascii=False).
    let out = result_json("файл.pdf", &[1], StampKind::Text);
    assert!(out.contains("файл.pdf"));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["output"], "файл.pdf");
}

#[test]
fn pages_out_of_range_reports_sorted_offenders_with_exit_4() {
    let err = parse_pages("9", 2).unwrap_err();
    assert_eq!(
        err,
        StampError::BadPages("pages out of range 1-2: [9]".to_string())
    );
    assert_eq!(err.to_string(), "Error: pages out of range 1-2: [9]");
    assert_eq!(err.exit_code(), EXIT_BAD_PAGES);
    assert_eq!(err.exit_code(), 4);

    let err = parse_pages("2-3,9", 2).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: pages out of range 1-2: [3, 9]"
    );
}

#[test]
fn bad_int_literal_maps_to_exit_4() {
    let err = parse_pages("foo", 2).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Error: invalid literal for int() with base 10: 'foo'"
    );
    assert_eq!(err.exit_code(), 4);
}

#[test]
fn encrypted_and_missing_dependency_messages_match_upstream() {
    assert_eq!(
        StampError::Encrypted.to_string(),
        ENCRYPTED_MESSAGE
    );
    assert_eq!(
        StampError::Encrypted.to_string(),
        "Error: input is encrypted; pass --password"
    );
    assert_eq!(StampError::Encrypted.exit_code(), EXIT_ENCRYPTED);
    assert_eq!(StampError::Encrypted.exit_code(), 3);

    assert_eq!(
        StampError::MissingDependency.to_string(),
        MISSING_DEPENDENCY_MESSAGE
    );
    assert_eq!(
        StampError::MissingDependency.to_string(),
        "Missing dependency: 'pypdf reportlab' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
    );
    assert_eq!(StampError::MissingDependency.exit_code(), EXIT_MISSING_DEPENDENCY);
    assert_eq!(StampError::MissingDependency.exit_code(), 2);
}

#[test]
fn invalid_color_is_a_clean_error_not_a_traceback() {
    let mut req = text_req();
    req.color = "red".to_string();
    let err = req.validate().unwrap_err();
    assert!(err.to_string().contains("invalid color"));
    assert_eq!(err.exit_code(), 1);
}
