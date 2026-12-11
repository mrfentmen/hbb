//! Parity oracles for `scripts/ci/check_backend_imports.py` @ a6d60ed.
//!
//! Mirrors `tests/scripts/test_check_backend_imports.py`: a clean tree
//! passes, every backend-import shape outside the storage layer fails with
//! the file/line named, the storage layer and `tests/` trees may import,
//! neighbouring names and comments pass, each offending line is named, home
//! reads inside `persistence/sqlite/` fail unless listed, and profile-scoped
//! or out-of-backend reads pass. Unit cases pin the line tables directly.

use hermes_tools::check_backend_imports::{
    backend_import_lines, check_repository, find_backend_home_reads, find_backend_imports,
    home_read_lines, names_backend, BACKEND,
};
use std::path::Path;

fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, text).unwrap();
    }
}

#[test]
fn clean_root_passes() {
    let dir = tempfile::tempdir().unwrap();
    write_files(
        dir.path(),
        &[(
            "gateway/thing.py",
            "from persistence_assembly import open_persistence\n",
        )],
    );
    let outcome = check_repository(dir.path()).unwrap();
    assert_eq!(outcome.exit_code(), 0);
    let text = outcome.messages().join("\n");
    assert!(text.contains("No persistence.sqlite imports"), "{text}");
}

#[test]
fn names_backend_matches_exact_and_children_only() {
    assert!(names_backend(Some("persistence.sqlite")));
    assert!(names_backend(Some("persistence.sqlite.gateway")));
    assert!(names_backend(Some("persistence.sqlite.conversation.messages")));
    assert!(!names_backend(Some("persistence.sqlite_helpers")));
    assert!(!names_backend(Some("persistence")));
    assert!(!names_backend(Some("persistence.sqlit")));
    assert!(!names_backend(None));
}

#[test]
fn backend_import_lines_pin_shapes() {
    assert_eq!(
        backend_import_lines("from persistence.sqlite.conversation.messages import SQLiteMessageRepository\n"),
        vec![1]
    );
    assert_eq!(backend_import_lines("import persistence.sqlite\n"), vec![1]);
    assert_eq!(
        backend_import_lines("import persistence.sqlite.gateway as backend\n"),
        vec![1]
    );
    assert_eq!(
        backend_import_lines("from persistence import sqlite\n"),
        vec![1]
    );
    assert_eq!(
        backend_import_lines("from persistence import core, sqlite\n"),
        vec![1]
    );
    assert_eq!(
        backend_import_lines("from persistence import  sqlite\n"),
        vec![1]
    );
    assert_eq!(
        backend_import_lines("from persistence import (\n    core,\n    sqlite,\n    conversation,\n)\n"),
        vec![1]
    );
    assert_eq!(
        backend_import_lines(
            "def load():\n    from persistence.sqlite.gateway import hosted_room_attachments\n"
        ),
        vec![2]
    );
    assert_eq!(
        backend_import_lines(
            "import importlib\nbackend = importlib.import_module('persistence.sqlite.gateway')\n"
        ),
        vec![2]
    );
    assert_eq!(
        backend_import_lines("backend = __import__(\"persistence.sqlite\")\n"),
        vec![1]
    );
}

#[test]
fn backend_import_lines_ignore_comments_strings_and_neighbours() {
    assert_eq!(
        backend_import_lines("# from persistence.sqlite import SQLiteBackend\n"),
        Vec::<usize>::new()
    );
    assert_eq!(
        backend_import_lines("DOC = 'from persistence.sqlite import SQLiteBackend'\n"),
        Vec::<usize>::new()
    );
    assert_eq!(
        backend_import_lines("from persistence import open_store\n"),
        Vec::<usize>::new()
    );
    assert_eq!(
        backend_import_lines("import persistence.sqlite_helpers\n"),
        Vec::<usize>::new()
    );
    assert_eq!(
        backend_import_lines("backend = importlib.import_module(name)\n"),
        Vec::<usize>::new()
    );
}

#[test]
fn backend_import_outside_the_storage_layer_fails() {
    let sources = [
        "from persistence.sqlite.conversation.messages import SQLiteMessageRepository\n",
        "import persistence.sqlite\n",
        "import persistence.sqlite.gateway as backend\n",
        "from persistence import sqlite\n",
        "from persistence import core, sqlite\n",
        "from persistence import  sqlite\n",
        "from persistence import (\n    core,\n    sqlite,\n    conversation,\n)\n",
        "def load():\n    from persistence.sqlite.gateway import hosted_room_attachments\n",
        "import importlib\nbackend = importlib.import_module('persistence.sqlite.gateway')\n",
    ];
    for source in sources {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("evals/probe.py", source)]);
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 1, "source: {source:?}");
        let text = outcome.messages().join("\n");
        assert!(text.contains("evals/probe.py:"), "{text}");
        assert!(text.contains("persistence_assembly"), "{text}");
    }
}

#[test]
fn storage_layer_and_tests_may_import_the_backend() {
    for rel in [
        "persistence/sqlite/conversation/messages.py",
        "persistence/assembly_helpers.py",
        "persistence_assembly.py",
        "tests/persistence_sqlite/test_store.py",
        "plugins/tests/test_plugin.py",
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[(rel, "from persistence.sqlite import SQLiteBackend\n")]);
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 0, "rel: {rel}");
    }
}

#[test]
fn allowed_files_may_import_the_backend() {
    for rel in [
        "hermes_state_loop_guard.py",
        "tools/session_search_tool.py",
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[(rel, "import persistence.sqlite\n")]);
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 0, "rel: {rel}");
        assert!(outcome.backend_offenders.is_empty());
    }
}

#[test]
fn mentions_and_neighbouring_names_pass() {
    for source in [
        "# from persistence.sqlite import SQLiteBackend\n",
        "DOC = 'from persistence.sqlite import SQLiteBackend'\n",
        "from persistence import open_store\n",
        "import persistence.sqlite_helpers\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[("hermes_cli/thing.py", source)]);
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 0, "source: {source:?}");
    }
}

#[test]
fn each_offending_line_is_named() {
    let dir = tempfile::tempdir().unwrap();
    write_files(
        dir.path(),
        &[
            (
                "evals/a.py",
                "import os\nfrom persistence.sqlite import _holder\n",
            ),
            ("tools/b.py", "import persistence.sqlite\n"),
        ],
    );
    let outcome = check_repository(dir.path()).unwrap();
    assert_eq!(outcome.exit_code(), 1);
    let text = outcome.messages().join("\n");
    assert!(text.contains("evals/a.py:2"), "{text}");
    assert!(text.contains("tools/b.py:1"), "{text}");
}

#[test]
fn skip_dirs_are_not_descended_into() {
    let dir = tempfile::tempdir().unwrap();
    write_files(
        dir.path(),
        &[
            ("tests/probe.py", "import persistence.sqlite\n"),
            (".venv/probe.py", "import persistence.sqlite\n"),
            ("node_modules/probe.py", "import persistence.sqlite\n"),
            ("gateway/ok.py", "x = 1\n"),
        ],
    );
    let offenders = find_backend_imports(dir.path()).unwrap();
    assert!(offenders.is_empty(), "{offenders:?}");
}

#[test]
fn root_not_a_directory_errors() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope");
    let err = check_repository(&missing).unwrap_err();
    assert!(err.contains("repository root is not a directory"), "{err}");
    let err = find_backend_imports(&missing).unwrap_err();
    assert!(err.contains("repository root is not a directory"), "{err}");
}

#[test]
fn home_read_lines_pin_shapes() {
    assert_eq!(
        home_read_lines("from hermes_constants import get_hermes_home\n"),
        vec![(1, "get_hermes_home".to_string())]
    );
    assert_eq!(
        home_read_lines("import hermes_constants\n\ndef root():\n    return hermes_constants.get_default_hermes_root()\n"),
        vec![(4, "get_default_hermes_root".to_string())]
    );
    assert_eq!(
        home_read_lines("def config():\n    from hermes_cli.config import load_config_readonly\n    return load_config_readonly()\n"),
        vec![(2, "load_config_readonly".to_string())]
    );
    assert_eq!(
        home_read_lines("from hermes_state import SessionDB\n"),
        vec![(1, "hermes_state".to_string())]
    );
    assert_eq!(
        home_read_lines("import hermes_state\n"),
        vec![(1, "hermes_state".to_string())]
    );
    assert_eq!(
        home_read_lines("from hermes_constants import named_profile_home\n"),
        Vec::<(usize, String)>::new()
    );
}

#[test]
fn backend_module_reading_process_home_or_stand_in_fails() {
    for source in [
        "from hermes_constants import get_hermes_home\n",
        "import hermes_constants\n\ndef root():\n    return hermes_constants.get_default_hermes_root()\n",
        "def config():\n    from hermes_cli.config import load_config_readonly\n    return load_config_readonly()\n",
        "from hermes_state import SessionDB\n",
        "import hermes_state\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_files(
            dir.path(),
            &[(
                "persistence/sqlite/conversation/_store/turns.py",
                source,
            )],
        );
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 1, "source: {source:?}");
        let text = outcome.messages().join("\n");
        assert!(
            text.contains("persistence/sqlite/conversation/_store/turns.py:"),
            "{text}"
        );
        assert!(text.contains("_HOME_READS"), "{text}");
    }
}

#[test]
fn listed_home_read_passes_only_in_its_file_and_for_its_name() {
    let listed =
        "import hermes_constants\n\ndef root():\n    return hermes_constants.get_default_hermes_root()\n";
    let dir = tempfile::tempdir().unwrap();
    write_files(
        dir.path(),
        &[("persistence/sqlite/admin/_reconcile.py", listed)],
    );
    let (offenders, listed_present) = find_backend_home_reads(dir.path());
    assert!(offenders.is_empty(), "{offenders:?}");
    assert!(listed_present.contains(&(
        "persistence/sqlite/admin/_reconcile.py".to_string(),
        "get_default_hermes_root".to_string()
    )));

    let dir = tempfile::tempdir().unwrap();
    let with_extra = format!("{listed}HOME = hermes_constants.get_hermes_home()\n");
    write_files(
        dir.path(),
        &[(
            "persistence/sqlite/admin/_reconcile.py",
            with_extra.as_str(),
        )],
    );
    let outcome = check_repository(dir.path()).unwrap();
    assert_eq!(outcome.exit_code(), 1);
    let text = outcome.messages().join("\n");
    assert!(
        text.contains("persistence/sqlite/admin/_reconcile.py:5 get_hermes_home"),
        "{text}"
    );

    let dir = tempfile::tempdir().unwrap();
    write_files(
        dir.path(),
        &[(
            "persistence/sqlite/admin/_repair.py",
            listed,
        )],
    );
    let outcome = check_repository(dir.path()).unwrap();
    assert_eq!(outcome.exit_code(), 1);
    let text = outcome.messages().join("\n");
    assert!(
        text.contains("persistence/sqlite/admin/_repair.py:4 get_default_hermes_root"),
        "{text}"
    );
}

#[test]
fn profile_scoped_reads_and_home_reads_outside_backend_pass() {
    for (rel, source) in [
        (
            "persistence/sqlite/conversation/_store/turns.py",
            "from hermes_constants import named_profile_home\n",
        ),
        (
            "persistence/sqlite/conversation/_store/turns.py",
            "from session_rules import turns\n",
        ),
        (
            "gateway/run_helpers.py",
            "from hermes_constants import get_hermes_home\n",
        ),
        (
            "persistence/conversation/messages.py",
            "from hermes_constants import get_hermes_home\n",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), &[(rel, source)]);
        let outcome = check_repository(dir.path()).unwrap();
        assert_eq!(outcome.exit_code(), 0, "rel: {rel}");
    }
}

#[test]
fn backend_constant_and_success_message() {
    assert_eq!(BACKEND, "persistence.sqlite");
    let dir = tempfile::tempdir().unwrap();
    write_files(dir.path(), &[("gateway/a.py", "x = 1\n")]);
    let outcome = check_repository(dir.path()).unwrap();
    assert!(!outcome.failed());
    let text = outcome.messages().join("\n");
    assert!(text.contains("No persistence.sqlite imports"), "{text}");
}
