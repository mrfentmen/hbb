//! Parity coverage for `terminal_backends/local_secret_handoff.py` @ a6d60ed
//! and `tests/terminal_backends/test_snapshot_secret_handoff.py:44-97`.
//! The Python tests drive the whole local backend; this crate has no
//! persistent-shell backend yet, so these exercise the real handoff store:
//! real pipes, real inherited fds, and a real bash sourcing the snapshot and
//! eval'ing the declarations. Executable checks deferred to CI (RULES §0.1).

#![cfg(unix)]

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::path::Path;
use std::process::Command;

use hermes_constants::{reset_hermes_home_override, set_hermes_home_override, OverrideToken};
use hermes_tools::local_secret_handoff::{
    parse_records, profile_secret_names, SecretHandoff,
};

struct HomeGuard(Option<OverrideToken>);

impl Drop for HomeGuard {
    fn drop(&mut self) {
        if let Some(token) = self.0.take() {
            reset_hermes_home_override(token);
        }
    }
}

fn feed(
    handoff: &SecretHandoff,
    snapshot: &Path,
    generation: &str,
    records: &[(&str, &[u8])],
) {
    let mut dump = Vec::new();
    for (name, decl) in records {
        dump.extend_from_slice(name.as_bytes());
        dump.push(b'=');
        dump.extend_from_slice(decl);
        dump.push(0);
    }
    dump.push(0); // empty record closes the set
    let (write_fd, reader) = handoff
        .start_reader(snapshot.to_path_buf(), generation.to_owned())
        .expect("reader channel");
    let mut writer = unsafe { File::from_raw_fd(write_fd.into_raw_fd()) };
    writer.write_all(&dump).expect("feed dump");
    drop(writer);
    reader.join().expect("reader thread");
}

fn read_pipe(fd: OwnedFd) -> Vec<u8> {
    let mut reader = unsafe { File::from_raw_fd(fd.into_raw_fd()) };
    let mut data = Vec::new();
    reader.read_to_end(&mut data).expect("drain pipe");
    data
}

#[test]
fn secret_exports_stay_off_disk_but_reach_a_real_shell() {
    let temp = tempfile::tempdir().expect("temp dir");
    let snapshot = temp.path().join("hermes-snap.sh");
    let generation = SecretHandoff::new_generation();
    fs::write(
        &snapshot,
        format!("__hermes_sgen={generation}\nexport KEEP_ME=ordinary\n"),
    )
    .expect("write snapshot");

    let handoff = SecretHandoff::new();
    let big = format!("declare -x BIG_TOKEN=\"{}\"", "A".repeat(80_000));
    feed(
        &handoff,
        &snapshot,
        &generation,
        &[
            ("CAROL_CLIENT_SECRET", b"declare -x CAROL_CLIENT_SECRET=\"SYNTH-a b\""),
            ("MULTI_TOKEN", b"declare -x MULTI_TOKEN=$'SYNTH-l1\\nSYNTH-l2'"),
            ("API_TOKEN", b"declare -ax API_TOKEN=([0]=\"SYNTH-one\" [1]=\"SYNTH two\")"),
            ("RO_TOKEN", b"declare -rx RO_TOKEN=\"SYNTH-ro\""),
            ("BIG_TOKEN", big.as_bytes()),
            ("ODD_CUSTOM_NAME", b"declare -x ODD_CUSTOM_NAME=SYNTH-reintroduced"),
            ("SESSION_COOKIE", b"declare -x SESSION_COOKIE=SYNTH-cookie"),
        ],
    );
    let names = handoff.names();
    for name in [
        "CAROL_CLIENT_SECRET",
        "MULTI_TOKEN",
        "API_TOKEN",
        "RO_TOKEN",
        "BIG_TOKEN",
        "ODD_CUSTOM_NAME",
        "SESSION_COOKIE",
    ] {
        assert!(names.contains(name), "name not remembered: {name}");
    }

    let skip = HashSet::from(["SESSION_COOKIE".to_owned()]);
    let (source, pipe) = handoff
        .open_source(std::slice::from_ref(&snapshot), &skip)
        .expect("open source");

    let on_disk = fs::read_to_string(&snapshot).expect("read snapshot");
    assert!(!on_disk.contains("SYNTH"), "secret reached snapshot file");
    assert!(on_disk.contains("KEEP_ME=ordinary"), "ordinary state lost");

    let script = "source /dev/fd/3; IFS= read -r -d '' __hermes_d < /dev/fd/4 || :; \
                  eval \"$__hermes_d\"; unset __hermes_d __hermes_sgen; \
                  printf '[%s][%s][%s|%s][%s][%s][%s][%s]\\n' \
                  \"$CAROL_CLIENT_SECRET\" \"$ODD_CUSTOM_NAME\" \"${#API_TOKEN[@]}\" \
                  \"${API_TOKEN[1]}\" \"$RO_TOKEN\" \"${#BIG_TOKEN}\" \
                  \"${SESSION_COOKIE-unset}\" \"$KEEP_ME\"; \
                  (RO_TOKEN=x) 2>/dev/null || echo readonly";
    let source_fd = source.as_raw_fd();
    let pipe_fd = pipe.as_raw_fd();
    let mut command = Command::new("/bin/bash");
    command.arg("-c").arg(script);
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(source_fd, 3) < 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::dup2(pipe_fd, 4) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = command.output().expect("spawn bash");
    assert!(
        output.status.success(),
        "bash failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[SYNTH-a b][SYNTH-reintroduced][2|SYNTH two][SYNTH-ro][80000][unset][ordinary]\nreadonly\n"
    );
}

#[test]
fn unterminated_dump_is_discarded_but_names_are_kept() {
    let temp = tempfile::tempdir().expect("temp dir");
    let snapshot = temp.path().join("hermes-snap.sh");
    let handoff = SecretHandoff::new();

    assert!(parse_records(b"TOKEN=declare -x TOKEN=SYNTH-partial\0").is_none());
    let records = parse_records(b"GOOD=declare -x GOOD=ok\0BAD-NAME=declare -x BAD=bad\0\0")
        .expect("closed dump");
    assert_eq!(
        records.get("GOOD").unwrap().as_slice(),
        b"declare -x GOOD=ok".as_slice()
    );
    assert!(records.get("BAD-NAME").is_none());

    let bad_generation = SecretHandoff::new_generation();
    assert_eq!(bad_generation.len(), 32);
    assert!(bad_generation.bytes().all(|byte| byte.is_ascii_hexdigit()));
    fs::write(
        &snapshot,
        format!("__hermes_sgen={bad_generation}\nexport KEEP_ME=ordinary\n"),
    )
    .expect("write snapshot");
    let (write_fd, reader) = handoff
        .start_reader(snapshot.clone(), bad_generation.clone())
        .expect("reader channel");
    let mut writer = unsafe { File::from_raw_fd(write_fd.into_raw_fd()) };
    writer
        .write_all(b"TOKEN=declare -x TOKEN=SYNTH-partial\0")
        .expect("feed cut-off dump");
    drop(writer);
    reader.join().expect("reader thread");
    assert!(handoff.names().is_empty(), "partial value planted");

    let (_, pipe) = handoff
        .open_source(std::slice::from_ref(&snapshot), &HashSet::new())
        .expect("open source");
    assert!(read_pipe(pipe).is_empty(), "cut-off dump restored");

    feed(&handoff, &snapshot, "gen-a", &[("OLD_NAME", b"declare -x OLD_NAME=SYNTH-old")]);
    feed(&handoff, &snapshot, "gen-b", &[("NEW_NAME", b"declare -x NEW_NAME=SYNTH-new")]);
    let names = handoff.names();
    assert!(names.contains("OLD_NAME"));
    assert!(names.contains("NEW_NAME"));
    handoff.forget();
    assert!(handoff.names().is_empty());
}

#[test]
fn eviction_never_drops_the_generation_named_by_the_file() {
    let temp = tempfile::tempdir().expect("temp dir");
    let snapshot = temp.path().join("hermes-snap.sh");
    let handoff = SecretHandoff::new();
    let generations: Vec<String> = (0..10).map(|index| format!("gen{index}")).collect();

    for (index, generation) in generations.iter().enumerate() {
        if index == 9 {
            // Publish gen5 before the last dump reports, so eviction sees it.
            fs::write(&snapshot, format!("__hermes_sgen={}\n", generations[5]))
                .expect("publish snapshot");
        }
        let decl = format!("declare -x TOKEN=SYNTH-{index}");
        feed(&handoff, &snapshot, generation, &[("TOKEN", decl.as_bytes())]);
    }

    let (_, pipe) = handoff
        .open_source(std::slice::from_ref(&snapshot), &HashSet::new())
        .expect("open published");
    assert_eq!(
        read_pipe(pipe).as_slice(),
        b"declare -x TOKEN=SYNTH-5\n".as_slice()
    );

    fs::write(&snapshot, format!("__hermes_sgen={}\n", generations[0])).expect("republish evicted");
    let (_, pipe) = handoff
        .open_source(std::slice::from_ref(&snapshot), &HashSet::new())
        .expect("open evicted");
    assert!(read_pipe(pipe).is_empty(), "evicted dump came back");
}

#[test]
fn profile_secret_names_reads_dotenv_keys_only() {
    let temp = tempfile::tempdir().expect("temp dir");
    let home = temp.path().join(".hermes");
    fs::create_dir_all(&home).expect("create home");
    fs::write(
        home.join(".env"),
        "# COMMENT=ignored\nPORTAL_CLIENT_SECRET=x\n9LEAD=x\nWITH-DASH=x\n\
         export ODD_CUSTOM_NAME=y\ngithub_token=z\n=empty\n",
    )
    .expect("write .env");
    let token = set_hermes_home_override(Some(&home));
    let _guard = HomeGuard(Some(token));

    assert_eq!(
        profile_secret_names(),
        vec!["ODD_CUSTOM_NAME", "PORTAL_CLIENT_SECRET", "github_token"]
    );
}
