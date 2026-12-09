//! Parity tests for `patch_parser` (`tools/patch_parser.py` @ a6d60ed).
//!
//! Oracle: upstream `tests/tools/test_patch_parser.py`,
//! `test_patch_parser_path_aliases.py` (alias + CRLF + move-update rows),
//! plus `patch_shape` rows from `test_patch_v4a_gate.py` and the
//! already-applied / LSP rows the parser owns. Host-dependent rows that
//! need a real backend (symlink `..`, docker mount, `$HOME`) are not
//! ported: the overlay rule they pin is covered lexically here.
//!
//! Tier: mock/unit (in-memory `FileOps`; no I/O, no network).

use std::collections::{HashMap, HashSet};

use hermes_tools::patch_parser::{
    apply_v4a_operations, count_occurrences, format_no_match_hint, fuzzy_find_and_replace,
    is_already_applied, parse_v4a_patch, patch_shape, FileOps, OperationType, PatchOperation,
    PatchShape, RawRead, RawWrite,
};

fn norm_key(cwd: &str, path: &str) -> String {
    let p = path.trim().to_string();
    let raw = if cwd.starts_with('/') {
        if p.starts_with('/') {
            p
        } else {
            format!("{}/{}", cwd.trim_end_matches('/'), p)
        }
    } else {
        p
    };
    let mut segs = Vec::new();
    for s in raw.split('/') {
        if s.is_empty() || s == "." {
            continue;
        }
        segs.push(s);
    }
    let mut out = String::new();
    if raw.starts_with('/') {
        out.push('/');
    }
    out.push_str(&segs.join("/"));
    out
}

struct MemOps {
    files: HashMap<String, String>,
    cwd: String,
    writes: Vec<String>,
    deleted: Vec<String>,
    lsp: HashMap<String, String>,
    fail_read: HashMap<String, String>,
    too_large: HashSet<String>,
}

impl MemOps {
    fn new(files: &[(&str, &str)]) -> Self {
        Self {
            files: files.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            cwd: String::new(),
            writes: Vec::new(),
            deleted: Vec::new(),
            lsp: HashMap::new(),
            fail_read: HashMap::new(),
            too_large: HashSet::new(),
        }
    }
    fn with_cwd(files: &[(&str, &str)], cwd: &str) -> Self {
        let mut m = Self::new(&[]);
        m.cwd = cwd.to_string();
        for (k, v) in files {
            m.files.insert(norm_key(&m.cwd, k), v.to_string());
        }
        m
    }
    fn get(&self, path: &str) -> Option<&String> {
        let k = if self.cwd.starts_with('/') { norm_key(&self.cwd, path) } else { path.to_string() };
        self.files.get(&k)
    }
}

impl FileOps for MemOps {
    fn read_raw(&mut self, path: &str) -> RawRead {
        if let Some(e) = self.fail_read.get(path) {
            return RawRead { content: String::new(), error: Some(e.clone()), not_found: false, too_large: false, content_sha256: None };
        }
        let k = if self.cwd.starts_with('/') { norm_key(&self.cwd, path) } else { path.to_string() };
        if self.too_large.contains(&k) || self.too_large.contains(path) {
            return RawRead { content: String::new(), error: Some("too large".to_string()), not_found: false, too_large: true, content_sha256: None };
        }
        match self.files.get(&k) {
            Some(c) => RawRead { content: c.clone(), error: None, not_found: false, too_large: false, content_sha256: None },
            None => RawRead { content: String::new(), error: Some(format!("File not found: {path}")), not_found: true, too_large: false, content_sha256: None },
        }
    }
    fn write_file(&mut self, path: &str, content: &str, _pre: Option<&str>) -> RawWrite {
        let k = if self.cwd.starts_with('/') { norm_key(&self.cwd, path) } else { path.to_string() };
        self.files.insert(k, content.to_string());
        self.writes.push(path.to_string());
        RawWrite {
            error: None,
            content_sha256: None,
            lsp_diagnostics: self.lsp.get(path).cloned(),
            lint: None,
        }
    }
    fn delete_file(&mut self, path: &str) -> Result<(), String> {
        let k = if self.cwd.starts_with('/') { norm_key(&self.cwd, path) } else { path.to_string() };
        self.files.remove(&k);
        self.deleted.push(path.to_string());
        Ok(())
    }
    fn move_file(&mut self, src: &str, dst: &str) -> Result<(), String> {
        let sk = if self.cwd.starts_with('/') { norm_key(&self.cwd, src) } else { src.to_string() };
        let dk = if self.cwd.starts_with('/') { norm_key(&self.cwd, dst) } else { dst.to_string() };
        match self.files.remove(&sk) {
            Some(c) => {
                self.files.insert(dk, c);
                Ok(())
            }
            None => Err(format!("move: source not found: {src}")),
        }
    }
    fn cwd(&self) -> String {
        self.cwd.clone()
    }
}

// --- parse ---------------------------------------------------------------

#[test]
fn parse_basic_update() {
    let patch = "*** Begin Patch\n*** Update File: src/main.py\n@@ def greet @@\n def greet():\n-    print(\"hello\")\n+    print(\"hi\")\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none(), "{err:?}");
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].operation, OperationType::Update);
    assert_eq!(ops[0].file_path, "src/main.py");
    assert_eq!(ops[0].hunks.len(), 1);
    assert_eq!(ops[0].hunks[0].context_hint.as_deref(), Some("def greet"));
    let prefixes: Vec<char> = ops[0].hunks[0].lines.iter().map(|l| l.prefix).collect();
    assert!(prefixes.contains(&' '));
    assert!(prefixes.contains(&'-'));
    assert!(prefixes.contains(&'+'));
}

#[test]
fn parse_multiple_hunks() {
    let patch = "*** Begin Patch\n*** Update File: f.py\n@@ first @@\n a\n-b\n+c\n@@ second @@\n x\n-y\n+z\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].hunks.len(), 2);
    assert_eq!(ops[0].hunks[0].context_hint.as_deref(), Some("first"));
    assert_eq!(ops[0].hunks[1].context_hint.as_deref(), Some("second"));
}

#[test]
fn parse_add_file() {
    let patch = "*** Begin Patch\n*** Add File: new/module.py\n+import os\n+\n+print(\"hello\")\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].operation, OperationType::Add);
    assert_eq!(ops[0].file_path, "new/module.py");
    let contents: Vec<&str> = ops[0].hunks[0].lines.iter().filter(|l| l.prefix == '+').map(|l| l.content.as_str()).collect();
    assert_eq!(contents[0], "import os");
    assert_eq!(contents[2], "print(\"hello\")");
}

#[test]
fn parse_delete_and_move() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Delete File: old/stuff.py\n*** End Patch");
    assert!(err.is_none());
    assert_eq!(ops[0].operation, OperationType::Delete);
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Move File: old/path.py -> new/path.py\n*** End Patch");
    assert!(err.is_none());
    assert_eq!(ops[0].operation, OperationType::Move);
    assert_eq!(ops[0].file_path, "old/path.py");
    assert_eq!(ops[0].new_path.as_deref(), Some("new/path.py"));
}

#[test]
fn end_marker_in_add_content_does_not_truncate() {
    let patch = "*** Begin Patch\n*** Add File: notes.md\n+doc line one\n+*** End Patch\n+content after the marker mention\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let contents: Vec<&str> = ops[0].hunks[0].lines.iter().filter(|l| l.prefix == '+').map(|l| l.content.as_str()).collect();
    assert_eq!(contents, vec!["doc line one", "*** End Patch", "content after the marker mention"]);
}

#[test]
fn begin_marker_in_content_does_not_discard_operations() {
    let patch = "*** Begin Patch\n*** Add File: first.md\n+first file content\n*** Add File: second.md\n+*** Begin Patch\n+second file content\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    assert_eq!(
        ops.iter().map(|o| (o.operation, o.file_path.clone())).collect::<Vec<_>>(),
        vec![(OperationType::Add, "first.md".to_string()), (OperationType::Add, "second.md".to_string())]
    );
}

#[test]
fn context_line_end_marker_does_not_truncate() {
    let patch = "*** Begin Patch\n*** Update File: guide.md\n@@ section @@\n old line\n *** End Patch\n+new line\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let lines: Vec<(char, &str)> = ops[0].hunks[0].lines.iter().map(|l| (l.prefix, l.content.as_str())).collect();
    assert!(lines.contains(&(' ', "*** End Patch")));
    assert!(lines.contains(&('+', "new line")));
}

#[test]
fn empty_patch_returns_no_ops() {
    let (ops, err) = parse_v4a_patch("");
    assert!(err.is_none());
    assert!(ops.is_empty());
}

#[test]
fn multiple_operations_parse() {
    let patch = "*** Begin Patch\n*** Add File: a.py\n+content_a\n*** Delete File: b.py\n*** Update File: c.py\n keep\n-remove\n+add\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    assert_eq!(ops.len(), 3);
    assert_eq!(ops[0].operation, OperationType::Add);
    assert_eq!(ops[1].operation, OperationType::Delete);
    assert_eq!(ops[2].operation, OperationType::Update);
}

#[test]
fn update_with_no_hunks_errors() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: foo.py\n*** End Patch");
    assert!(err.is_some());
    assert!(ops.is_empty());
    assert!(err.unwrap().starts_with("Parse error:"));
}

#[test]
fn valid_patch_returns_no_error() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: f.py\n ctx\n-old\n+new\n*** End Patch");
    assert!(err.is_none());
    assert_eq!(ops.len(), 1);
}

#[test]
fn count_occurrences_overlaps() {
    assert_eq!(count_occurrences("aaa", "a"), 3);
    assert_eq!(count_occurrences("aaa", "aa"), 2);
    assert_eq!(count_occurrences("hello world", "xyz"), 0);
    assert_eq!(count_occurrences("", "x"), 0);
}

// --- apply ---------------------------------------------------------------

#[test]
fn apply_update_preserves_pipe_characters() {
    let patch = "*** Begin Patch\n*** Update File: sample.py\n@@ result @@\n     result = 1\n-    return result\n+    return result + 1\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("sample.py", "def run():\n    cmd = \"echo a | sed s/a/b/\"\n    result = 1\n    return result")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(
        fo.get("sample.py").unwrap(),
        "def run():\n    cmd = \"echo a | sed s/a/b/\"\n    result = 1\n    return result + 1"
    );
}

#[test]
fn addition_only_hunk_with_hint_inserts_after_hint() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: src/app.py\n@@ def main @@\n+def helper():\n+    return 42\n*** End Patch");
    assert!(err.is_none());
    assert!(ops[0].hunks[0].lines.iter().all(|l| l.prefix == '+'));
    let mut fo = MemOps::new(&[("src/app.py", "def main():\n    pass\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    let w = fo.get("src/app.py").unwrap();
    assert!(w.contains("def helper():"));
    assert!(w.contains("return 42"));
}

#[test]
fn addition_only_hunk_without_hint_appends() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: src/app.py\n+def new_func():\n+    return True\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("src/app.py", "existing = True\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    let w = fo.get("src/app.py").unwrap();
    assert!(w.ends_with("def new_func():\n    return True\n"));
    assert!(w.contains("existing = True"));
}

#[test]
fn validation_failure_writes_nothing() {
    let patch = "*** Begin Patch\n*** Update File: a.py\n def good():\n-    return 1\n+    return 2\n*** Update File: b.py\n THIS LINE DOES NOT EXIST\n-    old\n+    new\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("a.py", "def good():\n    return 1\n"), ("b.py", "completely different content\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(!r.success);
    assert!(r.error.as_deref().unwrap().to_lowercase().contains("validation failed"));
    assert!(fo.writes.is_empty());
}

#[test]
fn validation_error_names_hunk_number() {
    let patch = "*** Begin Patch\n*** Update File: a.py\n@@ first @@\n-first = 1\n+first = 2\n@@ missing @@\n-does_not_exist = 1\n+does_not_exist = 2\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("a.py", "first = 1\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(!r.success);
    assert!(r.error.unwrap().to_lowercase().contains("hunk 2"));
}

#[test]
fn add_onto_existing_file_fails_and_preserves() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Add File: exists.py\n+brand new\n+content\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("exists.py", "def keep_me():\n    return 1\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(!r.success);
    assert!(fo.writes.is_empty());
    assert!(r.error.as_deref().unwrap().contains("already exists"));
    assert!(r.error.as_deref().unwrap().to_lowercase().contains("validation failed"));
}

#[test]
fn delete_then_add_same_path_applies() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Delete File: rewrite.py\n*** Add File: rewrite.py\n+fresh = True\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("rewrite.py", "old = True\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(fo.get("rewrite.py").unwrap(), "fresh = True");
}

#[test]
fn delete_diff_contains_removed_lines() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Delete File: old/stuff.py\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("old/stuff.py", "def old_func():\n    return 42\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success);
    assert!(fo.deleted.contains(&"old/stuff.py".to_string()));
    assert!(r.diff.contains("-def old_func():"));
    assert!(r.diff.contains("-    return 42"));
    assert!(r.diff.contains("/dev/null"));
}

#[test]
fn delete_empty_file_fallback_diff() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Delete File: empty.py\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("empty.py", "")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert!(r.diff.contains("Deleted") || r.diff.trim().is_empty());
}

#[test]
fn move_then_update_destination() {
    let patch = "*** Begin Patch\n*** Move File: a.py -> b.py\n*** Update File: b.py\n@@\n-x = 1\n+x = 42\n*** End Patch\n";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("a.py", "x = 1\nkeep = 2\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert!(fo.get("a.py").is_none());
    assert_eq!(fo.get("b.py").unwrap(), "x = 42\nkeep = 2\n");
}

#[test]
fn move_onto_existing_destination_rejected() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Move File: a.py -> b.py\n*** End Patch\n");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("a.py", "1\n"), ("b.py", "2\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(!r.success);
    assert!(r.error.unwrap().contains("already exists"));
}

#[test]
fn crlf_body_applies_without_carriage_returns() {
    let patch = "*** Begin Patch\r\n*** Update File: f.py\r\n@@\r\n-    x = 1\r\n+    x = 2\r\n*** End Patch\r\n";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("f.py", "def f():\n    x = 1\n    return x\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    let w = fo.get("f.py").unwrap();
    assert!(!w.contains('\r'));
    assert_eq!(w, "def f():\n    x = 2\n    return x\n");
}

#[test]
fn already_applied_hunk_skipped() {
    // Old text gone, new text present verbatim: validation and apply
    // both treat the hunk as a no-op.
    assert!(is_already_applied("def new_name(x):\n", "def old_name(x):", "def new_name(x):"));
    assert!(!is_already_applied("def old_name(x):\n", "def old_name(x):", "def new_name(x):"));
    assert!(!is_already_applied("x = 1\n", "y = 2", "x = 1")); // trivial new string
    let patch = "*** Begin Patch\n*** Update File: mod.py\n@@ already @@\n-def old_helper_name(x):\n+def already_renamed_helper(x):\n@@ second @@\n-    return y + 1\n+    return y + 2\n*** End Patch\n";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("mod.py", "def already_renamed_helper(x):\n    return x * 2\n\ndef second_helper(y):\n    return y + 1\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    let w = fo.get("mod.py").unwrap();
    assert!(w.contains("return y + 2"));
    assert!(w.contains("already_renamed_helper"));
}

#[test]
fn degenerate_identical_hunk_skipped_in_validation() {
    let patch = "*** Begin Patch\n*** Update File: degen.py\n-A = 1\n+A = 1\n@@ B @@\n-B = 2\n+B = 3\n*** End Patch";
    let (ops, err) = parse_v4a_patch(patch);
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("degen.py", "A = 1\nB = 2\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    let w = fo.get("degen.py").unwrap();
    assert!(w.contains("A = 1"));
    assert!(w.contains("B = 3"));
}

#[test]
fn lsp_propagates_on_add_and_update() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Add File: foo.ts\n+const x: number = 1\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[]);
    fo.lsp.insert("foo.ts".to_string(), "<diagnostics file=\"foo.ts\">\nERROR x\n</diagnostics>".to_string());
    // Point the in-memory backend at "missing" so the add validates.
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(r.lsp_diagnostics.as_deref(), Some("<diagnostics file=\"foo.ts\">\nERROR x\n</diagnostics>"));

    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: bar.ts\n-old\n+new\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("bar.ts", "ctx\nold\nctx\n")]);
    fo.lsp.insert("bar.ts".to_string(), "<diagnostics file=\"bar.ts\">\nERROR y\n</diagnostics>".to_string());
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(r.lsp_diagnostics.as_deref(), Some("<diagnostics file=\"bar.ts\">\nERROR y\n</diagnostics>"));
}

#[test]
fn lsp_none_when_no_blocks() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Add File: foo.py\n+x = 1\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success);
    assert!(r.lsp_diagnostics.is_none());
}

#[test]
fn lsp_combined_across_files() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Add File: a.ts\n+const a = 1\n*** Add File: b.ts\n+const b = 2\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[]);
    fo.lsp.insert("a.ts".to_string(), "<diagnostics file=\"a.ts\">\nERR a\n</diagnostics>".to_string());
    fo.lsp.insert("b.ts".to_string(), "<diagnostics file=\"b.ts\">\nERR b\n</diagnostics>".to_string());
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success);
    let both = r.lsp_diagnostics.unwrap();
    assert!(both.contains("ERR a"));
    assert!(both.contains("ERR b"));
}

#[test]
fn write_ignores_pre_content_and_writes_once() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Update File: f.py\n@@\n-x = 1\n+x = 2\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[("f.py", "x = 1\n")]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(fo.get("f.py").unwrap(), "x = 2\n");
    assert_eq!(fo.writes, vec!["f.py".to_string()]);
}

// --- aliases -------------------------------------------------------------

fn update_op(path: &str, old: &str, new: &str) -> String {
    format!("*** Update File: {path}\n@@\n-{old}\n+{new}\n")
}

#[test]
fn alias_of_edited_file_fails_validation() {
    for alias in ["./dup.txt", "/work/dup.txt", ".//dup.txt"] {
        let patch = format!("*** Begin Patch\n{}*** End Patch\n", update_op("dup.txt", "before", "first") + &update_op(alias, "before", "second"));
        let (ops, err) = parse_v4a_patch(&patch);
        assert!(err.is_none(), "{alias}: {err:?}");
        let mut fo = MemOps::with_cwd(&[("/work/dup.txt", "before\n")], "/work");
        let r = apply_v4a_operations(&ops, &mut fo);
        assert!(!r.success, "{alias}: success");
        assert!(r.error.as_deref().unwrap().contains("no files were modified"), "{alias}: {:?}", r.error);
        assert_eq!(fo.get("dup.txt").unwrap(), "before\n");
    }
}

#[test]
fn alias_sequential_edits_and_delete_then_add_apply() {
    let patch = format!(
        "*** Begin Patch\n{}*** End Patch\n",
        update_op("seq.txt", "a", "A")
            + &update_op("./seq.txt", "b", "B")
            + "*** Delete File: re.txt\n*** Add File: ./re.txt\n+fresh\n"
    );
    let (ops, err) = parse_v4a_patch(&patch);
    assert!(err.is_none(), "{err:?}");
    let mut fo = MemOps::with_cwd(&[("/work/seq.txt", "a\nb\n"), ("/work/re.txt", "old\n")], "/work");
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(fo.get("seq.txt").unwrap(), "A\nB\n");
    assert_eq!(fo.get("re.txt").unwrap(), "fresh");
}

#[test]
fn trailing_slash_never_aliases_file() {
    for dir_spelling in ["a.txt/", "a.txt/.", "a.txt/.//"] {
        let patch = format!("*** Begin Patch\n{}*** End Patch\n", update_op("a.txt", "before", "first") + &update_op(dir_spelling, "first", "second"));
        let (ops, err) = parse_v4a_patch(&patch);
        assert!(err.is_none(), "{dir_spelling}: {err:?}");
        let mut fo = MemOps::with_cwd(&[("/work/a.txt", "before\n")], "/work");
        let r = apply_v4a_operations(&ops, &mut fo);
        assert!(!r.success, "{dir_spelling}");
        assert!(r.error.as_deref().unwrap().contains("no files were modified"));
        assert_eq!(fo.get("a.txt").unwrap(), "before\n");
    }
}

// --- shape + fuzzy contract ----------------------------------------------

#[test]
fn patch_shape_matrix() {
    use serde_json::json;
    assert_eq!(patch_shape(&json!({"patch": "*** Begin Patch\n*** End Patch"})), Some(PatchShape::V4a));
    assert_eq!(patch_shape(&json!({"path": "a.py", "old_string": "x"})), Some(PatchShape::Replace));
    assert_eq!(patch_shape(&json!({})), None);
    assert_eq!(patch_shape(&json!({"patch": "   "})), None);
    // Both shapes with a string mode break the tie.
    assert_eq!(
        patch_shape(&json!({"path": "a.py", "old_string": "x", "patch": "*** Begin Patch\n*** End Patch", "mode": "replace"})),
        Some(PatchShape::Replace)
    );
    assert_eq!(
        patch_shape(&json!({"path": "a.py", "old_string": "x", "patch": "*** Begin Patch\n*** End Patch", "mode": "patch"})),
        Some(PatchShape::V4a)
    );
    // Non-string mode in a tie is the shape error.
    assert_eq!(
        patch_shape(&json!({"path": "a.py", "old_string": "x", "patch": "*** Begin Patch\n*** End Patch", "mode": 1})),
        None
    );
}

#[test]
fn fuzzy_exact_and_ambiguous_contract() {
    let (next, count, strategy, err) = fuzzy_find_and_replace("a = 1\n", "a = 1", "a = 2", false, None);
    assert!(err.is_none());
    assert_eq!(count, 1);
    assert_eq!(strategy.as_deref(), Some("exact"));
    assert_eq!(next, "a = 2\n");
    let (_, count, _, err) = fuzzy_find_and_replace("x\nx\n", "x", "y", false, None);
    assert_eq!(count, 0);
    assert!(err.unwrap().contains("Found 2 matches"));
    let (_, count, _, err) = fuzzy_find_and_replace("a\n", "", "b", false, None);
    assert_eq!(count, 0);
    assert!(err.unwrap().contains("old_string is empty"));
    let hint = format_no_match_hint(Some("Could not find a match"), 0, "zzz", "aaa\n");
    assert!(hint.is_empty() || hint.contains("Did you mean"));
}

#[test]
fn to_dict_emission_order_and_files() {
    let (ops, err) = parse_v4a_patch("*** Begin Patch\n*** Add File: n.py\n+x\n*** End Patch");
    assert!(err.is_none());
    let mut fo = MemOps::new(&[]);
    let r = apply_v4a_operations(&ops, &mut fo);
    assert!(r.success);
    assert_eq!(r.files_created, vec!["n.py".to_string()]);
    let d = r.to_dict();
    assert_eq!(d.get("success").unwrap(), &serde_json::Value::Bool(true));
    assert!(d.get("error").is_none());
    assert!(d.get("files_created").is_some());
    let _: PatchOperation = ops[0].clone();
}
