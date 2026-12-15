//! Durability and recovery hardening tests for `hermes-batch` trajectories
//! (vibe.md V16, tasks 161–170).
//!
//! These tests exercise the real public trajectory APIs — [`Trajectory`],
//! [`Trajectory::write_atomic`], [`Trajectory::read`], [`Trajectory::from_json`],
//! [`Trajectory::to_json`], [`Trajectory::redact_secrets`] — against real files
//! in temp dirs. No mocks of the code under test, no network.
//!
//! Guarantees pinned here, and the limits they document (task 170):
//!
//! - Atomic replace (task 161): `write_atomic` stages a `<path>.tmp` sibling
//!   and renames it over the target, so a trajectory file always holds exactly
//!   one whole document — the last write wins, nothing is appended.
//! - No torn files (task 168): because of that rename, two sequential writers
//!   to one path leave the second writer's complete document, never a mixture.
//! - Torn records (task 162): a file cut off mid-record is rejected with a
//!   typed error and is never silently repaired. (Today a torn tail is
//!   [`TrajectoryError::Corrupt`]; JSON that parses but is not a trajectory is
//!   [`TrajectoryError::InvalidFormat`].)
//! - Size cap (tasks 163, 166): a trajectory whose serialization exceeds
//!   `MAX_TRAJECTORY_BYTES` must fail with the typed `TooLarge` marker that
//!   reports the offending size — the truncation marker IS the typed error —
//!   while a payload at, or one byte under, the cap must pass. The oversize
//!   and boundary tests pin this hardening contract and stay red until the
//!   cap lands (they are the executable spec for tasks 163 and 166).
//! - Redaction (tasks 164, 165): tool-arg JSON and provider URLs are scrubbed
//!   to `[REDACTED]` before anything reaches disk. The userinfo-URL test
//!   (`https://user:pass@host`) likewise pins the task-165 contract and stays
//!   red until userinfo scrubbing lands.
//! - Version pinning (task 167): only [`TRAJECTORY_FORMAT_VERSION`] parses;
//!   anything else is [`TrajectoryError::InvalidFormat`]. (A content checksum
//!   does not exist yet; the version half of task 167 is what is testable.)
//! - Replay stability (task 169): `read -> to_json -> from_json -> to_json`
//!   is byte-identical, so re-serializing a recovered trajectory never
//!   mutates it.
//!
//! Limits still open after V16 (documented per task 170): concurrent-writer
//! *rejection* (task 168's stronger lock contract) and a content checksum
//! (task 167's other half) are not yet implemented and are not asserted
//! beyond what the current APIs can express.
//!
//! Red until the hardening lands: [`oversize_trajectory_returns_the_typed_too_large_marker_with_its_size`],
//! [`redact_secrets_scrubs_userinfo_credentials_from_provider_urls`],
//! [`size_cap_boundary_at_cap_passes_and_one_byte_over_is_too_large`].
//! Everything else is green against the current implementation.

use std::fs;
use std::path::{Path, PathBuf};

use hermes_batch::{Trajectory, TrajectoryError, TRAJECTORY_FORMAT_VERSION};

// ---------------------------------------------------------------------------
// Static fixtures (no secrets here that matter — the planted "secrets" below
// are fake, single-purpose test values).
// ---------------------------------------------------------------------------

/// A complete, valid v1 trajectory with a message and a tool call.
const FIXTURE_A: &str = r#"{"format_version":1,"id":"hard-161-a","prompt":"first run","events":[{"message":{"role":"user","content":"hello from a"}},{"tool_call":{"name":"search","args_json":"{\"q\":\"alpha\"}"}}],"outcome":"done","usage":{"input_tokens":3,"output_tokens":5}}"#;

/// A different valid v1 trajectory, used as the second writer over FIXTURE_A.
const FIXTURE_B: &str = r#"{"format_version":1,"id":"hard-161-b","prompt":"second run","events":[{"message":{"role":"assistant","content":"reply from b"}}],"outcome":{"failed":"boom"}}"#;

/// A file torn mid-record: a valid trajectory cut off inside the event list.
/// Never parses; must never be silently repaired into "some" trajectory.
const FIXTURE_TORN: &str = r#"{"format_version":1,"id":"hard-162","prompt":"first run","events":[{"message":{"role":"user","content":"hello from a"}},{"tool"#;

/// Parses as JSON but is not a trajectory (missing prompt/events/outcome).
const FIXTURE_SHAPE_BROKEN: &str = r#"{"format_version":1,"id":"hard-162"}"#;

/// A tool call whose args_json carries a planted credential.
const FIXTURE_REDACT_ARGS: &str = r#"{"format_version":1,"id":"hard-164","prompt":"run the lookup","events":[{"tool_call":{"name":"vault_lookup","args_json":"{\"url\":\"https://api.example.dev/v1\",\"api_key\":\"AKIAIOSFODNN7EXAMPLE\",\"query\":\"find trajectories\"}"}}],"outcome":"done"}"#; // secret-scan: allow (AWS docs example key, planted fake)

/// A provider URL with a credential in the query string.
const FIXTURE_URL_QUERY_SECRET: &str = r#"{"format_version":1,"id":"hard-165","prompt":"call the relay","events":[{"tool_call":{"name":"http_post","args_json":"{\"url\":\"https://relay.provider.dev/v1/messages?api_key=sekritvalue123&model=hermes\"}"}}],"outcome":"done"}"#;

/// A provider URL with userinfo credentials (`user:pass@host`).
const FIXTURE_URL_USERINFO_SECRET: &str = r#"{"format_version":1,"id":"hard-165b","prompt":"connect to the warehouse","events":[{"tool_call":{"name":"db_connect","args_json":"{\"url\":\"https://alice:s3cret-pw@db.internal.provider.dev:5432/prod\"}"}}],"outcome":"done"}"#;

/// A small valid trajectory whose `prompt` is a pad marker; sized up by
/// [`trajectory_of_total_length`] for the byte-boundary tests.
const FIXTURE_PADABLE: &str = r#"{"format_version":1,"id":"hard-166","prompt":"PADMARKER","events":[{"tool_call":{"name":"fill","args_json":"{\"n\":1}"}}],"outcome":"done"}"#;

/// Version mismatches for task 167.
const FIXTURE_V99: &str =
    r#"{"format_version":99,"id":"hard-167","prompt":"v too high","events":[],"outcome":"done"}"#;
const FIXTURE_V_STR: &str =
    r#"{"format_version":"1","id":"hard-167","prompt":"v as string","events":[],"outcome":"done"}"#;
const FIXTURE_V0: &str =
    r#"{"format_version":0,"id":"hard-167","prompt":"v zero","events":[],"outcome":"done"}"#;

// ---------------------------------------------------------------------------
// Helpers (thin convenience only — all real behavior is the crate's).
// ---------------------------------------------------------------------------

/// Parse a fixture through the real reader; fixtures must always be valid.
fn traj_from(json: &str) -> Trajectory {
    Trajectory::from_json(json).expect("fixture must parse as a v1 trajectory")
}

/// True when `write_atomic`'s `<path>.tmp` staging file was left behind.
fn tmp_leftover(path: &Path) -> bool {
    PathBuf::from(format!("{}.tmp", path.display())).exists()
}

/// A trajectory whose real serialization is exactly `target_len` bytes:
/// the pad marker in [`FIXTURE_PADABLE`]'s prompt is replaced by padding,
/// then verified against the actual `to_json()` length.
fn trajectory_of_total_length(target_len: usize) -> Trajectory {
    let base = traj_from(FIXTURE_PADABLE);
    let base_len = base.to_json().len();
    assert!(
        target_len >= base_len,
        "requested size {target_len} is below the fixture's own {base_len} bytes"
    );
    // The pad replaces the 9-byte "PADMARKER" marker, so add those 9 back.
    let pad = target_len - base_len + "PADMARKER".len();
    let json = FIXTURE_PADABLE.replace("PADMARKER", &"p".repeat(pad));
    let t = Trajectory::from_json(&json).expect("padded fixture must parse");
    assert_eq!(
        t.to_json().len(),
        target_len,
        "padding arithmetic must hit the requested size exactly"
    );
    t
}

// ---------------------------------------------------------------------------
// Task 161 — append-only writes are actually atomic replaces.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 161: writing twice to one path must REPLACE the file with
/// the last write, not append to it.
#[test]
fn write_atomic_replaces_file_with_the_last_write_instead_of_appending() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("trajectory.json");

    let first = traj_from(FIXTURE_A);
    first.write_atomic(&path).expect("first write must succeed");
    let first_bytes = fs::read(&path).expect("file must exist after first write");
    assert_eq!(
        first_bytes,
        first.to_json().as_bytes(),
        "after the first write the file is exactly that trajectory"
    );

    let second = traj_from(FIXTURE_B);
    second
        .write_atomic(&path)
        .expect("second write must succeed");
    let second_bytes = fs::read(&path).expect("file must exist after second write");

    // The file's content is the LAST write, byte for byte.
    assert_eq!(
        second_bytes,
        second.to_json().as_bytes(),
        "the file must contain exactly the last write"
    );
    assert_ne!(
        second_bytes, first_bytes,
        "the second write must actually replace the first"
    );

    // Nothing of the first write survives: no appended tail, no concatenation.
    let on_disk = String::from_utf8(second_bytes).expect("trajectory files are UTF-8");
    assert!(
        !on_disk.contains("hard-161-a"),
        "the first write must not survive in the file"
    );
    assert_eq!(
        on_disk.len(),
        second.to_json().len(),
        "the file must hold exactly one trajectory, not a concatenation"
    );

    // And the replaced file still reads back as the last write.
    assert_eq!(Trajectory::read(&path).expect("read back"), second);
    assert!(
        !tmp_leftover(&path),
        "write_atomic must not leave its temp file behind"
    );
}

// ---------------------------------------------------------------------------
// Task 162 — torn final records are rejected, never silently repaired.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 162: a file torn mid-record must be rejected with a typed
/// error. It must never come back as Ok, and never be reported as a plain
/// I/O error.
///
/// Today a torn tail is `TrajectoryError::Corrupt` (vibe.md V2 task 28: the
/// bytes are not JSON); task 162's hardening may reclassify a detectable torn
/// record as `InvalidFormat`. The invariant this test pins is the one that
/// matters: rejected, typed, never silently repaired.
#[test]
fn torn_final_record_is_rejected_and_never_silently_repaired() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("torn.json");
    fs::write(&path, FIXTURE_TORN).expect("write torn bytes");

    let err = Trajectory::read(&path)
        .expect_err("a torn final record must be rejected, never silently repaired");
    assert!(
        matches!(
            &err,
            TrajectoryError::Corrupt(_) | TrajectoryError::InvalidFormat(_)
        ),
        "a torn record must be a typed parse rejection, got: {err:?}"
    );

    // JSON that parses but is not a trajectory is InvalidFormat, exactly.
    assert!(matches!(
        Trajectory::from_json(FIXTURE_SHAPE_BROKEN),
        Err(TrajectoryError::InvalidFormat(_))
    ));

    // Non-JSON garbage is rejected too.
    assert!(Trajectory::from_json("<<torn: not json at all>>").is_err());
}

// ---------------------------------------------------------------------------
// Task 163 — the truncation marker IS the typed error.
// ---------------------------------------------------------------------------
// PINNED HARDENING CONTRACT (red until tasks 163/166 land):
//   * `hermes_batch::MAX_TRAJECTORY_BYTES` is re-exported next to
//     `TRAJECTORY_FORMAT_VERSION` in the crate root;
//   * `Trajectory::to_json_capped(&self) -> Result<String, TrajectoryError>`
//     returns `Err(TrajectoryError::TooLarge { size, max })` when the
//     serialization exceeds the cap, carrying the offending size;
//   * `write_atomic` refuses to write an oversize trajectory with the same
//     marker, leaving the previous file intact and no temp file behind.

/// vibe.md V16 task 163: a trajectory larger than MAX_TRAJECTORY_BYTES must
/// fail with `TrajectoryError::TooLarge` reporting the size — both on
/// serialization and on write — and must never reach disk.
#[test]
fn oversize_trajectory_returns_the_typed_too_large_marker_with_its_size() {
    let max = hermes_batch::MAX_TRAJECTORY_BYTES;
    let big = trajectory_of_total_length(max + 1);
    assert!(
        big.to_json().len() > max,
        "the fixture must actually exceed the cap"
    );

    // Serialization carries the typed truncation marker with the size.
    match big.to_json_capped() {
        Err(TrajectoryError::TooLarge {
            size,
            max: reported_max,
        }) => {
            assert_eq!(reported_max, max, "the marker carries the cap");
            assert_eq!(
                size,
                big.to_json().len(),
                "the marker carries the offending size"
            );
            assert!(size > max);
        }
        other => panic!("expected TooLarge for an oversize trajectory, got {other:?}"),
    }

    // Writing refuses the same way and leaves the previous file intact.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("oversize.json");
    let small = traj_from(FIXTURE_A);
    small
        .write_atomic(&path)
        .expect("the small trajectory must write fine");

    match big.write_atomic(&path) {
        Err(TrajectoryError::TooLarge { .. }) => {}
        other => {
            panic!("oversize write_atomic must return the typed TooLarge marker, got {other:?}")
        }
    }
    assert_eq!(
        Trajectory::read(&path).expect("previous file must survive"),
        small,
        "a rejected oversize write must leave the previous trajectory intact"
    );
    assert!(
        !tmp_leftover(&path),
        "a rejected write must not leave a temp file behind"
    );
}

// ---------------------------------------------------------------------------
// Task 164 — tool arguments are redacted before writing.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 164: `redact_secrets` scrubs secret-looking values inside
/// tool-arg JSON (`api_key=...` / `"api_key":"..."` in `args_json`) and the
/// redacted trajectory is what reaches disk.
#[test]
fn redact_secrets_scrubs_planted_secrets_inside_tool_arg_json() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("redacted.json");

    let mut t = traj_from(FIXTURE_REDACT_ARGS);
    let n = t.redact_secrets();
    assert_eq!(n, 1, "exactly the planted api_key value must be redacted");

    let dump = t.to_json();
    assert!(
        !dump.contains("AKIAIOSFODNN7EXAMPLE"), // secret-scan: allow (AWS docs example key, planted fake)
        "the planted credential must be gone: {dump}"
    );
    assert!(
        dump.contains("[REDACTED]"),
        "the scrub marker must be present"
    );
    assert!(
        dump.contains("find trajectories"),
        "non-secret argument values must survive"
    );
    assert!(
        dump.contains("https://api.example.dev/v1"),
        "the non-secret parts of the URL must survive"
    );

    // Redaction happens BEFORE writing: the file on disk is already clean.
    t.write_atomic(&path)
        .expect("the redacted trajectory must write");
    let reread = Trajectory::read(&path).expect("the redacted file must read back");
    let on_disk = reread.to_json();
    assert!(!on_disk.contains("AKIAIOSFODNN7EXAMPLE")); // secret-scan: allow (AWS docs example key, planted fake)
    assert!(on_disk.contains("[REDACTED]"));
}

// ---------------------------------------------------------------------------
// Task 165 — provider URLs and credentials are redacted.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 165 (query-string half, green today): a credential in a
/// provider URL's query string is redacted in place; the URL and its
/// non-credential parameters survive.
#[test]
fn redact_secrets_scrubs_credentials_from_provider_url_query_strings() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("url-query.json");

    let mut t = traj_from(FIXTURE_URL_QUERY_SECRET);
    let n = t.redact_secrets();
    assert_eq!(n, 1, "exactly the api_key query parameter must be redacted");

    let dump = t.to_json();
    assert!(
        !dump.contains("sekritvalue123"),
        "the credential must be gone: {dump}"
    );
    assert!(
        dump.contains("api_key=[REDACTED]"),
        "the credential must be redacted in place, keeping the parameter name"
    );
    assert!(
        dump.contains("model=hermes"),
        "non-credential query parameters must survive"
    );
    assert!(
        dump.contains("https://relay.provider.dev/v1/messages"),
        "the URL itself must survive"
    );

    // And nothing secret reaches disk.
    t.write_atomic(&path).expect("redacted write");
    let on_disk = fs::read_to_string(&path).expect("read back raw");
    assert!(!on_disk.contains("sekritvalue123"));
}

/// vibe.md V16 task 165 (userinfo half, PINNED — red until the hardening
/// lands): credentials embedded as `https://user:pass@host` in a provider URL
/// must not survive redaction. Today's scrubber only recognizes `key=value`
/// pairs, so the password currently survives; this test is the contract for
/// task 165 and goes green once userinfo scrubbing is implemented.
#[test]
fn redact_secrets_scrubs_userinfo_credentials_from_provider_urls() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("url-userinfo.json");

    let mut t = traj_from(FIXTURE_URL_USERINFO_SECRET);
    t.redact_secrets();

    let dump = t.to_json();
    assert!(
        !dump.contains("s3cret-pw"),
        "userinfo credentials must be redacted from provider URLs; got: {dump}"
    );

    // And never reach disk.
    t.write_atomic(&path)
        .expect("the redacted trajectory must write");
    let on_disk = fs::read_to_string(&path).expect("read back raw");
    assert!(!on_disk.contains("s3cret-pw"));
}

// ---------------------------------------------------------------------------
// Task 166 — the maximum trajectory size, at the exact byte boundary.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 166 (same cap as task 163, at the exact boundary): a
/// payload one byte under the cap passes, a payload exactly at the cap
/// passes (the error is for sizes strictly greater than the cap), and a
/// payload one byte over fails with `TooLarge { size: max + 1 }`.
#[test]
fn size_cap_boundary_at_cap_passes_and_one_byte_over_is_too_large() {
    let max = hermes_batch::MAX_TRAJECTORY_BYTES;
    let base = traj_from(FIXTURE_PADABLE);
    assert!(
        base.to_json().len() < max,
        "the unpadded fixture must fit under the cap for this test to be meaningful"
    );

    // One byte UNDER the cap passes.
    let under = trajectory_of_total_length(max - 1);
    assert_eq!(under.to_json().len(), max - 1);
    under
        .to_json_capped()
        .expect("a payload just under the cap must pass");

    // Exactly AT the cap passes (TooLarge is for sizes strictly over it).
    let at = trajectory_of_total_length(max);
    assert_eq!(at.to_json().len(), max);
    at.to_json_capped()
        .expect("a payload exactly at the cap must pass");
    let dir = tempfile::tempdir().expect("temp dir");
    let at_path = dir.path().join("at-cap.json");
    at.write_atomic(&at_path)
        .expect("an at-cap write must succeed");
    assert_eq!(
        Trajectory::read(&at_path).expect("at-cap file must read back"),
        at
    );

    // One byte OVER the cap fails with the size reported.
    let over = trajectory_of_total_length(max + 1);
    assert_eq!(over.to_json().len(), max + 1);
    match over.to_json_capped() {
        Err(TrajectoryError::TooLarge {
            size,
            max: reported_max,
        }) => {
            assert_eq!(size, max + 1, "the marker reports the exact over-cap size");
            assert_eq!(reported_max, max);
        }
        other => panic!("expected TooLarge one byte over the cap, got {other:?}"),
    }
    let over_path = dir.path().join("over-cap.json");
    match over.write_atomic(&over_path) {
        Err(TrajectoryError::TooLarge { .. }) => {}
        other => panic!("expected the write to refuse one byte over the cap, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Task 167 — a version mismatch is rejected.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 167 (version half): only [`TRAJECTORY_FORMAT_VERSION`]
/// parses. An unknown version — higher, zero, or not even a number — is
/// [`TrajectoryError::InvalidFormat`], through `from_json` and through the
/// file-based `read` alike. (A content checksum does not exist yet; see the
/// module docs for that open limit.)
#[test]
fn from_json_rejects_a_wrong_format_version_as_invalid_format() {
    // Unknown version, with a message that names the field.
    match Trajectory::from_json(FIXTURE_V99) {
        Err(TrajectoryError::InvalidFormat(msg)) => {
            assert!(
                msg.contains("format_version"),
                "the error must name the offending field, got: {msg}"
            );
        }
        other => panic!("expected InvalidFormat for version 99, got {other:?}"),
    }

    // Version 0 and a non-numeric version are equally rejected.
    assert!(matches!(
        Trajectory::from_json(FIXTURE_V0),
        Err(TrajectoryError::InvalidFormat(_))
    ));
    assert!(matches!(
        Trajectory::from_json(FIXTURE_V_STR),
        Err(TrajectoryError::InvalidFormat(_))
    ));

    // The file-based reader rejects the same file.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("v99.json");
    fs::write(&path, FIXTURE_V99).expect("write version-mismatched bytes");
    assert!(matches!(
        Trajectory::read(&path),
        Err(TrajectoryError::InvalidFormat(_))
    ));

    // Positive control: the CURRENT version constant is accepted, tying the
    // rejection to the version mismatch and not to the fixture shape.
    let current = format!(
        r#"{{"format_version":{TRAJECTORY_FORMAT_VERSION},"id":"hard-167-ok","prompt":"current version","events":[],"outcome":"done"}}"#
    );
    assert!(
        Trajectory::from_json(&current).is_ok(),
        "the current format version must keep parsing"
    );
}

// ---------------------------------------------------------------------------
// Task 168 — concurrent writers end last-writer-wins, no torn file.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 168: two writers to the same path are serialized by the
/// temp-file + rename in `write_atomic`, so the final file is the last
/// writer's complete document — never a mixture of both. The ordering
/// decides, in both directions.
///
/// (Task 168's stronger contract — actively rejecting concurrent writers via
/// a lock — is not implemented yet; a rejection can only add errors, never
/// torn bytes, so this no-tearing invariant stays valid under either regime.)
#[test]
fn two_writers_to_one_path_end_last_write_wins_with_no_torn_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("contested.json");
    let a = traj_from(FIXTURE_A);
    let b = traj_from(FIXTURE_B);

    // A then B: B wins.
    a.write_atomic(&path).expect("writer A");
    b.write_atomic(&path).expect("writer B");
    assert_eq!(
        Trajectory::read(&path).expect("the file must always be a whole trajectory"),
        b,
        "the last writer's document wins"
    );
    assert_eq!(
        fs::read(&path).expect("raw bytes"),
        b.to_json().as_bytes(),
        "the final file is exactly one write, not a mixture"
    );

    // B then A: A wins — the ordering decides, not the write count.
    b.write_atomic(&path).expect("writer B");
    a.write_atomic(&path).expect("writer A");
    assert_eq!(
        Trajectory::read(&path).expect("the file must always be a whole trajectory"),
        a,
        "the last writer's document wins in the other order too"
    );
    assert_eq!(
        fs::read(&path).expect("raw bytes"),
        a.to_json().as_bytes(),
        "the final file is exactly one write, not a mixture"
    );

    assert!(
        !tmp_leftover(&path),
        "the losing writer must not leave a temp file behind"
    );
}

// ---------------------------------------------------------------------------
// Task 169 — replay is idempotent.
// ---------------------------------------------------------------------------

/// vibe.md V16 task 169: `read -> to_json -> from_json -> to_json` is
/// byte-identical — re-serializing a recovered trajectory never mutates it,
/// so replaying a trajectory is idempotent.
#[test]
fn replay_read_to_json_from_json_to_json_is_byte_identical() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("replay.json");

    let original = traj_from(FIXTURE_A);
    original
        .write_atomic(&path)
        .expect("the original write must succeed");

    let t1 = Trajectory::read(&path).expect("first recovery");
    let j1 = t1.to_json();
    assert_eq!(
        fs::read(&path).expect("raw bytes"),
        j1.as_bytes(),
        "the file on disk equals the serialization of what was read"
    );

    let t2 = Trajectory::from_json(&j1).expect("replay 1");
    let j2 = t2.to_json();
    assert_eq!(
        j1, j2,
        "read -> to_json -> from_json -> to_json must be byte-identical"
    );

    let t3 = Trajectory::from_json(&j2).expect("replay 2");
    assert_eq!(t3, t1, "the value must survive replay unchanged");
    let j3 = t3.to_json();
    assert_eq!(j2, j3, "a third serialization must stay byte-identical");
}
