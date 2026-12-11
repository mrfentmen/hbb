//! Parity oracles for
//! `optional-skills/security/unbroker/scripts/brokers.py` @ a6d60ed,
//! mirroring `tests/skills/test_unbroker_skill.py` broker cases.

use hermes_tools::brokers::{
    clusters, filter_by_priority, get_by_id, load_all, load_curated, load_json_records,
    merge_and_sort, priority_rank,
};
use serde_json::json;

fn record(id: &str, priority: &str) -> serde_json::Value {
    json!({"id": id, "name": id, "priority": priority, "optout": {"method": "web_form"}})
}

#[test]
fn priority_order_matches_upstream_table() {
    assert_eq!(priority_rank("crucial"), 0);
    assert_eq!(priority_rank("high"), 1);
    assert_eq!(priority_rank("standard"), 2);
    assert_eq!(priority_rank("long_tail"), 3);
    assert_eq!(priority_rank("bogus"), 9);
    assert_eq!(priority_rank(""), 9);
}

#[test]
fn curated_load_sorts_and_skips_underscore_and_non_json() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("b.json"), r#"{"id":"b","priority":"high"}"#).unwrap();
    std::fs::write(dir.path().join("a.json"), r#"{"id":"a","priority":"crucial"}"#).unwrap();
    std::fs::write(dir.path().join("_notes.json"), r#"{"id":"zzz"}"#).unwrap();
    std::fs::write(dir.path().join("readme.md"), "not a broker").unwrap();
    let loaded = load_curated(dir.path()).unwrap();
    let ids: Vec<_> = loaded.iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["a", "b"]);
}

#[test]
fn curated_missing_directory_yields_empty() {
    let missing = std::env::temp_dir().join("hermes_brokers_no_such_dir_xyz");
    let _ = std::fs::remove_dir_all(&missing);
    assert_eq!(load_curated(&missing).unwrap(), Vec::new());
}

#[test]
fn cache_missing_file_yields_empty() {
    let missing = std::env::temp_dir().join("hermes_brokers_no_cache_xyz.json");
    let _ = std::fs::remove_file(&missing);
    assert_eq!(load_json_records(&missing).unwrap(), Vec::new());
}

#[test]
fn cache_rejects_non_array_and_malformed() {
    let dir = tempfile::TempDir::new().unwrap();
    let obj = dir.path().join("obj.json");
    std::fs::write(&obj, r#"{"id":"x"}"#).unwrap();
    assert!(load_json_records(&obj).is_err());
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "{not json").unwrap();
    assert!(load_json_records(&bad).is_err());
}

#[test]
fn merge_curated_wins_and_live_fills_gaps_sorted() {
    let curated = vec![record("spokeo", "crucial"), record("aaa", "standard")];
    let live = vec![
        json!({"id": "spokeo", "priority": "long_tail", "source": "BADBOOL"}),
        json!({"id": "pimeyes", "priority": "standard", "confidence": "auto"}),
        json!({"no": "id"}),
    ];
    let merged = merge_and_sort(curated, &live, true);
    let ids: Vec<_> = merged.iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["spokeo", "aaa", "pimeyes"]);
    // Curated record wins over the live one.
    assert!(merged[0].get("source").is_none());
    assert_eq!(merged[2]["confidence"], "auto");
}

#[test]
fn merge_without_live_excludes_live_only() {
    let merged = merge_and_sort(vec![record("a", "high")], &[record("b", "high")], false);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["id"], "a");
}

#[test]
fn merge_sorts_unknown_priority_last_then_by_id() {
    let merged = merge_and_sort(
        vec![
            record("zulu", "weird"),
            record("mike", "high"),
            record("alpha", "crucial"),
        ],
        &[],
        true,
    );
    let ids: Vec<_> = merged.iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["alpha", "mike", "zulu"]);
}

#[test]
fn get_and_priority_filter_match_upstream() {
    let all = vec![
        record("tps", "high"),
        record("spokeo", "crucial"),
        json!({"id": "nolevel"}),
    ];
    assert_eq!(get_by_id(&all, "spokeo").unwrap()["priority"], "crucial");
    assert!(get_by_id(&all, "missing").is_none());
    // No levels: everything.
    assert_eq!(filter_by_priority(&all, &[]).len(), 3);
    // Missing priority is excluded when filtering.
    let high = filter_by_priority(&all, &["high"]);
    assert_eq!(high.len(), 1);
    assert_eq!(high[0]["id"], "tps");
}

#[test]
fn clusters_maps_parent_to_owned_children() {
    let all = vec![
        json!({"id": "intelius", "priority": "crucial", "owns": ["addresses", "anywho"]}),
        record("spokeo", "crucial"),
    ];
    let map = clusters(&all);
    assert_eq!(map.len(), 1);
    assert_eq!(map["intelius"], vec!["addresses", "anywho"]);
}

#[test]
fn load_all_end_to_end_with_live_cache() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("spokeo.json"),
        r#"{"id":"spokeo","priority":"crucial","owns":["freepeopledirectory"]}"#,
    )
    .unwrap();
    let live = vec![json!({"id": "pimeyes", "priority": "standard"})];
    let all = load_all(dir.path(), &live, true).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0]["id"], "spokeo");
    assert_eq!(clusters(&all)["spokeo"], vec!["freepeopledirectory"]);
}
