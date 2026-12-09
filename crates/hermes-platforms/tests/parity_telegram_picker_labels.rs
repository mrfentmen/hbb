//! Parity for `plugins/platforms/telegram/telegram_picker_labels.py` @ `a6d60ed`.
//!
//! Mirrors the label cases in `tests/gateway/test_telegram_model_picker.py`: short catalogs keep
//! their names, a shared namespace is cut after a dot, over-budget ids keep head and tail, and
//! look-alike ids get distinguishable labels while the callback data still carries the full id.
//! The suffix callback stands in for the adapter's plan word.

use hermes_platforms::telegram_picker_labels::{
    model_button_label, model_button_labels, shared_label_prefix, MODEL_LABEL_BUDGET,
};

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_string()).collect()
}

#[test]
fn short_catalogs_keep_their_full_names() {
    let catalog = ids(&["gpt-5.1", "gpt-5.2"]);
    assert_eq!(shared_label_prefix(&catalog), "");
    assert_eq!(
        model_button_labels(&catalog, |_| String::new()),
        vec!["gpt-5.1", "gpt-5.2"]
    );
}

#[test]
fn a_shared_namespace_is_cut_after_a_dot_and_stripped() {
    let bedrock = ids(&[
        "global.anthropic.claude-opus-4-5-20251101-v1:0",
        "global.anthropic.claude-sonnet-4-5-20250929-v1:0",
        "global.anthropic.claude-haiku-4-5-20251001-v1:0",
        "global.anthropic.claude-opus-4-1-20250805-v1:0",
    ]);
    assert_eq!(shared_label_prefix(&bedrock), "global.anthropic.");
    let labels = model_button_labels(&bedrock, |_| String::new());
    assert_eq!(
        labels,
        bedrock
            .iter()
            .map(|id| id.strip_prefix("global.anthropic.").unwrap().to_string())
            .collect::<Vec<_>>()
    );
    assert!(labels
        .iter()
        .all(|label| label.chars().count() <= MODEL_LABEL_BUDGET));
}

#[test]
fn over_budget_labels_keep_head_and_tail_next_to_the_plan_word() {
    let ns = "ri.language-model-service..language-model.";
    let first = format!("{ns}claude-4-5-sonnet-extended-thinking-20250929");
    let second = format!("{ns}claude-4-5-opus-extended-thinking-20251101");
    let catalog = ids(&[&first, &second]);
    let labels = model_button_labels(&catalog, |id| {
        if id == first {
            "Large".to_string()
        } else {
            String::new()
        }
    });

    assert_eq!(labels.len(), 2);
    assert_ne!(labels[0], labels[1]);
    assert!(labels
        .iter()
        .all(|label| label.chars().count() <= MODEL_LABEL_BUDGET));
    assert!(labels[0].starts_with("claude-4-5-s"));
    assert!(labels[0].ends_with("-20250929 · Large"));
    assert!(labels[1].starts_with("claude-4-5-o"));
    assert!(labels[1].ends_with("-20251101"));
    assert!(labels[0].contains('…'));
    assert!(!labels[0].contains(ns));
}

#[test]
fn ids_differing_in_the_middle_get_distinct_labels() {
    let tail = "-70b-instruct-awq-quantized-production-20261101";
    let a = format!("custom-llama-3-1{tail}");
    let b = format!("custom-llama-3-2{tail}");
    let reasoning =
        "custom-llama-3-1-70b-chat-distilled-reasoning-awq-quantized-production-20261101";
    let reasoner = "custom-llama-3-1-70b-chat-distilled-reasoner-awq-quantized-production-20261101";
    let catalog = ids(&[a.as_str(), b.as_str(), reasoning, reasoner]);
    let labels = model_button_labels(&catalog, |id| {
        if id == a {
            "Large".to_string()
        } else {
            String::new()
        }
    });

    assert_eq!(
        labels
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        catalog.len()
    );
    assert!(labels
        .iter()
        .all(|label| label.chars().count() <= MODEL_LABEL_BUDGET));
    assert!(labels[0].contains("3-1"));
    assert!(labels[1].contains("3-2"));
    assert!(labels[0].ends_with(" · Large"));
}

#[test]
fn differences_only_in_the_org_stay_in_the_labels() {
    let catalog = ids(&[
        "meta-llama/llama-3.1-8b-instruct",
        "nousresearch/llama-3.1-8b-instruct",
        "openai/gpt-5",
    ]);
    let first = catalog[0].clone();
    for suffix in ["", "Large"] {
        let labels = model_button_labels(&catalog, |id| {
            if id == first {
                suffix.to_string()
            } else {
                String::new()
            }
        });
        assert!(labels[0].starts_with("meta-llama/"), "{labels:?}");
        assert!(labels[1].starts_with("nousresearch/"), "{labels:?}");
        assert_eq!(labels[2], "gpt-5");
    }
}

#[test]
fn long_lookalikes_never_share_a_label() {
    let x = "x".repeat(60);
    let a = format!("{x}1{x}-one");
    let b = format!("{x}2{x}-one");
    let c = format!("{x}1{x}-two");
    let d = format!("{x}2{x}-two");
    let catalog = ids(&[&a, &b, &c, &d]);
    let labels = model_button_labels(&catalog, |_| String::new());

    assert_eq!(
        labels
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        catalog.len()
    );
    assert!(labels
        .iter()
        .all(|label| label.chars().count() <= MODEL_LABEL_BUDGET));
}

#[test]
fn a_prefix_that_would_empty_an_id_is_not_used() {
    let long = "x".repeat(50);
    let catalog = ids(&[&format!("{long}."), &format!("{long}.b")]);
    assert_eq!(shared_label_prefix(&catalog), "");

    let single = ids(&[&format!("{long}.b")]);
    assert_eq!(shared_label_prefix(&single), "");
}

#[test]
fn identical_ids_fall_back_to_a_stable_catalog_ordinal() {
    let same = "a".repeat(60);
    let catalog = ids(&[&same, &same]);
    let labels = model_button_labels(&catalog, |_| String::new());

    assert_eq!(labels.len(), 2);
    assert_ne!(labels[0], labels[1]);
    assert!(labels[0].ends_with(" #1"));
    assert!(labels[1].ends_with(" #2"));
    assert_eq!(
        model_button_label(&same, "", ""),
        format!("{}…{}", "a".repeat(14), "a".repeat(29))
    );
}
