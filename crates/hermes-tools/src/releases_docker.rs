//! Staged Docker artifact identities and alias publication receipts.
//!
//! PARITY: `scripts/releases/docker.py` @ a6d60ed (315 LOC). Validates the
//! versioned image tags the release pipeline may build, emits and verifies
//! the tested-image digest manifest (`test` phase artifact), reuses the
//! receipt digest at publish time (never rebuilds), and moves the
//! `vX.Y.Z`/`stable`/`latest` (or `canary`) aliases only after every
//! versioned tag reads back.
//!
//! DIVERGENCES: the script `main()` argparse entrypoint stays with the
//! script layer; this crate exposes the same operations as library
//! functions. The R2/channel read behind `promote_canary(..., repository,
//! public_base)` lives in another lane, so the caller resolves the live
//! canary stamp first (see [`live_stamp_from_published_version`]) and
//! passes it in; the rollback refusal itself is unchanged. `run`/`sleep`
//! stay injectable seams like upstream.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use sha2::{Digest, Sha256};

/// Manifest schema emitted by the test phase.
pub const MANIFEST_SCHEMA: u64 = 1;
/// Per-arch images every manifest must cover.
pub const ARCHES: [&str; 2] = ["amd64", "arm64"];
/// Registry repository every reference is built from.
pub const IMAGE: &str = "nousresearch/hermes-agent";

/// Fail-closed release contract violation. Carries the same text upstream
/// raises as `DockerReleaseError`; the caller decides how to surface it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct DockerReleaseError(pub String);

impl DockerReleaseError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Injectable command runner. `Ok` is stdout; `Err` is a failed command
/// (upstream's `subprocess.CalledProcessError` surface).
pub type RunFn = dyn Fn(&[String]) -> Result<String, DockerReleaseError>;
/// Injectable sleep in whole seconds (upstream `time.sleep`).
pub type SleepFn = dyn Fn(u64);

const VERSION_CORE: &str = r"(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)";

fn stable_tag_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(&format!(r"^v{VERSION_CORE}$")).expect("stable tag regex")
    })
}

fn canary_tag_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(&format!(
            r"^canary\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{VERSION_CORE})$"
        ))
        .expect("canary tag regex")
    })
}

fn legacy_canary_tag_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(&format!(
            r"^v(?P<core>{VERSION_CORE})\+canary\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)$"
        ))
        .expect("legacy canary tag regex")
    })
}

fn attempt_ref_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"^rc\.(?P<attempt>[1-9][0-9]*)-(?P<tag>v[^/]+)$")
            .expect("attempt ref regex")
    })
}

fn is_hex_lower(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_sha256_hex(value: &str) -> bool {
    is_hex_lower(value, 64)
}

fn is_git_sha(value: &str) -> bool {
    is_hex_lower(value, 40)
}

fn is_registry_digest(value: &str) -> bool {
    value.len() == 7 + 64
        && value.starts_with("sha256:")
        && is_hex_lower(&value[7..], 64)
}

/// The version a final release tag names, or `None` for anything else.
pub fn version_from_tag(tag: &str) -> Option<String> {
    if stable_tag_re().is_match(tag) {
        Some(tag[1..].to_owned())
    } else {
        None
    }
}

/// `rc.<N>-vX.Y.Z` to `(version, N)`, or `None` for anything else.
pub fn parse_attempt_ref(ref_: &str) -> Option<(String, u64)> {
    let caps = attempt_ref_re().captures(ref_)?;
    let version = version_from_tag(caps.name("tag")?.as_str())?;
    let attempt: u64 = caps.name("attempt")?.as_str().parse().ok()?;
    Some((version, attempt))
}

/// The build stamp of a canonical canary tag, else `None`.
pub fn canary_timestamp(tag: &str) -> Option<String> {
    canary_tag_re()
        .captures(tag.trim())?
        .name("stamp")
        .map(|m| m.as_str().to_owned())
}

/// The build stamp of a published canary tag of either shape (ordering
/// against records published before the prefix shape).
pub fn published_canary_timestamp(tag: &str) -> Option<String> {
    let value = tag.trim();
    if let Some(caps) = canary_tag_re().captures(value) {
        return caps.name("stamp").map(|m| m.as_str().to_owned());
    }
    legacy_canary_tag_re()
        .captures(value)?
        .name("stamp")
        .map(|m| m.as_str().to_owned())
}

/// A versioned image tag the release pipeline may build and push.
pub fn require_stable_tag(tag: &str) -> Result<String, DockerReleaseError> {
    if stable_tag_re().is_match(tag) || parse_attempt_ref(tag).is_some() {
        Ok(tag.to_owned())
    } else {
        Err(DockerReleaseError::new(format!(
            "Not a stable release tag: '{tag}'"
        )))
    }
}

/// A canary's versioned image tag: `canary.<stamp>-vX.Y.Z`, unchanged.
pub fn is_canary_image_tag(tag: &str) -> bool {
    canary_tag_re().is_match(tag.trim())
}

/// A versioned image tag the pipeline may build: a canary, else a stable
/// attempt. Only stable tags move the stable/latest aliases.
pub fn require_release_image_tag(tag: &str) -> Result<String, DockerReleaseError> {
    if is_canary_image_tag(tag) {
        return Ok(tag.to_owned());
    }
    require_stable_tag(tag)
}

/// Digest manifest emitted by the test phase.
pub fn build_manifest(
    tag: &str,
    commit: &str,
    digests: &BTreeMap<String, String>,
    archive_sha256: Option<&BTreeMap<String, String>>,
) -> Result<serde_json::Value, DockerReleaseError> {
    require_release_image_tag(tag)?;
    if !is_git_sha(commit) {
        return Err(DockerReleaseError::new(format!(
            "Invalid release commit: '{commit}'"
        )));
    }
    let keys: Vec<&String> = digests.keys().collect();
    let want: Vec<&str> = ARCHES.to_vec();
    if keys.iter().map(|s| s.as_str()).collect::<Vec<_>>() != want {
        return Err(DockerReleaseError::new(format!(
            "Manifest needs per-arch digests for ('amd64', 'arm64'), got {keys:?}"
        )));
    }
    for arch in ARCHES {
        let digest = &digests[arch];
        if !is_sha256_hex(digest) {
            return Err(DockerReleaseError::new(format!(
                "Invalid digest for {arch}: '{digest}'"
            )));
        }
    }
    let mut manifest = serde_json::Map::new();
    manifest.insert(
        "schema".to_owned(),
        serde_json::Value::Number(MANIFEST_SCHEMA.into()),
    );
    manifest.insert(
        "tag".to_owned(),
        serde_json::Value::String(tag.to_owned()),
    );
    manifest.insert(
        "commit".to_owned(),
        serde_json::Value::String(commit.to_owned()),
    );
    let mut digest_map = serde_json::Map::new();
    for arch in ARCHES {
        digest_map.insert(
            arch.to_owned(),
            serde_json::Value::String(digests[arch].clone()),
        );
    }
    manifest.insert(
        "digests".to_owned(),
        serde_json::Value::Object(digest_map),
    );
    if let Some(archives) = archive_sha256 {
        let akeys: Vec<&String> = archives.keys().collect();
        if akeys.iter().map(|s| s.as_str()).collect::<Vec<_>>() != want {
            return Err(DockerReleaseError::new(
                "Manifest needs per-arch archive hashes for ('amd64', 'arm64')".to_owned(),
            ));
        }
        let mut archive_map = serde_json::Map::new();
        for arch in ARCHES {
            archive_map.insert(
                arch.to_owned(),
                serde_json::Value::String(archives[arch].clone()),
            );
        }
        manifest.insert(
            "archives".to_owned(),
            serde_json::Value::Object(archive_map),
        );
    }
    Ok(serde_json::Value::Object(manifest))
}

/// Parse and validate a downloaded manifest.
pub fn parse_manifest(raw: &[u8]) -> Result<serde_json::Value, DockerReleaseError> {
    let manifest: serde_json::Value = serde_json::from_slice(raw)
        .map_err(|exc| DockerReleaseError::new(format!("Manifest is not valid JSON: {exc}")))?;
    let obj = manifest
        .as_object()
        .filter(|_| manifest.get("schema").and_then(|v| v.as_u64()) == Some(MANIFEST_SCHEMA))
        .ok_or_else(|| DockerReleaseError::new("Manifest schema mismatch".to_owned()))?;
    let tag = obj
        .get("tag")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    require_release_image_tag(tag).map_err(|_| {
        DockerReleaseError::new(format!("Not a stable release tag: '{tag}'"))
    })?;
    let commit = obj.get("commit").and_then(|v| v.as_str()).unwrap_or_default();
    if !is_git_sha(commit) {
        return Err(DockerReleaseError::new(
            "Manifest commit is not a full git SHA".to_owned(),
        ));
    }
    let digests = obj.get("digests");
    let digests_ok = digests
        .and_then(|v| v.as_object())
        .map(|m| {
            let mut keys: Vec<&str> = m.keys().map(|s| s.as_str()).collect();
            keys.sort();
            keys == ["amd64", "arm64"]
                && m.values().all(|v| {
                    v.as_str().map(is_sha256_hex).unwrap_or(false)
                })
        })
        .unwrap_or(false);
    if !digests_ok {
        return Err(DockerReleaseError::new(
            "Manifest needs per-arch digests for ('amd64', 'arm64')".to_owned(),
        ));
    }
    if let Some(archives) = obj.get("archives") {
        if !archives.is_null() {
            match archives.as_object() {
                None => {
                    return Err(DockerReleaseError::new(
                        "Manifest archive hashes must cover ('amd64', 'arm64')".to_owned(),
                    ));
                }
                Some(m) if m.is_empty() => {}
                Some(m) => {
                    let mut keys: Vec<&str> = m.keys().map(|s| s.as_str()).collect();
                    keys.sort();
                    if keys != ["amd64", "arm64"] {
                        return Err(DockerReleaseError::new(
                            "Manifest archive hashes must cover ('amd64', 'arm64')".to_owned(),
                        ));
                    }
                }
            }
        }
    }
    if let Some(list_digest) = obj.get("list-digest") {
        if list_digest.as_str().map(is_registry_digest) != Some(true) {
            return Err(DockerReleaseError::new(
                "Invalid published manifest-list digest".to_owned(),
            ));
        }
    }
    Ok(manifest)
}

fn manifest_identity(manifest: &serde_json::Value, key: &str) -> String {
    match manifest.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Null) | None => "None".to_owned(),
        Some(other) => other.to_string(),
    }
}

/// Fail unless the manifest matches the release identity.
pub fn verify_manifest(
    manifest: &serde_json::Value,
    tag: &str,
    commit: &str,
) -> Result<(), DockerReleaseError> {
    if manifest_identity(manifest, "tag") != tag || manifest_identity(manifest, "commit") != commit
    {
        return Err(DockerReleaseError::new(format!(
            "Tested manifest identity {}@{} does not match release {tag}@{commit}",
            manifest_identity(manifest, "tag"),
            manifest_identity(manifest, "commit"),
        )));
    }
    Ok(())
}

/// Hex SHA-256 of a file, streamed in 1 MiB chunks like upstream.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut handle = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = handle.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Run `argv` and return stripped stdout (`strip().strip('"')`).
pub fn output(argv: &[String]) -> Result<String, DockerReleaseError> {
    if argv.is_empty() {
        return Err(DockerReleaseError::new("Empty command".to_owned()));
    }
    let result = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .map_err(|exc| DockerReleaseError::new(format!("command failed: {exc}")))?;
    if !result.status.success() {
        return Err(DockerReleaseError::new(format!(
            "command failed: {}",
            argv.join(" ")
        )));
    }
    let text = String::from_utf8(result.stdout)
        .map_err(|exc| DockerReleaseError::new(format!("command failed: {exc}")))?;
    Ok(text.trim().trim_matches('"').to_owned())
}

/// Block the current thread like upstream `time.sleep`.
pub fn default_sleep(secs: u64) {
    std::thread::sleep(std::time::Duration::from_secs(secs));
}

fn inspect_reference(reference: &str, run: &RunFn) -> Result<String, DockerReleaseError> {
    let argv = vec![
        "docker".to_owned(),
        "buildx".to_owned(),
        "imagetools".to_owned(),
        "inspect".to_owned(),
        reference.to_owned(),
        "--format".to_owned(),
        "{{json .Manifest.Digest}}".to_owned(),
    ];
    run(&argv).map(|s| s.trim_matches('"').to_owned())
}

fn version_digest(tag: &str, suffix: &str, run: &RunFn) -> Result<String, DockerReleaseError> {
    let reference = format!("{IMAGE}:{tag}{suffix}");
    let digest = inspect_reference(&reference, run).map_err(|_| {
        DockerReleaseError::new(format!("Docker versioned tag {reference} is missing"))
    })?;
    if !is_registry_digest(&digest) {
        return Err(DockerReleaseError::new(format!(
            "Published image manifest digest is invalid: {reference}"
        )));
    }
    Ok(digest)
}

fn publish_aliases(
    digest: &str,
    aliases: &[String],
    run: &RunFn,
    sleep: &SleepFn,
) -> Result<(), DockerReleaseError> {
    let mut command = vec![
        "docker".to_owned(),
        "buildx".to_owned(),
        "imagetools".to_owned(),
        "create".to_owned(),
    ];
    for alias in aliases {
        command.push("-t".to_owned());
        command.push(format!("{IMAGE}:{alias}"));
    }
    command.push(format!("{IMAGE}@{digest}"));
    for attempt in 0..3 {
        match run(&command) {
            Ok(_) => break,
            Err(exc) => {
                if attempt == 2 {
                    return Err(exc);
                }
                sleep(20);
            }
        }
    }
    for alias in aliases {
        for attempt in 0..3 {
            let seen = inspect_reference(&format!("{IMAGE}:{alias}"), run)?;
            if seen == digest {
                break;
            }
            if attempt < 2 {
                sleep(20);
            } else {
                return Err(DockerReleaseError::new(format!(
                    "Docker {alias} alias read-back mismatch"
                )));
            }
        }
    }
    Ok(())
}

/// Point the final `vX.Y.Z`, stable and latest tags at the receipt digest.
///
/// `tag` is the attempt ref the images were pushed under; `release_tag` is
/// the final `vX.Y.Z`, which only exists once the release publishes.
pub fn promote_stable(
    tag: &str,
    digest: &str,
    release_tag: &str,
    run: &RunFn,
    sleep: &SleepFn,
) -> Result<(), DockerReleaseError> {
    require_stable_tag(tag)?;
    if !stable_tag_re().is_match(release_tag) {
        return Err(DockerReleaseError::new(format!(
            "Not a final release tag: '{release_tag}'"
        )));
    }
    if !is_registry_digest(digest) {
        return Err(DockerReleaseError::new(
            "Invalid published manifest-list digest".to_owned(),
        ));
    }
    if version_digest(tag, "", run)? != digest {
        return Err(DockerReleaseError::new(
            "Docker versioned tag differs from the final release receipt".to_owned(),
        ));
    }
    // Inspect both before moving either alias; desktop has its own digest.
    let desktop_digest = version_digest(tag, "-desktop", run)?;
    for (suffix, version_digest_value) in
        [("".to_owned(), digest.to_owned()), ("-desktop".to_owned(), desktop_digest)]
    {
        let aliases: Vec<String> = if suffix.is_empty() {
            vec![
                release_tag.to_owned(),
                "stable".to_owned(),
                "latest".to_owned(),
            ]
        } else {
            vec![
                format!("{release_tag}{suffix}"),
                format!("stable{suffix}"),
                format!("latest{suffix}"),
            ]
        };
        publish_aliases(&version_digest_value, &aliases, run, sleep)?;
    }
    Ok(())
}

/// Pure half of the live-canary read: the stamp carried by a published
/// `(version, commit)` identity, or `None` before any canary published.
/// Errors when the published version carries no valid canary stamp.
pub fn live_stamp_from_published_version(
    published: Option<(&str, &str)>,
) -> Result<Option<String>, DockerReleaseError> {
    let Some((version, _commit)) = published else {
        return Ok(None);
    };
    match published_canary_timestamp(&format!("v{version}")) {
        Some(stamp) => Ok(Some(stamp)),
        None => Err(DockerReleaseError::new(format!(
            "Live canary head has an invalid version: '{version}'"
        ))),
    }
}

/// Refuse to roll the moving canary aliases behind the live protected head.
pub fn refuse_canary_rollback(
    live_stamp: Option<&str>,
    candidate_tag: &str,
) -> Result<(), DockerReleaseError> {
    if let Some(live) = live_stamp {
        if let Some(candidate) = canary_timestamp(candidate_tag) {
            if candidate.as_str() < live {
                return Err(DockerReleaseError::new(format!(
                    "Refusing to roll Docker canary aliases back: live canary head ({live}) is newer than {candidate_tag}"
                )));
            }
        }
    }
    Ok(())
}

/// Point the moving `canary` and `canary-desktop` aliases at a canary's
/// pushed images. The caller supplies the live protected head stamp
/// (`None` when no repository is configured); the guard itself is unchanged.
pub fn promote_canary(
    tag: &str,
    live_stamp: Option<&str>,
    run: &RunFn,
    sleep: &SleepFn,
) -> Result<(), DockerReleaseError> {
    if !is_canary_image_tag(tag) {
        return Err(DockerReleaseError::new(format!(
            "Not a canary image tag: '{tag}'"
        )));
    }
    refuse_canary_rollback(live_stamp, tag)?;
    // Inspect both before moving either alias; desktop has its own digest.
    let mut version_digests = Vec::with_capacity(2);
    for suffix in ["", "-desktop"] {
        version_digests.push((suffix.to_owned(), version_digest(tag, suffix, run)?));
    }
    for (suffix, version_digest_value) in version_digests {
        publish_aliases(
            &version_digest_value,
            &[format!("canary{suffix}")],
            run,
            sleep,
        )?;
    }
    Ok(())
}

/// The slim `stable` alias digest, or `None` when the alias does not exist.
pub fn stable_alias_digest(run: &RunFn) -> Result<Option<String>, DockerReleaseError> {
    let digest = match inspect_reference(&format!("{IMAGE}:stable"), run) {
        Ok(digest) => digest,
        Err(_) => return Ok(None),
    };
    if !is_registry_digest(&digest) {
        return Err(DockerReleaseError::new(format!(
            "Docker stable alias digest is invalid: '{digest}'"
        )));
    }
    Ok(Some(digest))
}

/// Whether a readable `stable-desktop` alias misses the attempt image.
pub fn stable_desktop_alias_behind(
    tag: &str,
    run: &RunFn,
) -> Result<bool, DockerReleaseError> {
    require_stable_tag(tag)?;
    let alias = inspect_reference(&format!("{IMAGE}:stable-desktop"), run);
    let attempt = version_digest(tag, "-desktop", run);
    let (Ok(alias), Ok(attempt)) = (alias, attempt) else {
        return Ok(false);
    };
    Ok(alias != attempt)
}

/// Read both attempt images; return the slim digest bound to the receipt.
pub fn published_digest(tag: &str, run: &RunFn) -> Result<String, DockerReleaseError> {
    require_stable_tag(tag)?;
    let digest = version_digest(tag, "", run)?;
    version_digest(tag, "-desktop", run)?;
    Ok(digest)
}
