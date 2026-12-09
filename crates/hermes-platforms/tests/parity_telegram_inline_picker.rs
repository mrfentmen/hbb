//! Parity for `plugins/platforms/telegram/inline_picker.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_inline_picker.py` and
//! `tests/plugins/platforms/telegram/test_inline_picker_offset.py`: the command catalog is
//! uncapped and deduped, ranking is prefix > name-substring > description, and client-controlled
//! offsets never serve the catalog tail.
//!
//! Checks deferred to CI (`cargo test -p hermes-platforms --test parity_telegram_inline_picker`):
//! agent execution disabled by RULES.md §0.1.

use std::collections::HashSet;

use hermes_platforms::telegram_inline_picker::{
    build_inline_results, build_inline_results_paged, collect_inline_catalog, filter_catalog,
    CatalogEntry, CACHE_TIME_SECONDS, PAGE_SIZE,
};

fn entry(name: &str, description: &str) -> CatalogEntry {
    CatalogEntry {
        name: name.to_owned(),
        description: description.to_owned(),
    }
}

fn sample_catalog() -> Vec<CatalogEntry> {
    vec![
        entry("help", "Show available commands"),
        entry("plan", "Write a markdown implementation plan"),
        entry("plugin_tools", "List plugin tools"),
        entry("songsee", "Audio spectrograms and planning aids"),
    ]
}

fn fake_catalog(n: usize) -> Vec<CatalogEntry> {
    (0..n)
        .map(|i| entry(&format!("cmd-{i:03d}"), &format!("desc {i}")))
        .collect()
}

#[test]
fn telegram_limits_match_upstream() {
    assert_eq!(PAGE_SIZE, 50);
    assert_eq!(CACHE_TIME_SECONDS, 10);
}

#[test]
fn empty_term_returns_everything_in_order() {
    let items = sample_catalog();
    assert_eq!(filter_catalog(&items, ""), items);
    assert_eq!(filter_catalog(&items, "   "), items);
}

#[test]
fn prefix_beats_name_substring_beats_description() {
    let mut items = sample_catalog();
    items.push(entry("explain", "Explain a thing"));
    let ranked = filter_catalog(&items, "plan");
    let names: Vec<&str> = ranked.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["plan", "explain", "songsee"]);
}

#[test]
fn ranking_normalizes_hyphens_and_slashes() {
    let gif = [entry("gif_search", "Find GIFs")];
    assert_eq!(filter_catalog(&gif, "gif-se")[0].name, "gif_search");
    assert_eq!(filter_catalog(&sample_catalog(), "/plan")[0].name, "plan");
    assert!(filter_catalog(&sample_catalog(), "zzzznope").is_empty());
}

#[test]
fn first_page_and_next_offset() {
    let items = fake_catalog(PAGE_SIZE + 10);
    let (results, next_offset) = build_inline_results("", None, &items);
    assert_eq!(results.len(), PAGE_SIZE);
    assert_eq!(next_offset, "50");
    assert_eq!(results[0].id, "0:cmd-000");
    assert_eq!(results[0].title, "/cmd-000");
}

#[test]
fn last_page_signals_stop_with_empty_offset() {
    let items = fake_catalog(PAGE_SIZE + 10);
    let (results, next_offset) = build_inline_results("", Some("50"), &items);
    assert_eq!(results.len(), 10);
    assert_eq!(results[0].title, "/cmd-050");
    assert_eq!(results[0].id, "50:cmd-050");
    assert_eq!(next_offset, "");
}

#[test]
fn args_after_first_token_carry_into_message_text() {
    let items = [entry("plan", "Plan mode")];
    let (results, _) = build_inline_results("plan migrate auth to OIDC", None, &items);
    assert_eq!(results[0].message_text, "/plan migrate auth to OIDC");
    assert_eq!(results[0].title, "/plan");
    assert_eq!(results[0].description, "Plan mode");

    let (bare, _) = build_inline_results("plan", None, &items);
    assert_eq!(bare[0].message_text, "/plan");
}

#[test]
fn any_negative_offset_is_the_first_page() {
    let items = fake_catalog(120);
    let (first, first_next) = build_inline_results("cmd", Some("0"), &items);
    for offset in ["-5", "-1", "-50", "-1000"] {
        let (results, next_offset) = build_inline_results("cmd", Some(offset), &items);
        assert_eq!(results, first, "offset {offset}");
        assert_eq!(next_offset, first_next, "offset {offset}");
    }
}

#[test]
fn negative_offset_never_serves_the_catalog_tail() {
    let items = fake_catalog(40);
    let (results, next_offset) = build_inline_results("cmd", Some("-3"), &items);
    assert_eq!(results.len(), 40);
    assert_eq!(results[0].title, "/cmd-000");
    assert_eq!(next_offset, "");
}

#[test]
fn malformed_offset_falls_back_to_first_page() {
    let items = fake_catalog(120);
    for offset in [None, Some(""), Some("abc"), Some("3.5"), Some("--5")] {
        let (results, next_offset) = build_inline_results("cmd", offset, &items);
        assert_eq!(results.len(), PAGE_SIZE, "offset {offset:?}");
        assert_eq!(next_offset, "50", "offset {offset:?}");
    }
}

#[test]
fn valid_offset_paginates_and_past_end_returns_empty() {
    let items = fake_catalog(120);
    for (offset, title, next_offset) in [
        ("50", "/cmd-050", "100"),
        ("+50", "/cmd-050", "100"),
        ("5_0", "/cmd-050", "100"),
    ] {
        let (results, next) = build_inline_results("cmd", Some(offset), &items);
        assert_eq!(results[0].title, title, "offset {offset}");
        assert_eq!(next, next_offset, "offset {offset}");
    }
    let (last, last_next) = build_inline_results("cmd", Some("100"), &items);
    assert_eq!(last.len(), 20);
    assert_eq!(last_next, "");
    let (past, past_next) = build_inline_results("cmd", Some("99999"), &items);
    assert!(past.is_empty());
    assert_eq!(past_next, "");
}

#[test]
fn result_ids_unique_across_pages() {
    let items = fake_catalog(PAGE_SIZE * 2);
    let (page1, offset) = build_inline_results("", None, &items);
    let (page2, _) = build_inline_results("", Some(&offset), &items);
    let ids: HashSet<&str> = page1
        .iter()
        .chain(page2.iter())
        .map(|result| result.id.as_str())
        .collect();
    assert_eq!(ids.len(), PAGE_SIZE * 2);
}

#[test]
fn explicit_page_size_is_honored() {
    let items = fake_catalog(12);
    let (results, next_offset) = build_inline_results_paged("", None, &items, 5);
    assert_eq!(results.len(), 5);
    assert_eq!(next_offset, "5");
}

#[test]
fn result_payloads_are_capped() {
    let long_name = "x".repeat(70);
    let item = entry(&long_name, &"d".repeat(150));
    let (results, _) = build_inline_results("", None, std::slice::from_ref(&item));
    assert_eq!(results[0].id.chars().count(), 64);
    assert_eq!(results[0].description.chars().count(), 100);

    let args = "a".repeat(5000);
    let query = format!("cmd {args}");
    let items = [entry("cmd", "")];
    let (results, _) = build_inline_results(&query, None, &items);
    assert_eq!(results[0].message_text.chars().count(), 4096);
}

#[test]
fn catalog_is_uncapped_and_includes_all_skills() {
    let skills: Vec<(String, String)> = (0..70)
        .map(|i| (format!("filler-{i:02d}"), format!("test skill {i}")))
        .chain([("zzz-last-skill".to_owned(), "late skill".to_owned())])
        .collect();
    let rows: Vec<(&str, &str)> = skills
        .iter()
        .map(|(name, desc)| (name.as_str(), desc.as_str()))
        .collect();
    let catalog =
        collect_inline_catalog(&[("help", "Show help"), ("plan", "Plan mode")], &[], &rows);
    let names: Vec<&str> = catalog.iter().map(|item| item.name.as_str()).collect();

    assert!(names.contains(&"help") && names.contains(&"plan"));
    assert!(names.contains(&"zzz_last_skill"));
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("filler_"))
            .count(),
        70
    );
    let unique: HashSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len());
}

#[test]
fn first_occurrence_wins_and_dynamic_names_are_sanitized() {
    let core = [("help", "Core help"), ("plan", "Core plan")];
    let plugins = [
        ("plan", "Plugin plan"),
        ("plugin_tools", "List plugin tools"),
    ];
    let skills = [
        ("help", "Skill help"),
        ("中文helper", "Dropped"),
        ("zzz-last", "Late"),
    ];
    let catalog = collect_inline_catalog(&core, &plugins, &skills);
    let names: Vec<&str> = catalog.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["help", "plan", "plugin_tools", "zzz_last"]);
    assert_eq!(catalog[0].description, "Core help");
    assert_eq!(catalog[1].description, "Core plan");
}

#[test]
fn long_and_colliding_skill_names_are_clamped() {
    let reserved = "a".repeat(32);
    let long = "a".repeat(40);
    let catalog = collect_inline_catalog(&[(&reserved, "core")], &[], &[(&long, "skill")]);
    let names: Vec<&str> = catalog.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        vec![reserved.as_str(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa0"]
    );
}

#[test]
fn dynamic_descriptions_are_truncated_with_a_tail() {
    let desc = "d".repeat(120);
    let catalog = collect_inline_catalog(&[], &[], &[("skill", &desc)]);
    assert_eq!(catalog[0].description.chars().count(), 100);
    assert!(catalog[0].description.ends_with("..."));
}
