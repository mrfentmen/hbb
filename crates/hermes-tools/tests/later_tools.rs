//! Later-tool surface tests (O23): skill loader reads real temp-dir
//! skills, rejects traversal, and no later tool is registered anywhere.

use hermes_tools::{list_skills, load_skill, ToolError};
use std::sync::atomic::{AtomicUsize, Ordering};

fn unique_dir(tag: &str) -> std::path::PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "hermes-skill-test-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("alpha")).unwrap();
    std::fs::write(dir.join("alpha").join("SKILL.md"), "# Alpha\nUse me.\n").unwrap();
    std::fs::create_dir_all(dir.join("beta")).unwrap();
    std::fs::write(dir.join("beta").join("SKILL.md"), "# Beta\n").unwrap();
    // Directory without SKILL.md: listed nowhere, never an error.
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    dir
}

#[test]
fn loader_lists_and_reads() {
    let dir = unique_dir("list");
    let names = list_skills(&dir).expect("list");
    assert_eq!(names, vec!["alpha".to_string(), "beta".to_string()]);
    let body = load_skill(&dir, "alpha").expect("load");
    assert!(body.contains("Alpha"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loader_rejects_missing_and_traversal() {
    let dir = unique_dir("missing");
    assert!(matches!(
        load_skill(&dir, "ghost"),
        Err(ToolError::Internal(_))
    ));
    assert!(matches!(
        load_skill(&dir, "../escape"),
        Err(ToolError::InvalidArgs(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn later_schemas_do_not_advertise_tools() {
    // Schemas exist as data, but the registry gains no entries from them:
    // nothing implements them, so nothing can register them.
    let registry = hermes_tools::Registry::new();
    for name in ["skill", "web_fetch", "web_search", "browser", "delegate"] {
        assert!(
            matches!(registry.get(name), Err(ToolError::UnknownTool(_))),
            "{name} must stay unregistered"
        );
    }
    assert!(registry.list().is_empty());
}
