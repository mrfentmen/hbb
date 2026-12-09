//! Parity oracles for `scripts/ci/catalog_dead_repos.py` @ a6d60ed (192 LOC).
//!
//! Upstream has no dedicated unit test; its observable contract is the module
//! docstring (delist entries whose repo is gone or pin no longer exists),
//! the `_GITHUB` / `_GONE_WORDS` gates, the GraphQL + REST confirmation,
//! the `git ls-remote` probe, `find_dead` batching, the `report` table, and
//! the `main` messages, file effects, and exit codes.
//!
//! These tests mirror that contract branch by branch: URL parsing, gone-word
//! matching, tail truncation, entry loading (sorted, BOM, comments, quotes,
//! block scalars, removed.yaml, truthiness, stripping), GraphQL query
//! building, `check_github` / `_confirm_missing` with a scripted fetch,
//! `classify_ls_remote` plus a live local `git ls-remote`, `find_dead`
//! routing/batching/error propagation, the exact `report` bytes, and the
//! `main`-equivalent messages, delete, and report-file effects.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_catalog_dead_repos

use hermes_tools::catalog_dead_repos::{
    check_github, check_other_host, classify_ls_remote, confirm_missing, dead_line, delete_dead_files,
    find_dead, graphql_fields, is_gone_message, load_entries, lookup_failed_message,
    max_dead_exceeded, missing_token_message, parse_github_repo, report, short_error_tail, short_sha,
    should_write_report, summary_line, too_many_message, write_report_file, BATCH, ATTEMPTS, API,
    DEFAULT_CATALOG, DEFAULT_MAX_DEAD, GONE_WORDS, LS_REMOTE_TIMEOUT_SECS, PIN_GONE, REPO_GONE,
    Dead, Entry, Fetch, LookupFailed,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

#[test]
fn constants_match_upstream() {
    assert_eq!(API, "https://api.github.com");
    assert_eq!(BATCH, 50);
    assert_eq!(ATTEMPTS, 3);
    assert_eq!(REPO_GONE, "repository deleted");
    assert_eq!(PIN_GONE, "pinned commit no longer exists");
    assert_eq!(GONE_WORDS, &["not found", "does not exist"]);
    assert_eq!(DEFAULT_MAX_DEAD, 25);
    assert_eq!(DEFAULT_CATALOG, "plugin-catalog");
    assert_eq!(LS_REMOTE_TIMEOUT_SECS, 120);
}

// ---------------------------------------------------------------------------
// _GITHUB
// ---------------------------------------------------------------------------

#[test]
fn github_urls_parse_owner_and_name() {
    assert_eq!(
        parse_github_repo("https://github.com/o/p"),
        Some(("o".to_string(), "p".to_string()))
    );
    assert_eq!(
        parse_github_repo("https://github.com/my-org/my.repo_1"),
        Some(("my-org".to_string(), "my.repo_1".to_string()))
    );
    assert_eq!(
        parse_github_repo("https://github.com/O-1/p.q_r-2"),
        Some(("O-1".to_string(), "p.q_r-2".to_string()))
    );
    // Optional .git and trailing slash are stripped.
    assert_eq!(
        parse_github_repo("https://github.com/o/p.git"),
        Some(("o".to_string(), "p".to_string()))
    );
    assert_eq!(
        parse_github_repo("https://github.com/o/p/"),
        Some(("o".to_string(), "p".to_string()))
    );
    assert_eq!(
        parse_github_repo("https://github.com/o/p.git/"),
        Some(("o".to_string(), "p".to_string()))
    );
}

#[test]
fn github_urls_reject_non_github_and_shapes() {
    for bad in [
        "",
        "http://github.com/o/p",
        "https://github.com/o",
        "https://github.com/o/",
        "https://github.com/o/p/extra",
        "https://github.com/o/p.git/extra",
        "https://gitlab.com/o/p",
        "https://github.com/o/p?tab=repositories",
        "git@github.com:o/p.git",
        "https://github.com//p",
        "https://github.com/o//",
        "https://github.com/o/p ",
        " https://github.com/o/p",
        "https://github.com/o.p/q",
        "https://notgithub.com/o/p",
    ] {
        assert_eq!(parse_github_repo(bad), None, "url: {bad:?}");
    }
    // Owner allows hyphen but not dot/underscore; name allows dot/underscore/hyphen.
    assert_eq!(parse_github_repo("https://github.com/o_p/p"), None);
    assert_eq!(
        parse_github_repo("https://github.com/o/p-q.r_s"),
        Some(("o".to_string(), "p-q.r_s".to_string()))
    );
}

// ---------------------------------------------------------------------------
// _GONE_WORDS + tail + short sha
// ---------------------------------------------------------------------------

#[test]
fn gone_words_match_case_insensitively() {
    assert!(is_gone_message("fatal: repository NOT FOUND."));
    assert!(is_gone_message("ERROR: does not exist"));
    assert!(is_gone_message("fatal: Could not read: Not Found\n"));
    assert!(is_gone_message("x DOES NOT EXIST y"));
    assert!(!is_gone_message("fatal: 'x' does not appear to be a git repository"));
    assert!(!is_gone_message("connection timed out"));
    assert!(!is_gone_message(""));
}

#[test]
fn short_tail_trims_and_keeps_last_200_chars() {
    assert_eq!(short_error_tail("  abc  "), "abc");
    assert_eq!(short_error_tail(""), "");
    assert_eq!(short_error_tail("   \n\t  "), "");
    let long = "a".repeat(250) + " tail";
    let tail = short_error_tail(&format!("  {long}  \n"));
    assert_eq!(tail.chars().count(), 200);
    assert!(tail.ends_with(" tail"));
    // Unicode-safe: counts chars, not bytes.
    let uni = "é".repeat(300);
    assert_eq!(short_error_tail(&uni).chars().count(), 200);
}

#[test]
fn short_sha_takes_first_12() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(short_sha(sha), "0123456789ab");
    assert_eq!(short_sha("abc"), "abc");
    assert_eq!(short_sha(""), "");
}

// ---------------------------------------------------------------------------
// load_entries
// ---------------------------------------------------------------------------

fn write(path: &Path, content: &[u8]) {
    std::fs::write(path, content).expect("write fixture");
}

fn entry_map(dir: &Path) -> Vec<(String, String, String)> {
    load_entries(dir)
        .into_iter()
        .map(|e| {
            (
                e.path.file_name().unwrap().to_string_lossy().into_owned(),
                e.repo,
                e.sha,
            )
        })
        .collect()
}

#[test]
fn load_entries_sorts_skips_removed_and_requires_repo_sha() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    write(
        &d.join("b.yaml"),
        b"repo: https://github.com/o/b\nsha: 0123456789abcdef0123456789abcdef01234567\n",
    );
    write(
        &d.join("a.yaml"),
        b"repo: https://github.com/o/a\nsha: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    );
    write(
        &d.join("removed.yaml"),
        b"repo: https://github.com/o/z\nsha: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n",
    );
    write(&d.join("no-repo.yaml"), b"sha: cccccccccccccccccccccccccccccccccccccccc\n");
    write(&d.join("no-sha.yaml"), b"repo: https://github.com/o/n\n");
    write(&d.join("empty.yaml"), b"");
    write(&d.join("notes.txt"), b"repo: https://github.com/o/x\nsha: y\n");
    let got = entry_map(d);
    assert_eq!(
        got,
        vec![
            (
                "a.yaml".to_string(),
                "https://github.com/o/a".to_string(),
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()
            ),
            (
                "b.yaml".to_string(),
                "https://github.com/o/b".to_string(),
                "0123456789abcdef0123456789abcdef01234567".to_string()
            ),
        ]
    );
}

#[test]
fn load_entries_strips_bom_comments_quotes_and_blocks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(
        b"# leading comment\nrepo: 'https://github.com/o/p' # trailing\nsha: \"0123456789abcdef0123456789abcdef01234567\"\ndescription: >-\n  multi\n  line\n",
    );
    write(&d.join("bom.yaml"), &bytes);
    write(
        &d.join("spaced.yaml"),
        b"repo: \"  https://github.com/o/s  \"\nsha: '  dddddddddddddddddddddddddddddddddddddddd  '\n",
    );
    let got = entry_map(d);
    assert_eq!(
        got,
        vec![
            (
                "bom.yaml".to_string(),
                "https://github.com/o/p".to_string(),
                "0123456789abcdef0123456789abcdef01234567".to_string()
            ),
            (
                "spaced.yaml".to_string(),
                "https://github.com/o/s".to_string(),
                "dddddddddddddddddddddddddddddddddddddddd".to_string()
            ),
        ]
    );
}

#[test]
fn load_entries_skips_falsy_and_broken_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    // Falsy repo/sha values (null, empty, false, zero, empty list).
    write(&d.join("null-repo.yaml"), b"repo:\nsha: eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee\n");
    write(
        &d.join("empty-sha.yaml"),
        b"repo: https://github.com/o/e\nsha: ''\n",
    );
    write(
        &d.join("false-repo.yaml"),
        b"repo: false\nsha: ffffffffffffffffffffffffffffffffffffffff\n",
    );
    write(
        &d.join("zero-sha.yaml"),
        b"repo: https://github.com/o/z\nsha: 0\n",
    );
    // Numeric truthy values are kept via Python str().
    write(
        &d.join("num.yaml"),
        b"repo: 123\nsha: 456\n",
    );
    // Broken YAML and tab-indented files are skipped, never delisted.
    write(&d.join("broken.yaml"), b"repo: [unclosed\n");
    write(&d.join("tabbed.yaml"), b"repo: https://x/y\n\tsubdir: x\n");
    // Top-level list is not a mapping.
    write(&d.join("list.yaml"), b"- a\n- b\n");
    let mut got = entry_map(d);
    got.sort();
    assert_eq!(
        got,
        vec![(
            "num.yaml".to_string(),
            "123".to_string(),
            "456".to_string()
        )]
    );
}

#[test]
fn load_entries_missing_dir_is_empty() {
    assert!(load_entries(Path::new("/nonexistent-catalog-xyz")).is_empty());
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(load_entries(dir.path()).is_empty());
}

// ---------------------------------------------------------------------------
// GraphQL query building
// ---------------------------------------------------------------------------

fn ent(repo: &str, sha: &str) -> Entry {
    Entry {
        path: PathBuf::from(format!("{repo}.yaml")),
        repo: repo.to_string(),
        sha: sha.to_string(),
    }
}

#[test]
fn graphql_fields_quote_like_json_dumps() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let batch = vec![(ent("https://github.com/o/p", sha), "o".to_string(), "p".to_string())];
    assert_eq!(
        graphql_fields(&batch),
        format!("r0: repository(owner: \"o\", name: \"p\") {{ object(oid: \"{sha}\") {{ oid }} }}")
    );
    let batch2 = vec![
        (ent("https://github.com/a/b", sha), "a".to_string(), "b".to_string()),
        (ent("https://github.com/c/d", sha), "c".to_string(), "d".to_string()),
    ];
    assert_eq!(
        graphql_fields(&batch2),
        format!(
            "r0: repository(owner: \"a\", name: \"b\") {{ object(oid: \"{sha}\") {{ oid }} }} r1: repository(owner: \"c\", name: \"d\") {{ object(oid: \"{sha}\") {{ oid }} }}"
        )
    );
    assert_eq!(graphql_fields(&[]), "");
}

// ---------------------------------------------------------------------------
// Scripted Fetch
// ---------------------------------------------------------------------------

struct MockFetch {
    handler: Box<dyn Fn(&str, &str, Option<&Value>) -> Result<(u16, Value), LookupFailed> + Send + Sync>,
}

impl Fetch for MockFetch {
    fn fetch(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), LookupFailed> {
        (self.handler)(method, url, body)
    }
}

fn ok_json(status: u16, v: Value) -> Result<(u16, Value), LookupFailed> {
    Ok((status, v))
}

fn gh_entry(owner: &str, name: &str, sha: &str) -> (Entry, String, String) {
    (
        Entry {
            path: PathBuf::from(format!("{name}.yaml")),
            repo: format!("https://github.com/{owner}/{name}"),
            sha: sha.to_string(),
        },
        owner.to_string(),
        name.to_string(),
    )
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

// ---------------------------------------------------------------------------
// confirm_missing
// ---------------------------------------------------------------------------

#[test]
fn confirm_missing_repo_404_is_repo_gone() {
    let (e, o, n) = gh_entry("o", "gone", SHA);
    let f = MockFetch {
        handler: Box::new(|_, url, _| {
            if url == "https://api.github.com/repos/o/gone" {
                ok_json(404, json!({}))
            } else {
                panic!("unexpected {url}")
            }
        }),
    };
    assert_eq!(
        confirm_missing(&e, &o, &n, &f).unwrap(),
        Some(Dead {
            entry: e,
            reason: REPO_GONE.to_string()
        })
    );
}

#[test]
fn confirm_missing_pin_404_and_422_are_pin_gone() {
    for status in [404u16, 422u16] {
        let (e, o, n) = gh_entry("o", "p", SHA);
        let f = MockFetch {
            handler: Box::new(move |_, url, _| {
                if url == "https://api.github.com/repos/o/p" {
                    ok_json(200, json!({"id": 1}))
                } else if url.ends_with(SHA) {
                    ok_json(status, json!({}))
                } else {
                    panic!("unexpected {url}")
                }
            }),
        };
        assert_eq!(
            confirm_missing(&e, &o, &n, &f).unwrap(),
            Some(Dead {
                entry: e,
                reason: PIN_GONE.to_string()
            }),
            "status {status}"
        );
    }
}

#[test]
fn confirm_missing_alive_when_both_exist() {
    let (e, o, n) = gh_entry("o", "live", SHA);
    let f = MockFetch {
        handler: Box::new(|_, url, _| {
            if url == "https://api.github.com/repos/o/live" {
                ok_json(200, json!({"id": 1}))
            } else {
                ok_json(200, json!({"sha": SHA}))
            }
        }),
    };
    assert_eq!(confirm_missing(&e, &o, &n, &f).unwrap(), None);
}

#[test]
fn confirm_missing_propagates_lookup_failure() {
    let (e, o, n) = gh_entry("o", "p", SHA);
    let f = MockFetch {
        handler: Box::new(|_, _, _| Err(LookupFailed("boom".to_string()))),
    };
    assert_eq!(
        confirm_missing(&e, &o, &n, &f).unwrap_err(),
        LookupFailed("boom".to_string())
    );
}

// ---------------------------------------------------------------------------
// check_github
// ---------------------------------------------------------------------------

#[test]
fn check_github_empty_batch_is_empty() {
    let f = MockFetch {
        handler: Box::new(|_, _, _| panic!("must not call fetch")),
    };
    assert_eq!(check_github(&[], &f).unwrap(), vec![]);
}

#[test]
fn check_github_alive_and_pin_gone() {
    let alive = gh_entry("o", "live", SHA);
    let gone = gh_entry("o", "dead", SHA);
    let f = MockFetch {
        handler: Box::new(|method, url, body| {
            assert_eq!(method, "POST");
            assert_eq!(url, "https://api.github.com/graphql");
            assert!(body.is_some());
            ok_json(
                200,
                json!({
                    "data": {
                        "r0": {"object": {"oid": SHA}},
                        "r1": {"object": null},
                    }
                }),
            )
        }),
    };
    let dead = check_github(&[alive, gone.clone()], &f).unwrap();
    assert_eq!(
        dead,
        vec![Dead {
            entry: gone.0,
            reason: PIN_GONE.to_string()
        }]
    );
}

#[test]
fn check_github_missing_node_confirms_over_rest() {
    // r0 missing + REST 404 => repo gone; r1 missing + REST pin 404 => pin gone;
    // r2 missing + REST alive => alive.
    let a = gh_entry("o", "a", SHA);
    let b = gh_entry("o", "b", SHA);
    let c = gh_entry("o", "c", SHA);
    let f = MockFetch {
        handler: Box::new(|method, url, _| {
            if method == "POST" {
                return ok_json(200, json!({"data": {"r0": null, "r1": null, "r2": null}}));
            }
            match url {
                "https://api.github.com/repos/o/a" => ok_json(404, json!({})),
                u if u == format!("https://api.github.com/repos/o/b").as_str() => {
                    ok_json(200, json!({}))
                }
                u if u == format!("https://api.github.com/repos/o/b/commits/{SHA}").as_str() => {
                    ok_json(404, json!({}))
                }
                u if u == format!("https://api.github.com/repos/o/c").as_str() => {
                    ok_json(200, json!({}))
                }
                u if u == format!("https://api.github.com/repos/o/c/commits/{SHA}").as_str() => {
                    ok_json(200, json!({}))
                }
                _ => panic!("unexpected {method} {url}"),
            }
        }),
    };
    let dead = check_github(&[a.clone(), b.clone(), c], &f).unwrap();
    assert_eq!(
        dead,
        vec![
            Dead {
                entry: a.0,
                reason: REPO_GONE.to_string()
            },
            Dead {
                entry: b.0,
                reason: PIN_GONE.to_string()
            },
        ]
    );
}

#[test]
fn check_github_refuses_non_not_found_errors_and_missing_data() {
    // One non-NOT_FOUND error aborts.
    let batch = vec![gh_entry("o", "p", SHA)];
    let f = MockFetch {
        handler: Box::new(|_, url, _| {
            if url.ends_with("/graphql") {
                ok_json(
                    200,
                    json!({
                        "data": {"r0": {"object": {"oid": SHA}}},
                        "errors": [{"type": "RATE_LIMITED", "message": "slow down"}]
                    }),
                )
            } else {
                panic!("must not reach REST")
            }
        }),
    };
    assert!(check_github(&batch, &f).is_err());

    // Only NOT_FOUND errors pass.
    let f2 = MockFetch {
        handler: Box::new(|_, url, _| {
            if url.ends_with("/graphql") {
                ok_json(
                    200,
                    json!({
                        "data": {"r0": {"object": {"oid": SHA}}},
                        "errors": [{"type": "NOT_FOUND"}]
                    }),
                )
            } else {
                panic!("must not reach REST")
            }
        }),
    };
    assert_eq!(check_github(&batch, &f2).unwrap(), vec![]);

    // Missing data aborts.
    let f3 = MockFetch {
        handler: Box::new(|_, _, _| ok_json(200, json!({"errors": []}))),
    };
    assert!(check_github(&batch, &f3).is_err());

    // Null data behaves like {} (confirms over REST).
    let f4 = MockFetch {
        handler: Box::new(|method, url, _| {
            if method == "POST" {
                ok_json(200, json!({"data": null}))
            } else if url == "https://api.github.com/repos/o/p" {
                ok_json(404, json!({}))
            } else {
                panic!("unexpected {url}")
            }
        }),
    };
    let dead = check_github(&batch, &f4).unwrap();
    assert_eq!(dead[0].reason, REPO_GONE);

    // Non-object node aborts.
    let f5 = MockFetch {
        handler: Box::new(|_, _, _| ok_json(200, json!({"data": {"r0": 1}}))),
    };
    assert!(check_github(&batch, &f5).is_err());
}

// ---------------------------------------------------------------------------
// classify_ls_remote + check_other_host
// ---------------------------------------------------------------------------

#[test]
fn classify_ls_remote_matches_upstream_branches() {
    let e = ent("https://example.com/r.git", SHA);
    assert_eq!(classify_ls_remote(&e, Some(0), "anything").unwrap(), None);
    assert_eq!(
        classify_ls_remote(&e, Some(128), "fatal: repository not found.").unwrap(),
        Some(Dead {
            entry: e.clone(),
            reason: REPO_GONE.to_string()
        })
    );
    assert_eq!(
        classify_ls_remote(&e, Some(128), "ERROR: does not exist\n").unwrap(),
        Some(Dead {
            entry: e.clone(),
            reason: REPO_GONE.to_string()
        })
    );
    // Signal death (None) with a gone message still counts.
    assert_eq!(
        classify_ls_remote(&e, None, "not found").unwrap(),
        Some(Dead {
            entry: e.clone(),
            reason: REPO_GONE.to_string()
        })
    );
    let err = classify_ls_remote(&e, Some(128), "connection timed out").unwrap_err();
    assert_eq!(err, LookupFailed(format!("{}: connection timed out", e.repo)));
    // Tail is truncated to the last 200 chars after stripping.
    let long = format!("  {}  ", "x".repeat(300));
    let err = classify_ls_remote(&e, Some(1), &long).unwrap_err();
    assert_eq!(err.0.chars().count(), e.repo.chars().count() + 2 + 200);
}

fn git(repo: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

#[test]
fn check_other_host_alive_for_local_repo_and_lookup_failed_for_missing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("f.txt"), "one\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let live = Entry {
        path: PathBuf::from("live.yaml"),
        repo: repo.to_string_lossy().into_owned(),
        sha: SHA.to_string(),
    };
    assert_eq!(check_other_host(&live).unwrap(), None);

    let missing = Entry {
        path: PathBuf::from("missing.yaml"),
        repo: "/nonexistent-catalog-dead-repos-xyz".to_string(),
        sha: SHA.to_string(),
    };
    // Local stderr says "does not appear to be", not a gone word: LookupFailed.
    assert!(check_other_host(&missing).is_err());
}

// ---------------------------------------------------------------------------
// find_dead
// ---------------------------------------------------------------------------

fn ok_other(_: &Entry) -> Result<Option<Dead>, LookupFailed> {
    Ok(None)
}

#[test]
fn find_dead_routes_github_and_other_hosts_in_order() {
    let gh = Entry {
        path: PathBuf::from("gh.yaml"),
        repo: "https://github.com/o/gh".to_string(),
        sha: SHA.to_string(),
    };
    let other = Entry {
        path: PathBuf::from("other.yaml"),
        repo: "https://example.com/r.git".to_string(),
        sha: SHA.to_string(),
    };
    let fetch = MockFetch {
        handler: Box::new(|_, _, _| ok_json(200, json!({"data": {"r0": {"object": null}}}))),
    };
    let other_host = |e: &Entry| {
        assert_eq!(e.repo, "https://example.com/r.git");
        Ok(Some(Dead {
            entry: e.clone(),
            reason: REPO_GONE.to_string(),
        }))
    };
    let dead = find_dead(&[gh.clone(), other.clone()], &fetch, &other_host).unwrap();
    assert_eq!(dead.len(), 2);
    // GitHub dead first, then other-host dead.
    assert_eq!(dead[0].reason, PIN_GONE);
    assert_eq!(dead[0].entry.repo, gh.repo);
    assert_eq!(dead[1].reason, REPO_GONE);
    assert_eq!(dead[1].entry.repo, other.repo);
}

#[test]
fn find_dead_batches_github_in_fifties() {
    let calls: Arc<Mutex<Vec<usize>>> = Arc::new(Mutex::new(Vec::new()));
    let calls2 = Arc::clone(&calls);
    let fetch = MockFetch {
        handler: Box::new(move |_, url, body| {
            assert!(url.ends_with("/graphql"));
            let q = body.unwrap()["query"].as_str().unwrap().to_string();
            // Count r<i> fields in this batch.
            let n = q.matches("repository(owner:").count();
            calls2.lock().unwrap().push(n);
            let mut data = serde_json::Map::new();
            for i in 0..n {
                data.insert(format!("r{i}"), json!({"object": {"oid": SHA}}));
            }
            ok_json(200, Value::Object(data))
        }),
    };
    let mut entries = Vec::new();
    for i in 0..51 {
        entries.push(Entry {
            path: PathBuf::from(format!("e{i}.yaml")),
            repo: format!("https://github.com/o/e{i}"),
            sha: SHA.to_string(),
        });
    }
    let dead = find_dead(&entries, &fetch, &ok_other).unwrap();
    assert!(dead.is_empty());
    assert_eq!(*calls.lock().unwrap(), vec![50, 1]);
}

#[test]
fn find_dead_propagates_first_failure_with_nothing_extra() {
    let gh = Entry {
        path: PathBuf::from("gh.yaml"),
        repo: "https://github.com/o/gh".to_string(),
        sha: SHA.to_string(),
    };
    let other = Entry {
        path: PathBuf::from("other.yaml"),
        repo: "https://example.com/r.git".to_string(),
        sha: SHA.to_string(),
    };
    // Fetch failure aborts before other_host.
    let bad_fetch = MockFetch {
        handler: Box::new(|_, _, _| Err(LookupFailed("net down".to_string()))),
    };
    let must_not_run = |_: &Entry| -> Result<Option<Dead>, LookupFailed> {
        panic!("other_host must not run after fetch failure")
    };
    assert_eq!(
        find_dead(&[gh, other], &bad_fetch, &must_not_run).unwrap_err(),
        LookupFailed("net down".to_string())
    );

    // Other-host failure aborts.
    let good_fetch = MockFetch {
        handler: Box::new(|_, _, _| ok_json(200, json!({"data": {}}))),
    };
    let bad_other = |_: &Entry| -> Result<Option<Dead>, LookupFailed> {
        Err(LookupFailed("ls-remote down".to_string()))
    };
    let only_other = vec![Entry {
        path: PathBuf::from("x.yaml"),
        repo: "https://example.com/r.git".to_string(),
        sha: SHA.to_string(),
    }];
    assert_eq!(
        find_dead(&only_other, &good_fetch, &bad_other).unwrap_err(),
        LookupFailed("ls-remote down".to_string())
    );
}

// ---------------------------------------------------------------------------
// report + main-equivalent messages and file effects
// ---------------------------------------------------------------------------

#[test]
fn report_bytes_match_upstream_exactly() {
    let a = Dead {
        entry: Entry {
            path: PathBuf::from("alpha.yaml"),
            repo: "https://github.com/o/alpha".to_string(),
            sha: "0123456789abcdef0123456789abcdef01234567".to_string(),
        },
        reason: REPO_GONE.to_string(),
    };
    let b = Dead {
        entry: Entry {
            path: PathBuf::from("beta.yaml"),
            repo: "https://example.com/b.git".to_string(),
            sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        },
        reason: PIN_GONE.to_string(),
    };
    assert_eq!(
        report(&[a, b]),
        "These catalog entries can no longer be installed: their repository was deleted, or the commit they pin was removed from it. Delisting deletes the entry file only. Anyone who already installed one keeps it, and the author can resubmit with a live repository and pin.\n\n| Entry | Repository | Pin | Why |\n|---|---|---|---|\n| `alpha` | https://github.com/o/alpha | `0123456789ab` | repository deleted |\n| `beta` | https://example.com/b.git | `aaaaaaaaaaaa` | pinned commit no longer exists |\n\nOpened by `.github/workflows/catalog-dead-repos.yml`, which re-checks the whole catalog weekly.\n"
    );
}

#[test]
fn report_uses_stem_and_short_sha() {
    let d = Dead {
        entry: Entry {
            path: PathBuf::from("/some/dir/my.entry.yaml"),
            repo: "https://github.com/o/p".to_string(),
            sha: "abc".to_string(),
        },
        reason: PIN_GONE.to_string(),
    };
    let out = report(std::slice::from_ref(&d));
    assert!(out.contains("| `my.entry` | https://github.com/o/p | `abc` | pinned commit no longer exists |"));
}

#[test]
fn main_equivalent_messages_match_upstream() {
    assert_eq!(missing_token_message(), "::error::GH_TOKEN is required");
    assert_eq!(
        lookup_failed_message(&LookupFailed("https://x: boom".to_string())),
        "::error::a lookup did not answer, delisting nothing: https://x: boom"
    );
    assert_eq!(
        too_many_message(26, 25),
        "::error::26 entries look dead (cap 25); refusing, likely an outage"
    );
    assert!(max_dead_exceeded(26, 25));
    assert!(!max_dead_exceeded(25, 25));
    assert!(!max_dead_exceeded(0, 25));

    let d = Dead {
        entry: Entry {
            path: PathBuf::from("alpha.yaml"),
            repo: "https://github.com/o/alpha".to_string(),
            sha: SHA.to_string(),
        },
        reason: REPO_GONE.to_string(),
    };
    assert_eq!(
        dead_line(&d),
        "alpha: repository deleted (https://github.com/o/alpha)"
    );
    assert_eq!(summary_line(2, 10), "2 of 10 entries are dead");
    assert_eq!(summary_line(0, 7), "0 of 7 entries are dead");

    assert!(should_write_report(Some(Path::new("out.md")), false));
    assert!(!should_write_report(Some(Path::new("out.md")), true));
    assert!(!should_write_report(None, false));
}

#[test]
fn delete_and_report_file_match_upstream_effects() {
    let dir = tempfile::tempdir().expect("tempdir");
    let a = dir.path().join("a.yaml");
    let b = dir.path().join("b.yaml");
    std::fs::write(&a, "repo: x\n").unwrap();
    std::fs::write(&b, "repo: y\n").unwrap();
    let dead = vec![
        Dead {
            entry: Entry {
                path: a.clone(),
                repo: "https://github.com/o/a".to_string(),
                sha: SHA.to_string(),
            },
            reason: REPO_GONE.to_string(),
        },
        Dead {
            entry: Entry {
                path: b.clone(),
                repo: "https://github.com/o/b".to_string(),
                sha: SHA.to_string(),
            },
            reason: PIN_GONE.to_string(),
        },
    ];
    delete_dead_files(&dead).unwrap();
    assert!(!a.exists());
    assert!(!b.exists());
    assert!(delete_dead_files(&[]).is_ok());

    let report_path = dir.path().join("out.md");
    write_report_file(&report_path, &dead).unwrap();
    assert_eq!(std::fs::read_to_string(&report_path).unwrap(), report(&dead));
}
