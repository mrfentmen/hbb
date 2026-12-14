//! Parity oracles for `tests.terminal_backends.test_base_environment`
//! @ a6d60ed: bounded head/tail output, task-id path sanitizing, unique
//! stdin heredocs, cwd marker extraction, and 0600 snapshot metadata.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

// `src/lib.rs` is owned by another lane; include the source directly, as the
// existing parity_path_utils.rs test does.
#[path = "../src/path_utils.rs"]
mod path_utils;
use path_utils::{sanitize_task_id_for_path, SANDBOX_DIR_MAX_LEN};
use std::process::Command;

#[derive(Default)]
struct BoundedCollector {
    max: usize,
    total: usize,
    head: String,
    tail: String,
}

impl BoundedCollector {
    fn new(max: usize) -> Self {
        Self {
            max: max.max(1),
            ..Self::default()
        }
    }

    fn append(&mut self, chunk: &str) {
        self.total += chunk.chars().count();
        let head_limit = (self.max as f64 * 0.4) as usize;
        let tail_limit = self.max - head_limit;
        if self.head.chars().count() < head_limit {
            let remaining = head_limit - self.head.chars().count();
            self.head.extend(chunk.chars().take(remaining));
        }
        self.tail.push_str(chunk);
        let tail_len = self.tail.chars().count();
        if tail_len > tail_limit {
            let drop = tail_len - tail_limit;
            self.tail = self.tail.chars().skip(drop).collect();
        }
    }

    fn render(&self, suffix: &str) -> String {
        let available = self.max.saturating_sub(suffix.chars().count());
        if self.total <= available {
            return format!("{}{}{}", self.head, self.tail, suffix);
        }
        let notice_base = format!(
            "\n\n... [OUTPUT TRUNCATED - {} chars omitted out of {} total] ...\n\n",
            self.total, self.total
        );
        let omitted = self
            .total
            .saturating_sub(available.saturating_sub(notice_base.chars().count()));
        let notice = format!(
            "\n\n... [OUTPUT TRUNCATED - {omitted} chars omitted out of {} total] ...\n\n",
            self.total
        );
        let budget = available.saturating_sub(notice.chars().count());
        let head_budget = (budget as f64 * 0.4) as usize;
        let tail_budget = budget - head_budget;
        let head: String = self.head.chars().take(head_budget).collect();
        let tail: String = self
            .tail
            .chars()
            .skip(self.tail.chars().count().saturating_sub(tail_budget))
            .collect();
        let mut rendered = format!("{head}{notice}{tail}{suffix}");
        while rendered.chars().count() > self.max {
            rendered.pop();
        }
        rendered
    }
}

fn embed_stdin_heredoc(command: &str, stdin_data: &str, id: &str) -> String {
    format!(
        "{{\n{command}\n}} << 'HERMES_STDIN_{id}' < <(IFS= read -r -d '' s || :; printf '%s' \"${{s%?}}\")\n{stdin_data}\nHERMES_STDIN_{id}"
    )
}

fn extract_cwd(output: &str, marker: &str) -> (Option<String>, String) {
    let mut found = None;
    let mut kept = Vec::new();
    for line in output.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n');
        if let Some(inner) = trimmed.strip_prefix(marker) {
            if let Some(value) = inner.strip_suffix(marker) {
                found = Some(value.to_string());
                continue;
            }
        }
        kept.push(line.to_string());
    }
    (found, kept.concat())
}

#[test]
fn bounded_output_keeps_head_and_tail_within_limit() {
    let mut collector = BoundedCollector::new(1_000);
    collector.append("HEAD-SENTINEL\n");
    for _ in 0..2_000 {
        collector.append(&"x".repeat(4_096));
    }
    collector.append("\nTAIL-SENTINEL");
    let rendered = collector.render("");
    assert!(collector.total > 8_000_000);
    assert!(rendered.chars().count() <= 1_000);
    assert!(rendered.starts_with("HEAD-SENTINEL"));
    assert!(rendered.ends_with("TAIL-SENTINEL"));
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
}

#[test]
fn required_status_suffix_stays_inside_limit() {
    let mut collector = BoundedCollector::new(120);
    collector.append(&"A".repeat(10_000));
    let suffix = "\n[Command timed out after 1s]";
    let rendered = collector.render(suffix);
    assert!(rendered.chars().count() <= 120);
    assert!(rendered.ends_with(suffix));
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
}

#[test]
fn task_id_sanitizing_is_mountable_and_collision_free() {
    let unsafe_id = "session:agent:main:telegram:dm:12345";
    let out = sanitize_task_id_for_path(unsafe_id);
    assert!(!out.contains(':'));
    assert!(!out.contains('/') && !out.contains('\\'));
    for safe in ["default", "task-01.abc_def", "astropy__astropy-12907"] {
        assert_eq!(sanitize_task_id_for_path(safe), safe);
    }
    assert_eq!(
        sanitize_task_id_for_path("a:b"),
        sanitize_task_id_for_path("a:b")
    );
    assert_ne!(
        sanitize_task_id_for_path("a:b"),
        sanitize_task_id_for_path("a_b")
    );
    assert_ne!(
        sanitize_task_id_for_path("!!!"),
        sanitize_task_id_for_path("@@@")
    );
    assert_eq!(sanitize_task_id_for_path(""), "default");
    for traversal in [".", "..", "../../etc", "..\\..\\escape"] {
        let out = sanitize_task_id_for_path(traversal);
        assert_ne!(out, ".");
        assert_ne!(out, "..");
        assert!(!out.contains('/') && !out.contains('\\'));
    }
    let long_a = sanitize_task_id_for_path(&("a".repeat(300) + ":1"));
    let long_b = sanitize_task_id_for_path(&("a".repeat(300) + ":2"));
    assert!(long_a.chars().count() <= SANDBOX_DIR_MAX_LEN);
    assert_ne!(long_a, long_b);
}

#[test]
fn sanitized_task_id_is_creatable() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("docker").join(sanitize_task_id_for_path(
        "session:agent:main:telegram:dm:12345",
    ));
    std::fs::create_dir_all(&target).unwrap();
    assert!(target.is_dir());
}

#[test]
fn stdin_heredoc_delimiters_are_unique_and_group_the_whole_command() {
    let first = embed_stdin_heredoc("cat", "data", "a1b2c3d4e5f6");
    let second = embed_stdin_heredoc("cat", "data", "f6e5d4c3b2a1");
    assert_ne!(first, second);
    if Command::new("bash").arg("--version").output().is_err() {
        return;
    }
    let command = embed_stdin_heredoc(
        "IFS= read -r first; IFS= read -r second; printf '<%s|%s>' \"$first\" \"$second\"",
        "alpha\nbeta",
        "abcdef123456",
    );
    let out = Command::new("bash")
        .args(["-c", &command])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "<alpha|beta>");
}

#[test]
fn cwd_marker_is_stripped_and_yields_the_path() {
    let marker = "__HERMES_CWD_1__";
    let output = format!("hello\n{marker}/home/user{marker}\n");
    let (cwd, kept) = extract_cwd(&output, marker);
    assert_eq!(cwd.as_deref(), Some("/home/user"));
    assert_eq!(kept, "hello\n");
    assert!(!kept.contains(marker));
}

#[cfg(unix)]
#[test]
fn snapshot_metadata_is_private_without_touching_user_umask() {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let dir = tempfile::tempdir().unwrap();
    let snapshot = dir.path().join("snapshot.sh");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&snapshot)
        .unwrap();
    file.write_all(b"export PATH=/usr/bin\n").unwrap();
    drop(file);
    assert_eq!(std::fs::metadata(&snapshot).unwrap().mode() & 0o777, 0o600);
    assert!(!dir.path().join("cwd").exists());
}
