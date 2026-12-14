//! Parity oracles for `scripts/bundles/msix_names.py` @ `a6d60ed`,
//! mirroring `tests/scripts/test_bundle_msix_names.py`.

use hermes_tools::msix_names::{
    dead_tree, drop_msix_reserved_names, is_reserved_name, MsixNamesError, DEAD_TREES,
    MSIX_RESERVED_REMEDY, RESERVED_NAMES,
};
use std::path::{Path, PathBuf};

fn write_file(root: &Path, name: &str) {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent");
    }
    std::fs::write(&path, b"x").expect("write fixture");
}

fn names_lower(root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            let path = entry.path();
            if path.is_dir() && !path.is_symlink() {
                stack.push(path);
            } else if let Some(name) = path
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
            {
                names.push(name);
            }
        }
    }
    names
}

fn as_posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[test]
fn reserved_names_and_dead_trees_match_upstream_constants() {
    assert_eq!(RESERVED_NAMES, &["[content_types].xml"]);
    assert_eq!(
        DEAD_TREES,
        &[&["docx", "templates", "default-docx-template"][..]]
    );
}

#[test]
fn reserved_match_is_case_insensitive() {
    assert!(is_reserved_name("[Content_Types].xml"));
    assert!(is_reserved_name("[CONTENT_TYPES].XML"));
    assert!(is_reserved_name("[content_types].xml"));
    assert!(!is_reserved_name("[bot]@example.com"));
    assert!(!is_reserved_name("default.docx"));
}

#[test]
fn dead_tree_matches_contiguous_case_insensitive_prefix() {
    let parts = vec![
        "venv".to_string(),
        "Lib".to_string(),
        "site-packages".to_string(),
        "docx".to_string(),
        "TEMPLATES".to_string(),
        "Default-Docx-Template".to_string(),
        "word".to_string(),
    ];
    assert_eq!(
        dead_tree(&parts),
        Some(PathBuf::from(
            "venv/Lib/site-packages/docx/TEMPLATES/Default-Docx-Template"
        ))
    );
}

#[test]
fn dead_tree_returns_none_without_match() {
    let parts = vec!["venv".to_string(), "other".to_string()];
    assert_eq!(dead_tree(&parts), None);
    let empty: Vec<String> = Vec::new();
    assert_eq!(dead_tree(&empty), None);
}

#[test]
fn python_docx_unzipped_template_leaves_venv_and_uv_cache() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    // Upstream DOCX_TEMPLATE layout, as the payload venv and uv cache hold it.
    let template = [
        "default.docx",
        "default-styles.xml",
        "default-docx-template/[Content_Types].xml",
        "default-docx-template/_rels/.rels",
        "default-docx-template/word/document.xml",
    ];
    let site = "venv/Lib/site-packages/docx/templates";
    let cache = "uv-cache/archive-v0/cXkCcX-PYzjQ7QIz/docx/templates";
    for base in [site, cache] {
        for name in template {
            write_file(root, &format!("{base}/{name}"));
        }
    }
    write_file(root, "hermes-agent/contributors/emails/[bot]@example.com");

    let removed = drop_msix_reserved_names(root).expect("dead trees removed");

    let mut removed_posix: Vec<String> = removed.iter().map(|p| as_posix(p)).collect();
    removed_posix.sort();
    assert_eq!(
        removed_posix,
        vec![
            "uv-cache/archive-v0/cXkCcX-PYzjQ7QIz/docx/templates/default-docx-template".to_string(),
            "venv/Lib/site-packages/docx/templates/default-docx-template".to_string(),
        ]
    );
    assert!(!names_lower(root).contains(&"[content_types].xml".to_string()));
    // What python-docx loads at runtime, and other bracketed names, stay.
    for base in [site, cache] {
        assert!(root.join(format!("{base}/default.docx")).is_file());
        assert!(root.join(format!("{base}/default-styles.xml")).is_file());
    }
    assert!(root
        .join("hermes-agent/contributors/emails/[bot]@example.com")
        .is_file());
}

#[test]
fn reserved_name_under_dead_tree_matches_any_case() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_file(
        root,
        "venv/Lib/site-packages/docx/templates/default-docx-template/[CONTENT_TYPES].XML",
    );
    let removed = drop_msix_reserved_names(root).expect("removed");
    assert_eq!(removed.len(), 1);
    assert!(!names_lower(root).contains(&"[content_types].xml".to_string()));
}

#[test]
fn unknown_reserved_name_fails_staging_and_names_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_file(
        root,
        "venv/Lib/site-packages/somepkg/data/[Content_Types].XML",
    );

    let err = drop_msix_reserved_names(root).expect_err("must fail staging");
    match &err {
        MsixNamesError::Reserved {
            package,
            cause,
            remedy,
            offending,
        } => {
            assert_eq!(package, "msix");
            assert_eq!(remedy, MSIX_RESERVED_REMEDY);
            assert_eq!(
                offending,
                &vec![
                    "venv/Lib/site-packages/somepkg/data/[Content_Types].XML".to_string()
                ]
            );
            assert!(cause.contains(
                "venv/Lib/site-packages/somepkg/data/[Content_Types].XML"
            ));
            assert!(cause.contains("MSIX reserves [Content_Types].xml"));
        }
        MsixNamesError::Io(_) => panic!("expected reserved error, got io: {err}"),
    }
    // Display mirrors InstallError "package: cause — remedy".
    let rendered = err.to_string();
    assert!(rendered.starts_with("msix: "));
    assert!(rendered.contains(MSIX_RESERVED_REMEDY));
    // Nothing was deleted on the failure path.
    assert!(root
        .join("venv/Lib/site-packages/somepkg/data/[Content_Types].XML")
        .is_file());
}

#[test]
fn root_level_reserved_name_fails_with_bare_filename() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_file(root, "[Content_Types].xml");

    let err = drop_msix_reserved_names(root).expect_err("root reserved must fail");
    let offending = err.offending().expect("reserved carries offending");
    assert_eq!(offending, &["[Content_Types].xml".to_string()]);
    assert!(root.join("[Content_Types].xml").is_file());
}

#[test]
fn clean_tree_returns_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write_file(root, "somepkg/data/notes.txt");
    let removed = drop_msix_reserved_names(root).expect("clean");
    assert!(removed.is_empty());
}
