//! Parity tests for `gateway/session_images.py` @ a6d60ed, mirroring
//! `tests/gateway/test_session_images.py` and
//! `tests/gateway/test_session_images_profile.py` at the handler seam.
//!
//! The authority's `session:submit` verdict and the served profile-name→home
//! map are passed as data: `gateway/session_authority` and
//! `hermes_cli.profiles` are not ported yet, so this suite cannot construct a
//! live authority. Everything the module itself owns — param/ref validation,
//! subscription gate, profile selector, base64 decode, ext sniff, private
//! staging and the result shape — is exercised through the real path.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};

use hermes_gateway::session_images::{
    attach_bytes, AttachConnection, AuthorityRefusal, ATTACH_BYTES_MAX_BYTES,
};

const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl2nL8AAAAASUVORK5CYII=";

fn png() -> Vec<u8> {
    STANDARD.decode(PNG_B64).unwrap()
}

fn params(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect()
}

fn base_params() -> Map<String, Value> {
    params(&[
        ("session_id", json!("s")),
        ("content_base64", json!(PNG_B64)),
        ("filename", json!("../../shot.png")),
    ])
}

#[test]
fn authorized_upload_stages_exact_private_bytes() {
    let td = tempfile::TempDir::new().unwrap();
    let subs = BTreeSet::from(["s".to_string()]);
    let profiles = BTreeMap::new();
    let connection = AttachConnection {
        profile_id: td.path(),
        subscriptions: &subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };

    let first = attach_bytes(&json!("s"), &base_params(), &connection).unwrap();
    assert_eq!(first.path.parent(), Some(td.path().join("cache/images").as_path()));
    assert_eq!(fs::read(&first.path).unwrap(), png());
    assert_eq!(first.mime, "image/png");
    assert_eq!(first.bytes, png().len());
    assert_eq!(
        first.name,
        first.path.file_name().unwrap().to_string_lossy().into_owned()
    );
    assert_eq!(first.text, format!("[User attached image: {}]", first.name));
    assert!(first.attached);
    assert_eq!(first.count, 1);
    assert_eq!(first.remainder, "");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&first.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let json = first.to_json();
    assert_eq!(json["attached"], json!(true));
    assert_eq!(json["path"], json!(first.path.to_string_lossy()));
    assert_eq!(json["mime"], json!("image/png"));
    assert_eq!(json["name"], json!(first.name));
    assert_eq!(json["count"], json!(1));
    assert_eq!(json["remainder"], json!(""));
    assert_eq!(json["text"], json!(first.text));
    assert_eq!(json["bytes"], json!(png().len()));

    let second = attach_bytes(&json!("s"), &base_params(), &connection).unwrap();
    assert_ne!(second.path, first.path);
    assert_eq!(fs::read_dir(td.path().join("cache/images")).unwrap().count(), 2);
}

#[test]
fn upload_requires_subscription_and_submit_authority() {
    let td = tempfile::TempDir::new().unwrap();
    let empty_subs = BTreeSet::new();
    let profiles = BTreeMap::new();
    let unsubscribed = AttachConnection {
        profile_id: td.path(),
        subscriptions: &empty_subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };
    assert_eq!(
        attach_bytes(&json!("s"), &base_params(), &unsubscribed).unwrap_err(),
        AuthorityRefusal::PermissionDenied
    );

    let subs = BTreeSet::from(["s".to_string()]);
    let unauthorized = AttachConnection {
        profile_id: td.path(),
        subscriptions: &subs,
        submit_authorized: false,
        profile_homes: &profiles,
    };
    assert_eq!(
        attach_bytes(&json!("s"), &base_params(), &unauthorized).unwrap_err(),
        AuthorityRefusal::PermissionDenied
    );
    assert!(!td.path().join("cache/images").exists());
}

#[test]
fn profile_selector_names_owner_home_or_is_refused() {
    let td = tempfile::TempDir::new().unwrap();
    let subs = BTreeSet::from(["s".to_string()]);
    let profiles = BTreeMap::from([
        ("ops".to_string(), td.path().to_path_buf()),
        (
            "other".to_string(),
            td.path().join("profiles").join("other"),
        ),
    ]);
    let connection = AttachConnection {
        profile_id: td.path(),
        subscriptions: &subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };

    let with = |profile: &str| {
        let mut p = base_params();
        p.insert("profile".to_string(), json!(profile));
        p
    };
    assert_eq!(
        attach_bytes(&json!("s"), &with("ops"), &connection)
            .unwrap()
            .mime,
        "image/png"
    );
    assert_eq!(
        attach_bytes(&json!("s"), &with(""), &connection)
            .unwrap()
            .mime,
        "image/png"
    );
    assert_eq!(
        attach_bytes(&json!("s"), &with("other"), &connection).unwrap_err(),
        AuthorityRefusal::ProfileMismatch
    );
    assert_eq!(
        attach_bytes(&json!("s"), &with("missing"), &connection).unwrap_err(),
        AuthorityRefusal::ProfileMismatch
    );
    assert_eq!(
        fs::read_dir(td.path().join("cache/images")).unwrap().count(),
        2
    );
}

#[test]
fn invalid_params_refused_before_any_write() {
    let td = tempfile::TempDir::new().unwrap();
    let subs = BTreeSet::from(["s".to_string()]);
    let profiles = BTreeMap::new();
    let connection = AttachConnection {
        profile_id: td.path(),
        subscriptions: &subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };

    let oversized = "A".repeat(4 * ((ATTACH_BYTES_MAX_BYTES + 2) / 3) + 1);
    let bad_bmp = STANDARD.encode(b"BMbad");
    let mut cases: Vec<(Value, Map<String, Value>)> = vec![
        (json!(""), base_params()),
        (json!(["s"]), base_params()),
        (json!(null), base_params()),
    ];
    for (key, value) in [
        ("profile_home", json!(td.path().join("wrong-home").to_string_lossy())),
        ("content_base64", json!("not base64")),
        ("content_base64", json!("")),
        ("content_base64", json!(oversized)),
        ("filename", json!("bad.bmp")),
        ("filename", json!("bad.svg")),
        ("filename", json!(7)),
    ] {
        let mut p = base_params();
        p.insert(key.to_string(), value);
        cases.push((json!("s"), p));
    }
    let mut p = base_params();
    p.insert("content_base64".to_string(), json!(bad_bmp));
    p.insert("filename".to_string(), json!(""));
    cases.push((json!("s"), p));

    for (session_id, p) in cases {
        assert_eq!(
            attach_bytes(&session_id, &p, &connection).unwrap_err(),
            AuthorityRefusal::InvalidParams,
            "params: {p:?}"
        );
    }
    assert!(!td.path().join("cache/images").exists());
    assert!(!td.path().join("wrong-home/cache/images").exists());
}

#[test]
fn staging_io_failure_is_storage_unavailable() {
    let td = tempfile::TempDir::new().unwrap();
    let blocker = td.path().join("not-a-directory");
    fs::write(&blocker, b"occupied").unwrap();
    let subs = BTreeSet::from(["s".to_string()]);
    let profiles = BTreeMap::new();
    let connection = AttachConnection {
        profile_id: &blocker,
        subscriptions: &subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };
    assert_eq!(
        attach_bytes(&json!("s"), &base_params(), &connection).unwrap_err(),
        AuthorityRefusal::StorageUnavailable
    );
}

#[test]
fn ext_hint_and_magic_bytes_select_allowed_extensions() {
    let td = tempfile::TempDir::new().unwrap();
    let subs = BTreeSet::from(["s".to_string()]);
    let profiles = BTreeMap::new();
    let connection = AttachConnection {
        profile_id: td.path(),
        subscriptions: &subs,
        submit_authorized: true,
        profile_homes: &profiles,
    };

    // ext is used only when filename is absent/empty; leading dots and case
    // are normalized like upstream's strip/lower/lstrip.
    let hinted = params(&[
        ("session_id", json!("s")),
        ("content_base64", json!(PNG_B64)),
        ("ext", json!("..PNG")),
    ]);
    let result = attach_bytes(&json!("s"), &hinted, &connection).unwrap();
    assert_eq!(result.mime, "image/png");
    assert!(result.name.ends_with(".png"));

    // A data:image wrapper and inline whitespace are stripped before decode.
    let wrapped = format!("data:image/png;base64,\n{PNG_B64}");
    let from_data = params(&[
        ("session_id", json!("s")),
        ("data", json!(wrapped)),
        ("filename", json!("shot.jpeg")),
    ]);
    let result = attach_bytes(&json!("s"), &from_data, &connection).unwrap();
    assert_eq!(result.mime, "image/jpeg");
    assert_eq!(fs::read(&result.path).unwrap(), png());

    let magic_cases: &[(&[u8], &str)] = &[
        (b"\xff\xd8\xff\xe0\x00\x10JFIF", "image/jpeg"),
        (b"GIF89a1234567890", "image/gif"),
        (b"RIFF0000WEBPVP8 ", "image/webp"),
    ];
    for (bytes, mime) in magic_cases {
        let p = params(&[
            ("session_id", json!("s")),
            ("content_base64", json!(STANDARD.encode(bytes))),
        ]);
        let result = attach_bytes(&json!("s"), &p, &connection).unwrap();
        assert_eq!(result.mime, *mime);
        assert_eq!(fs::read(&result.path).unwrap().as_slice(), *bytes);
    }

    let bmp = params(&[
        ("session_id", json!("s")),
        ("content_base64", json!(STANDARD.encode(b"BMbad"))),
    ]);
    assert_eq!(
        attach_bytes(&json!("s"), &bmp, &connection).unwrap_err(),
        AuthorityRefusal::InvalidParams
    );
}
