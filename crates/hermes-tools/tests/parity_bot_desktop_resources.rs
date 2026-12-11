//! Parity oracles for `bots/desktop/resources.py` @ a6d60ed (reached via
//! the `tools/bot_desktop/resources.py` shim). Upstream tests live in
//! `tests/bots/desktop/test_bot_desktop_resources.py`.

use std::path::Path;

use hermes_tools::bot_desktop_resources::{
    memory_blocker, memory_blocker_for, memory_info_from_paths, min_free_mb, resolve_min_free_mb,
    set_min_free_mb_for_test, tight_headroom_mb, MemoryInfo, DEFAULT_MIN_FREE_MB,
};
use serde_json::{json, Value};

fn write(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
}

fn cgroup_v2(dir: &Path, limit: &str, usage_bytes: i64, cache_bytes: i64) {
    write(&dir.join("memory.max"), limit);
    write(&dir.join("memory.current"), &usage_bytes.to_string());
    write(
        &dir.join("memory.stat"),
        &format!("anon 123\ninactive_file {cache_bytes}\nslab 7\n"),
    );
}

#[test]
fn short_memory_blocks_with_sized_reason() {
    let info = MemoryInfo {
        available_mb: Some(900),
        limit_mb: Some(4096),
    };
    let blocker = memory_blocker_for(&info, 1536).expect("short host blocks");
    assert!(blocker.contains("900 MB"), "{blocker}");
    assert!(blocker.contains("4096 MB"), "{blocker}");
    assert!(blocker.contains("1536 MB needed"), "{blocker}");
    assert!(blocker.contains("bot_desktop.min_free_memory_mb"), "{blocker}");
}

#[test]
fn unknown_or_sufficient_memory_never_blocks() {
    assert_eq!(
        memory_blocker_for(
            &MemoryInfo {
                available_mb: None,
                limit_mb: None
            },
            1536
        ),
        None
    );
    assert_eq!(
        memory_blocker_for(
            &MemoryInfo {
                available_mb: Some(1536),
                limit_mb: Some(2048)
            },
            1536
        ),
        None
    );
}

#[test]
fn zero_floor_disables_the_gate() {
    let info = MemoryInfo {
        available_mb: Some(10),
        limit_mb: Some(4096),
    };
    assert_eq!(memory_blocker_for(&info, 0), None);
    set_min_free_mb_for_test(Some(json!(0)));
    assert_eq!(memory_blocker(Some(info), None), None);
    set_min_free_mb_for_test(None);
}

#[test]
fn default_floor_matches_upstream() {
    assert_eq!(DEFAULT_MIN_FREE_MB, 1536);
    set_min_free_mb_for_test(None);
    assert_eq!(min_free_mb(), 1536);
}

#[test]
fn resolve_min_free_coercion_matches_upstream() {
    assert_eq!(resolve_min_free_mb(None), 1536);
    assert_eq!(resolve_min_free_mb(Some(&Value::Null)), 1536);
    assert_eq!(resolve_min_free_mb(Some(&json!(2048))), 2048);
    assert_eq!(resolve_min_free_mb(Some(&json!(-5))), 0);
    assert_eq!(resolve_min_free_mb(Some(&json!("1024"))), 1024);
    assert_eq!(resolve_min_free_mb(Some(&json!("nope"))), 1536);
    assert_eq!(resolve_min_free_mb(Some(&json!(true))), 1);
}

#[test]
fn tight_headroom_derives_from_floor() {
    assert_eq!(tight_headroom_mb(Some(1536)), 1536 + 512);
    set_min_free_mb_for_test(Some(json!(1200)));
    assert_eq!(tight_headroom_mb(None), 1200 + 400);
    set_min_free_mb_for_test(None);
}

#[test]
fn memory_info_takes_tighter_of_cgroup_and_host() {
    let dir = tempfile::tempdir().unwrap();
    let cg = dir.path().join("cg");
    std::fs::create_dir(&cg).unwrap();
    let meminfo = dir.path().join("meminfo");
    write(
        &meminfo,
        "MemTotal:       4194304 kB\nMemAvailable:   3145728 kB\n",
    );
    let nope = dir.path().join("nope");

    // 16 GiB limit on a 4 GiB box is still a 4 GiB box (host wins).
    cgroup_v2(&cg, &(16 * 1024 * 1024 * 1024_i64).to_string(), 1024 * 1024 * 1024, 0);
    let info = memory_info_from_paths(&cg, &nope, &meminfo);
    assert_eq!(info.available_mb, Some(3072));

    // 2 GiB limit on the same box: the cgroup wins.
    cgroup_v2(&cg, &(2 * 1024 * 1024 * 1024_i64).to_string(), 1024 * 1024 * 1024, 0);
    let info = memory_info_from_paths(&cg, &nope, &meminfo);
    assert_eq!(info.available_mb, Some(1024));
    assert_eq!(info.limit_mb, Some(2048));

    // "max" means no limit: host numbers back.
    cgroup_v2(&cg, "max", 1024 * 1024 * 1024, 0);
    let info = memory_info_from_paths(&cg, &nope, &meminfo);
    assert_eq!(
        info,
        MemoryInfo {
            available_mb: Some(3072),
            limit_mb: Some(4096)
        }
    );
}

#[test]
fn page_cache_does_not_count_against_the_limit_v2() {
    let dir = tempfile::tempdir().unwrap();
    let cg = dir.path().join("cg");
    std::fs::create_dir(&cg).unwrap();
    let missing = dir.path().join("no-meminfo");
    let nope = dir.path().join("nope");
    cgroup_v2(
        &cg,
        &(4096 * 1024 * 1024_i64).to_string(),
        643 * 1024 * 1024,
        340 * 1024 * 1024,
    );
    let info = memory_info_from_paths(&cg, &nope, &missing);
    assert_eq!(info.available_mb, Some(4096 - (643 - 340)));
}

#[test]
fn page_cache_does_not_count_against_the_limit_v1() {
    let dir = tempfile::tempdir().unwrap();
    let cg = dir.path().join("cg");
    std::fs::create_dir(&cg).unwrap();
    let missing = dir.path().join("no-meminfo");
    let nope = dir.path().join("nope2");
    write(&cg.join("memory.limit_in_bytes"), &(4096 * 1024 * 1024_i64).to_string());
    write(&cg.join("memory.usage_in_bytes"), &(643 * 1024 * 1024_i64).to_string());
    write(&cg.join("memory.stat"), "total_inactive_file 356515840\n");
    let info = memory_info_from_paths(&nope, &cg, &missing);
    assert_eq!(info.available_mb, Some(4096 - (643 - 340)));
}

#[test]
fn blocker_limit_suffix_omitted_when_no_limit() {
    let blocker = memory_blocker_for(
        &MemoryInfo {
            available_mb: Some(100),
            limit_mb: None,
        },
        1536,
    )
    .expect("blocks");
    assert!(blocker.contains("100 MB available, 1536 MB needed"), "{blocker}");
}
