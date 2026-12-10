//! Parity oracles for
//! `optional-skills/productivity/memento-flashcards/scripts/memento_cards.py`
//! @ a6d60ed, derived from the script's own branches (no upstream test file
//! ships beside the script; every case below mirrors one code path above).

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use hermes_tools::memento_cards::{
    Rating, add_card_at, add_quiz_at, cards_file_at, data_dir_at, delete_at,
    delete_collection_at, due_at, export_at, import_at, list_at, load_at, parse_iso,
    parse_questions_json, rate_at, save_at, stats_at, AddQuizOutcome, Store,
    RETIRED_SENTINEL,
};

static PARITY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn fixed_now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000, 0)
        .unwrap()
        .with_timezone(&Utc)
}

fn iso(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(chrono::SecondsFormat::Micros, false)
}

fn tmp_cards(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_memento_test_{}_{name}.json",
        std::process::id()
    ))
}

fn unique_home(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "hermes_memento_home_{}_{name}",
        std::process::id()
    ))
}

fn with_lock(f: impl FnOnce()) {
    let _guard = PARITY_LOCK.lock().unwrap();
    f();
}

#[test]
fn paths_nest_under_home() {
    let home = unique_home("paths");
    assert_eq!(
        data_dir_at(&home),
        home.join("skills")
            .join("productivity")
            .join("memento-flashcards")
            .join("data")
    );
    assert_eq!(cards_file_at(&home), data_dir_at(&home).join("cards.json"));
}

#[test]
fn load_missing_file_is_empty() {
    with_lock(|| {
        let path = tmp_cards("load_missing");
        let _ = std::fs::remove_file(&path);
        let store = load_at(&path);
        assert!(store.cards.is_empty());
        assert_eq!(store.version, 1);
    });
}

#[test]
fn load_invalid_json_is_empty() {
    with_lock(|| {
        let path = tmp_cards("load_invalid");
        let _ = std::fs::remove_dir_all(&path);
        std::fs::write(&path, "{not json").unwrap();
        assert!(load_at(&path).cards.is_empty());
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn load_non_dict_or_missing_cards_is_empty() {
    with_lock(|| {
        let path = tmp_cards("load_shape");
        std::fs::write(&path, "[1,2]").unwrap();
        assert!(load_at(&path).cards.is_empty());
        std::fs::write(&path, r#"{"version":1}"#).unwrap();
        assert!(load_at(&path).cards.is_empty());
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn add_defaults_to_general_learning() {
    with_lock(|| {
        let path = tmp_cards("add_defaults");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let card = add_card_at(&path, "q?", "a!", None, &now).unwrap();
        assert_eq!(card.collection, "General");
        assert_eq!(card.status, "learning");
        assert_eq!(card.ease_streak, 0);
        assert_eq!(card.video_id, None);
        assert_eq!(card.last_user_answer, None);
        assert!(!card.id.is_empty());
        // uuid4 shape: 8-4-4-4-12 hex.
        let parts: Vec<&str> = card.id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert_eq!(card.created_at, iso(&now));
        assert_eq!(card.next_review_at, iso(&now));
        assert_eq!(load_at(&path).cards.len(), 1);
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn add_empty_collection_falls_back_to_general() {
    with_lock(|| {
        let path = tmp_cards("add_empty_coll");
        let _ = std::fs::remove_file(&path);
        let card = add_card_at(&path, "q", "a", Some(""), &fixed_now()).unwrap();
        assert_eq!(card.collection, "General");
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn add_quiz_creates_and_dedups_on_video_id() {
    with_lock(|| {
        let path = tmp_cards("add_quiz");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let qs = r#"[{"question":"q1","answer":"a1"},{"question":"q2","answer":"a2"}]"#;
        let out = add_quiz_at(&path, "vid1", qs, None, &now).unwrap();
        match out {
            AddQuizOutcome::Created { cards } => {
                assert_eq!(cards.len(), 2);
                assert!(cards.iter().all(|c| c.collection == "Quiz"));
                assert!(cards.iter().all(|c| c.video_id.as_deref() == Some("vid1")));
            }
            other => panic!("expected created, got {other:?}"),
        }
        let again = add_quiz_at(&path, "vid1", qs, None, &now).unwrap();
        match again {
            AddQuizOutcome::SkippedDuplicate {
                existing_count,
                cards,
            } => {
                assert_eq!(existing_count, 2);
                assert_eq!(cards.len(), 2);
            }
            other => panic!("expected skip, got {other:?}"),
        }
        // No duplicates appended.
        assert_eq!(load_at(&path).cards.len(), 2);
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn add_quiz_invalid_json_errors_like_upstream() {
    with_lock(|| {
        let path = tmp_cards("add_quiz_bad");
        let _ = std::fs::remove_file(&path);
        let err = add_quiz_at(&path, "v", "{bad", None, &fixed_now()).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("Invalid JSON for --questions: "),
            "{err}"
        );
        // Nothing persisted.
        assert!(load_at(&path).cards.is_empty());
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn parse_questions_rejects_non_array_and_bad_entries() {
    assert!(parse_questions_json(r#"{"a":1}"#).is_err());
    assert!(parse_questions_json(r#"[{"question":"q"}]"#).is_err());
    let qs = parse_questions_json(r#"[{"question":"q","answer":"a"}]"#).unwrap();
    assert_eq!(qs.len(), 1);
}

#[test]
fn due_skips_retired_and_future_and_filters_collection() {
    with_lock(|| {
        let path = tmp_cards("due");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let past = now - chrono::Duration::days(1);
        let future = now + chrono::Duration::days(1);
        let a = add_card_at(&path, "qa", "aa", Some("C1"), &past).unwrap();
        let _b = add_card_at(&path, "qb", "ab", Some("C2"), &past).unwrap();
        let c = add_card_at(&path, "qc", "ac", Some("C1"), &future).unwrap();
        // Retire one C1 card: it must leave the due set.
        rate_at(&path, &c.id, Rating::Retire, None, &now).unwrap();
        let _ = a;
        let all = due_at(&path, None, &now).unwrap();
        assert_eq!(all.len(), 2);
        let c1 = due_at(&path, Some("C1"), &now).unwrap();
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].collection, "C1");
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn rate_transitions_match_upstream() {
    with_lock(|| {
        let path = tmp_cards("rate");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let card = add_card_at(&path, "q", "a", None, &now).unwrap();

        let hard = rate_at(&path, &card.id, Rating::Hard, Some("try"), &now).unwrap();
        assert_eq!(hard.ease_streak, 0);
        assert_eq!(hard.status, "learning");
        assert_eq!(hard.last_user_answer.as_deref(), Some("try"));
        assert_eq!(
            parse_iso(&hard.next_review_at).unwrap(),
            now + chrono::Duration::days(1)
        );

        let good = rate_at(&path, &card.id, Rating::Good, None, &now).unwrap();
        assert_eq!(
            parse_iso(&good.next_review_at).unwrap(),
            now + chrono::Duration::days(3)
        );
        // user_answer=None leaves the previous answer in place.
        assert_eq!(good.last_user_answer.as_deref(), Some("try"));

        let easy = rate_at(&path, &card.id, Rating::Easy, None, &now).unwrap();
        assert_eq!(easy.ease_streak, 1);
        assert_eq!(
            parse_iso(&easy.next_review_at).unwrap(),
            now + chrono::Duration::days(7)
        );

        // Third consecutive easy retires (streak hits 3) but keeps +7d review.
        rate_at(&path, &card.id, Rating::Easy, None, &now).unwrap();
        let third = rate_at(&path, &card.id, Rating::Easy, None, &now).unwrap();
        assert_eq!(third.ease_streak, 3);
        assert_eq!(third.status, "retired");

        // Explicit retire pins the sentinel and zeroes the streak.
        let card2 = add_card_at(&path, "q2", "a2", None, &now).unwrap();
        let retired = rate_at(&path, &card2.id, Rating::Retire, None, &now).unwrap();
        assert_eq!(retired.status, "retired");
        assert_eq!(retired.ease_streak, 0);
        assert_eq!(retired.next_review_at, RETIRED_SENTINEL);

        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn rate_unknown_id_errors_like_upstream() {
    with_lock(|| {
        let path = tmp_cards("rate_missing");
        let _ = std::fs::remove_file(&path);
        let err = rate_at(&path, "nope", Rating::Good, None, &fixed_now()).unwrap_err();
        assert_eq!(err.to_string(), "Card not found: nope");
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn list_filters_by_collection_and_status() {
    with_lock(|| {
        let path = tmp_cards("list");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let a = add_card_at(&path, "q1", "a1", Some("C1"), &now).unwrap();
        let _b = add_card_at(&path, "q2", "a2", Some("C2"), &now).unwrap();
        rate_at(&path, &a.id, Rating::Retire, None, &now).unwrap();
        assert_eq!(list_at(&path, None, None).len(), 2);
        assert_eq!(list_at(&path, Some("C1"), None).len(), 1);
        assert_eq!(list_at(&path, None, Some("retired")).len(), 1);
        assert_eq!(list_at(&path, Some("C2"), Some("learning")).len(), 1);
        assert!(list_at(&path, Some("C2"), Some("retired")).is_empty());
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn stats_counts_match_upstream() {
    with_lock(|| {
        let path = tmp_cards("stats");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let past = now - chrono::Duration::days(2);
        let a = add_card_at(&path, "q1", "a1", Some("C1"), &past).unwrap();
        let _b = add_card_at(&path, "q2", "a2", Some("C1"), &past).unwrap();
        rate_at(&path, &a.id, Rating::Retire, None, &now).unwrap();
        let st = stats_at(&path, &now).unwrap();
        assert_eq!(st.total, 2);
        assert_eq!(st.learning, 1);
        assert_eq!(st.retired, 1);
        assert_eq!(st.due_now, 1);
        assert_eq!(st.collections.get("C1"), Some(&2));
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn export_import_roundtrip_preserves_cards() {
    with_lock(|| {
        let dir = unique_home("csv_rt");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cards = dir.join("cards.json");
        let out_csv = dir.join("out.csv");
        let now = fixed_now();
        add_card_at(&cards, "q, with comma", "a \"quoted\"", Some("C1"), &now).unwrap();
        add_card_at(&cards, "plain", "text", Some("C2"), &now).unwrap();
        let n = export_at(&cards, &out_csv).unwrap();
        assert_eq!(n, 2);
        let text = std::fs::read_to_string(&out_csv).unwrap();
        assert!(text.contains("\"q, with comma\""));
        assert!(text.contains("\"a \"\"quoted\"\"\""));

        let cards2 = dir.join("cards2.json");
        let imported = import_at(&cards2, &out_csv, None, &now).unwrap();
        assert_eq!(imported, 2);
        let got = load_at(&cards2);
        assert_eq!(got.cards.len(), 2);
        assert!(got.cards.iter().any(|c| c.question == "q, with comma"));
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn import_skips_short_and_blank_rows_and_defaults_collection() {
    with_lock(|| {
        let dir = unique_home("csv_skip");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cards = dir.join("cards.json");
        let csv = dir.join("in.csv");
        std::fs::write(
            &csv,
            "onlyone\n, \nq1,a1\nq2,a2,Custom\nq3,a3,   \n",
        )
        .unwrap();
        let n = import_at(&cards, &csv, Some("Fallback"), &fixed_now()).unwrap();
        assert_eq!(n, 3);
        let got = load_at(&cards);
        assert_eq!(got.cards.len(), 3);
        assert_eq!(got.cards[0].collection, "Fallback");
        assert_eq!(got.cards[1].collection, "Custom");
        assert_eq!(got.cards[2].collection, "Fallback");
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn import_missing_file_errors_like_upstream() {
    with_lock(|| {
        let path = tmp_cards("import_missing");
        let _ = std::fs::remove_file(&path);
        let missing = Path::new("/definitely/not/here/memento.csv");
        let err = import_at(&path, missing, None, &fixed_now()).unwrap_err();
        assert!(err.to_string().starts_with("File not found: "), "{err}");
    });
}

#[test]
fn delete_and_delete_collection_match_upstream() {
    with_lock(|| {
        let path = tmp_cards("delete");
        let _ = std::fs::remove_file(&path);
        let now = fixed_now();
        let a = add_card_at(&path, "q1", "a1", Some("C1"), &now).unwrap();
        let _b = add_card_at(&path, "q2", "a2", Some("C1"), &now).unwrap();
        let _c = add_card_at(&path, "q3", "a3", Some("C2"), &now).unwrap();
        assert_eq!(delete_at(&path, &a.id).unwrap(), a.id);
        assert_eq!(load_at(&path).cards.len(), 2);
        assert_eq!(
            delete_at(&path, "missing").unwrap_err().to_string(),
            "Card not found: missing"
        );
        let removed = delete_collection_at(&path, "C1").unwrap();
        assert_eq!(removed, 1);
        let rest = load_at(&path);
        assert_eq!(rest.cards.len(), 1);
        assert_eq!(rest.cards[0].collection, "C2");
        assert_eq!(delete_collection_at(&path, "Nobody").unwrap(), 0);
        let _ = std::fs::remove_file(&path);
    });
}

#[test]
fn save_writes_versioned_json_with_trailing_newline() {
    with_lock(|| {
        let path = tmp_cards("save_shape");
        let _ = std::fs::remove_file(&path);
        save_at(
            &path,
            &Store {
                cards: vec![],
                version: 1,
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v.get("version").and_then(|x| x.as_u64()), Some(1));
        assert!(v.get("cards").and_then(|x| x.as_array()).is_some());
        let _ = std::fs::remove_file(&path);
    });
}
