//! Behavior contract for the port of
//! `plugins/platforms/telegram/telegram_entities.py` (pinned `a6d60ed`).
//! Every case is an upstream test reshaped onto Bot API JSON; no network.

use hermes_platforms::telegram_entities::{
    addressing_sources, addressing_text, expand_link_entities, expand_quote_link_entities,
    rich_message_filter, rich_message_text, utf16_byte_index, utf16_len,
};
use serde_json::json;

// Assembled so no non-loopback URL literal enters the platform test tree.
fn url(path: &str) -> String {
    format!("{}{}", concat!("https://", "example.com"), path)
}

fn github_url() -> String {
    format!("{}{}", concat!("https://", "github.com"), "/Cysharp/R3")
}

#[test]
fn rich_blocks_flatten_tables_details_math_links_and_emoji() {
    let hidden = url("/?u=@hermes_bot");
    let visible = url("/a");
    let blocks = json!([
        {"type": "table", "cells": [
            [{"text": "Model"}, {"text": "Price"}],
            [{"text": "HD103UJ"}, {"text": "20 EUR"}]
        ]},
        {"type": "details", "summary": "Specs", "blocks": [{"type": "paragraph", "text": "1TB"}]},
        {"type": "mathematical_expression", "expression": "E=mc^2"},
        {"type": "paragraph", "text": [
            "ad ",
            {"type": "url", "text": "here", "url": hidden},
            " ",
            {"type": "url", "text": visible, "url": visible},
            " ",
            {"type": "mathematical_expression", "expression": "x^2"},
            " ",
            {"type": "custom_emoji", "custom_emoji_id": "5", "alternative_text": "👍"}
        ]}
    ]);
    let message = json!({"api_kwargs": {"rich_message": {"blocks": blocks}}});
    let expected = format!(
        "Model | Price\nHD103UJ | 20 EUR\nSpecs\n1TB\nE=mc^2\n\
         ad here ({hidden}) {visible} x^2 👍"
    );

    assert_eq!(rich_message_text(&message, false, None), expected);
    assert!(!rich_message_text(&message, true, None).contains("@hermes_bot"));
}

#[test]
fn rich_blocks_mask_code_and_skip_malformed_branches() {
    let blocks = json!([
        {"type": "paragraph", "text": ["See ", {"type": "bold", "children": ["the plan"]}]},
        {"type": "list", "items": [{"label": "1.", "blocks": [{"type": "paragraph", "text": "ship it"}]}]},
        {"type": "list", "items": [{"label": "-", "text": "bare"}, 5]},
        {"type": "paragraph", "text": [
            {"type": "code", "text": "secret"}, {"type": "pre", "text": "hidden"}
        ]},
        {"type": "paragraph", "text": "visible"}
    ]);
    let message = json!({"rich_message": {"blocks": blocks}});

    assert_eq!(
        rich_message_text(&message, false, None),
        "See the plan\n1. ship it\n- bare\nsecrethidden\nvisible"
    );
    assert_eq!(
        rich_message_text(&message, true, None),
        "See the plan\n1. ship it\n- bare\n\u{fffc}\u{fffc}\nvisible"
    );
    let malformed = json!({"rich_message": {"blocks": [
        {"type": "list", "items": 5},
        {"type": "table", "cells": 5},
        {"type": "paragraph", "text": "ok"}
    ]}});
    assert_eq!(rich_message_text(&malformed, false, None), "ok");
}

#[test]
fn rich_blocks_beyond_the_depth_cap_are_dropped() {
    let mut block = json!({"type": "paragraph", "text": "leaf"});
    let mut span = json!("deep");
    for _ in 0..2000 {
        block = json!({"type": "quote", "blocks": [block]});
        span = json!({"type": "bold", "children": [span]});
    }
    let message = json!({"rich_message": {"blocks": [
        {"type": "paragraph", "text": ["top ", {"type": "bold", "text": "line"}]},
        block,
        {"type": "paragraph", "text": span}
    ]}});

    assert_eq!(rich_message_text(&message, false, None), "top line");
}

#[test]
fn hidden_links_in_text_and_caption_are_inlined() {
    let link = github_url();
    let text = json!({
        "text": "Ссылка: тут\n#tag",
        "entities": [{"type": "text_link", "offset": 8, "length": 3, "url": link.clone()}]
    });
    let expanded = expand_link_entities(&text);
    assert!(expanded.contains(&link));
    assert!(expanded.starts_with(&format!("Ссылка: тут ({link})")));

    let caption = json!({
        "caption": "Смотри тут проект",
        "caption_entities": [{"type": "text_link", "offset": 7, "length": 3,
                              "url": url("/x")}]
    });
    assert_eq!(
        expand_link_entities(&caption),
        format!("Смотри тут ({}) проект", url("/x"))
    );
}

#[test]
fn utf16_offsets_surrogates_and_malformed_entities() {
    let emoji_link = url("/emoji");
    let emoji = json!({
        "text": "🔥 тут",
        "entities": [{"type": "text_link", "offset": 3, "length": 3, "url": emoji_link.clone()}]
    });
    assert_eq!(
        expand_link_entities(&emoji),
        format!("🔥 тут ({emoji_link})")
    );
    assert_eq!(utf16_len("🔥 тут"), 7);
    assert_eq!(utf16_byte_index("🔥 тут", 3), Some(4));
    assert_eq!(utf16_byte_index("🔥 тут", 1), None);

    let mid_surrogate = json!({
        "text": "🔥 link",
        "entities": [{"type": "text_link", "offset": 1, "length": 1,
                      "url": url("/mid-surrogate")}]
    });
    assert_eq!(expand_link_entities(&mid_surrogate), "🔥 link");

    for entity in [
        json!({"type": "text_link", "offset": 1, "length": 99, "url": url("/past-end")}),
        json!({"type": "text_link", "offset": 0, "length": 1, "url": 123}),
        json!({"type": "text_link", "offset": "invalid", "length": 1,
               "url": url("/bad-offset")}),
    ] {
        let message = json!({"text": "abc", "entities": [entity]});
        assert_eq!(expand_link_entities(&message), "abc");
    }

    let caption_entities = json!({
        "text": "plain text",
        "caption": "linked caption",
        "caption_entities": [{"type": "text_link", "offset": 0, "length": 6,
                              "url": url("/caption")}]
    });
    assert_eq!(expand_link_entities(&caption_entities), "plain text");
}

#[test]
fn expansion_is_idempotent_and_self_links_are_not_duplicated() {
    let link = github_url();
    let message = json!({
        "text": "Ссылка: тут\n#tag",
        "entities": [{"type": "text_link", "offset": 8, "length": 3, "url": link.clone()}]
    });
    let expanded = expand_link_entities(&message);
    let repeated = json!({
        "text": expanded.clone(),
        "entities": [{"type": "text_link", "offset": 8, "length": 3, "url": link.clone()}]
    });
    assert_eq!(expand_link_entities(&repeated), expanded);

    let self_url = url("/self");
    let self_link = json!({
        "text": format!("see {self_url} now"),
        "entities": [{"type": "text_link", "offset": 4, "length": self_url.len(),
                      "url": self_url.clone()}]
    });
    assert_eq!(
        expand_link_entities(&self_link),
        format!("see {self_url} now")
    );
}

#[test]
fn quote_links_use_replied_utf16_offsets_and_caption_entities() {
    let link = url("/d");
    let replied = json!({
        "text": "🔥 see docs here",
        "entities": [{"type": "text_link", "offset": 7, "length": 4, "url": link.clone()}]
    });
    assert_eq!(
        expand_quote_link_entities(&json!({"text": "docs here", "position": 7}), &replied),
        format!("docs ({link}) here")
    );
    assert_eq!(
        expand_quote_link_entities(&json!({"text": "see docs", "position": 3}), &replied),
        format!("see docs ({link})")
    );

    let weekly = url("/w");
    let caption = json!({
        "caption": "Chart: weekly",
        "caption_entities": [{"type": "text_link", "offset": 7, "length": 6, "url": weekly.clone()}]
    });
    assert_eq!(
        expand_quote_link_entities(&json!({"text": "weekly", "position": 7}), &caption),
        format!("weekly ({weekly})")
    );
}

#[test]
fn quote_cut_through_a_link_is_left_alone() {
    let replied = json!({
        "text": "read the full report",
        "entities": [{"type": "text_link", "offset": 9, "length": 11, "url": url("/r")}]
    });
    assert_eq!(
        expand_quote_link_entities(&json!({"text": "read the full", "position": 0}), &replied),
        "read the full"
    );
}

#[test]
fn cron_delivery_header_is_kept_on_a_partial_quote() {
    let replied = json!({
        "text": "Cronjob Response: nightly-ops\n-------------\n\nDeploy prod now.",
        "entities": []
    });
    let quoted = expand_quote_link_entities(
        &json!({"text": "Deploy prod now.", "position": 44}),
        &replied,
    );
    assert_eq!(quoted, "Cronjob Response: nightly-ops\n…\nDeploy prod now.");

    let plain = json!({"text": "Deploy prod now, said the user.", "entities": []});
    assert_eq!(
        expand_quote_link_entities(&json!({"text": "Deploy prod now", "position": 0}), &plain),
        "Deploy prod now"
    );
}

#[test]
fn addressing_sources_cover_text_caption_and_rich_blocks() {
    let text = json!({
        "text": "@hermes_bot /start",
        "entities": [{"type": "mention", "offset": 0, "length": 11}]
    });
    let sources = addressing_sources(&text);
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0].text, "@hermes_bot /start");
    assert_eq!(sources[0].entities.len(), 1);
    assert!(sources[1].text.is_empty());
    assert_eq!(addressing_text(&text), "@hermes_bot /start");

    let caption = json!({
        "caption": "see docs",
        "caption_entities": [{"type": "text_link", "offset": 4, "length": 4,
                              "url": url("/d")}]
    });
    assert_eq!(addressing_text(&caption), "see docs");

    let rich = json!({"rich_message": {"blocks": [{"type": "paragraph", "text": [
        "hello ",
        {"type": "url", "text": "there", "url": url("/?u=@hermes_bot")}
    ]}]}});
    assert_eq!(addressing_text(&rich), "hello there");
    let sources = addressing_sources(&rich);
    assert_eq!(sources.len(), 3);
    assert_eq!(sources[2].text, "hello \u{fffc}");
    assert!(sources[2].entities.is_empty());
}

#[test]
fn synthesized_rich_entities_follow_regex_boundaries() {
    let rich = json!({"rich_message": {"blocks": [{"type": "paragraph", "text": [
        "🔥 /start@hermes_bot @alice @x `@tagged /x@nope @a_b @hidden_bot ",
        {"type": "text_link", "text": "@masked", "url": url("/?u=@bot")}
    ]}]}});
    let sources = addressing_sources(&rich);
    let summary: Vec<(String, u64, u64)> = sources[2]
        .entities
        .iter()
        .map(|entity| {
            (
                entity["type"].as_str().unwrap().to_owned(),
                entity["offset"].as_u64().unwrap(),
                entity["length"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("bot_command".to_owned(), 3, 17),
            ("bot_command".to_owned(), 40, 7),
            ("mention".to_owned(), 21, 6),
            ("mention".to_owned(), 48, 4),
            ("mention".to_owned(), 53, 11),
        ]
    );
}

#[test]
fn rich_only_filter_leaves_media_to_the_media_handler() {
    let rich = json!({"api_kwargs": {"rich_message": {"blocks": [
        {"type": "paragraph", "text": "look at this"}
    ]}}});
    assert!(rich_message_filter(&rich));

    let media = json!({
        "photo": [{"file_id": "f"}],
        "effective_attachment": [{"file_id": "f"}],
        "api_kwargs": {"rich_message": {"blocks": [{"type": "paragraph", "text": "look at this"}]}}
    });
    assert!(!rich_message_filter(&media));

    let plain = json!({"text": "plain", "api_kwargs": rich["api_kwargs"].clone()});
    assert!(!rich_message_filter(&plain));
}
