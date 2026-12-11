//! Parity oracles for `skills/productivity/pdf/scripts/pdf_meta.py` @ a6d60ed.
//!
//! Upstream oracle: `skills/productivity/pdf/tests/test_pdf_skill.py`
//! (`test_meta_set_and_clear`, `test_attachments_roundtrip`). pypdf IO stays
//! behind the `PdfAttachmentStore` seam; these tests pin the pure planning
//! (mode gating, DocInfo map, names, result shapes, exit codes) plus a real
//! `mkdir -p` + write extraction roundtrip through a test-only store.

use std::path::{Path, PathBuf};

use hermes_tools::pdf_meta::{
    attach_result_json, attachment_target, clear_result_json, extract_attachments_to_dir,
    extract_result_json, list_result_json, plan_extraction_targets, resolve_attach_file_name,
    sanitize_attachment_name, set_result_json, MetaFields, PdfAttachmentStore, PdfMetaError,
    PdfMetaMode,
};

/// Test-only store: real bytes in memory, no PDF library.
struct MapStore {
    entries: Vec<(String, Vec<u8>)>,
}

impl PdfAttachmentStore for MapStore {
    fn attachment_names(&self) -> Vec<String> {
        self.entries.iter().map(|(n, _)| n.clone()).collect()
    }

    fn attachment_data(&self, name: &str) -> Option<Vec<u8>> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, d)| d.clone())
    }
}

#[test]
fn set_meta_entries_capitalize_and_skip_unset() {
    // test_pdf_skill.py:418-425 sets all four fields.
    let fields = MetaFields {
        title: Some("Retitled Example".to_string()),
        author: Some("example-author".to_string()),
        subject: Some("Testing".to_string()),
        keywords: Some("alpha, beta".to_string()),
    };
    let entries = fields.entries();
    assert_eq!(
        entries,
        vec![
            ("/Title".to_string(), "Retitled Example".to_string()),
            ("/Author".to_string(), "example-author".to_string()),
            ("/Subject".to_string(), "Testing".to_string()),
            ("/Keywords".to_string(), "alpha, beta".to_string()),
        ]
    );
    let partial = MetaFields {
        title: Some("T".to_string()),
        ..Default::default()
    };
    assert_eq!(partial.entries(), vec![("/Title".to_string(), "T".to_string())]);
}

#[test]
fn set_meta_with_no_fields_is_usage_exit_4() {
    let err = MetaFields::default().require_non_empty().expect_err("empty set-meta");
    assert_eq!(err.exit_code(), 4);
    assert!(err.to_string().contains("--set-meta needs at least one of"));
    MetaFields {
        title: Some("T".to_string()),
        ..Default::default()
    }
    .require_non_empty()
    .expect("one field suffices");
}

#[test]
fn write_modes_require_output_read_modes_do_not() {
    for mode in [
        PdfMetaMode::SetMeta,
        PdfMetaMode::ClearMeta,
        PdfMetaMode::Attach {
            file: PathBuf::from("payload.txt"),
        },
    ] {
        assert!(mode.requires_output());
        let err = mode.validate_output(None).expect_err("output required");
        assert_eq!(err.exit_code(), 4);
        assert!(err.to_string().contains("-o/--output is required"));
        mode.validate_output(Some("out.pdf")).expect("output given");
    }
    for mode in [
        PdfMetaMode::ListAttachments,
        PdfMetaMode::ExtractAttachments {
            dir: PathBuf::from("ext"),
        },
    ] {
        assert!(!mode.requires_output());
        mode.validate_output(None).expect("read modes need no output");
    }
}

#[test]
fn sanitize_matches_basename_or_fallback() {
    assert_eq!(sanitize_attachment_name("payload.txt"), "payload.txt");
    assert_eq!(sanitize_attachment_name("a/b/payload.txt"), "payload.txt");
    assert_eq!(sanitize_attachment_name(""), "attachment.bin");
    assert_eq!(sanitize_attachment_name("somedir/"), "attachment.bin");
}

#[test]
fn attach_name_is_final_path_component() {
    assert_eq!(resolve_attach_file_name(Path::new("/tmp/work/payload.txt")), "payload.txt");
    assert_eq!(resolve_attach_file_name(Path::new("payload.txt")), "payload.txt");
}

#[test]
fn list_result_shape_matches_upstream() {
    // test_pdf_skill.py:439-441: one attachment named payload.txt.
    let names = vec!["payload.txt".to_string()];
    let value = list_result_json(&names);
    assert_eq!(value["attachment_count"], 1);
    assert_eq!(value["attachments"], serde_json::json!(["payload.txt"]));
    let empty = list_result_json(&[]);
    assert_eq!(empty["attachment_count"], 0);
}

#[test]
fn extraction_targets_sanitize_and_join() {
    let store = MapStore {
        entries: vec![("a/b/payload.txt".to_string(), b"x".to_vec())],
    };
    let dir = Path::new("/tmp/ext-dir");
    let targets = plan_extraction_targets(&store, dir);
    assert_eq!(targets, vec![PathBuf::from("/tmp/ext-dir/payload.txt")]);
    assert_eq!(attachment_target(dir, ""), dir.join("attachment.bin"));
}

#[test]
fn extract_writes_real_files_and_reports_paths() {
    // test_pdf_skill.py:443-448: extracted payload keeps its unique bytes.
    let dir = tempfile::tempdir().expect("tempdir");
    let store = MapStore {
        entries: vec![("payload.txt".to_string(), b"attachment payload UNIQUEATTACH99\n".to_vec())],
    };
    let written = extract_attachments_to_dir(&store, dir.path()).expect("extract writes");
    assert_eq!(written.len(), 1);
    let body = std::fs::read_to_string(&written[0]).expect("read back");
    assert!(body.contains("UNIQUEATTACH99"));
    let value = extract_result_json(&written);
    assert_eq!(value["extracted"].as_array().expect("array").len(), 1);
}

#[test]
fn write_result_shapes_match_upstream() {
    let entries = vec![("/Title".to_string(), "Retitled Example".to_string())];
    let set = set_result_json("out.pdf", &entries);
    assert_eq!(set["output"], "out.pdf");
    assert_eq!(set["set"]["Title"], "Retitled Example");
    assert!(!set["set"].as_object().expect("obj").contains_key("/Title"));

    let cleared = clear_result_json("cleared.pdf");
    assert_eq!(cleared, serde_json::json!({"output": "cleared.pdf", "cleared": true}));

    let attached = attach_result_json("with_att.pdf", "payload.txt");
    assert_eq!(attached, serde_json::json!({"output": "with_att.pdf", "attached": "payload.txt"}));
}

#[test]
fn error_exit_codes_match_script_returns() {
    assert_eq!(PdfMetaError::missing_dependency().exit_code(), 2);
    assert_eq!(PdfMetaError::encrypted().exit_code(), 3);
    assert!(PdfMetaError::encrypted().to_string().contains("--password"));
}
