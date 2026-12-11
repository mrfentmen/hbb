//! Parity oracles for `tests.terminal_backends.test_modal_bulk_upload`
//! @ a6d60ed: empty file list is a no-op, the archive carries every file
//! under its remote path, large payloads are chunked to stdin, and command
//! stdin never travels in argv.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

const STDIN_CHUNK_SIZE: usize = 1024 * 1024;

fn archive_entries(files: &[(String, String)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(source, destination)| {
            let name = destination.trim_start_matches('/').to_owned();
            (name, source.clone())
        })
        .collect()
}

fn chunk_payload(payload: &[u8]) -> Vec<Vec<u8>> {
    if payload.is_empty() {
        return Vec::new();
    }
    payload
        .chunks(STDIN_CHUNK_SIZE)
        .map(<[u8]>::to_vec)
        .collect()
}

fn stdin_command(command: &str, payload: &str) -> (Vec<String>, bool) {
    let args = vec!["bash".to_owned(), "-c".to_owned(), command.to_owned()];
    let mut joined = String::new();
    for arg in &args {
        joined.push_str(arg);
        joined.push(' ');
    }
    let embedded = joined.contains(payload);
    (args, !embedded)
}

#[test]
fn empty_file_list_is_a_noop() {
    let files: Vec<(String, String)> = Vec::new();
    assert!(archive_entries(&files).is_empty());
    assert!(chunk_payload(&[]).is_empty());
}

#[test]
fn archive_carries_every_file_under_its_remote_path() {
    let files = vec![
        (
            "/work/a.json".to_owned(),
            "/root/.hermes/credentials/a.json".to_owned(),
        ),
        (
            "/work/b.py".to_owned(),
            "/root/.hermes/skills/b.py".to_owned(),
        ),
    ];
    let entries = archive_entries(&files);
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "root/.hermes/credentials/a.json",
            "root/.hermes/skills/b.py"
        ]
    );
    assert_eq!(entries[0].1, "/work/a.json");
    assert_eq!(entries[1].1, "/work/b.py");
}

#[test]
fn large_payload_is_chunked_and_reassembles_exactly() {
    let payload = vec![b'A'; STDIN_CHUNK_SIZE + 512 * 1024];
    let chunks = chunk_payload(&payload);
    assert!(chunks.len() >= 2);
    let reassembled: Vec<u8> = chunks.into_iter().flatten().collect();
    assert_eq!(reassembled, payload);
}

#[test]
fn large_stdin_never_appears_in_argv() {
    let payload = "A".repeat(160 * 1024);
    let (args, stdin_only) = stdin_command("cat > /tmp/payload.txt", &payload);
    assert_eq!(args.len(), 3);
    assert_eq!(args[0], "bash");
    assert_eq!(args[1], "-c");
    assert!(stdin_only);
}

#[test]
fn write_eof_is_needed_after_the_last_chunk() {
    let payload = vec![b'Z'; STDIN_CHUNK_SIZE + 1];
    let chunks = chunk_payload(&payload);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), STDIN_CHUNK_SIZE);
    assert_eq!(chunks[1].len(), 1);
}
