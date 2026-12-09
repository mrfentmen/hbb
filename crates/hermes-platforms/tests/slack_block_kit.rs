//! Rust parity coverage for `plugins/platforms/slack/block_kit.py` and its
//! upstream unit test `tests/gateway/test_slack_block_kit.py` (pin a6d60ed).
//! No adapter, network, or project execution: both entry points are pure.

use hermes_platforms::slack_block_kit::{
    render_blocks, sanitize_blocks, split_text, MAX_BLOCKS, MAX_SECTION_TEXT,
};
use serde_json::{json, Value};

fn render(markdown: &str) -> Vec<Value> {
    render_blocks(markdown, None).expect("expected blocks")
}

fn rich_blocks(blocks: &[Value]) -> Vec<&Value> {
    blocks
        .iter()
        .filter(|b| b["type"] == "rich_text")
        .collect()
}

fn bullet_elements(blocks: &[Value]) -> &Vec<Value> {
    blocks[0]["elements"][0]["elements"][0]["elements"]
        .as_array()
        .expect("rich_text section elements")
}

fn assert_schema_valid(value: &Value) {
    match value {
        Value::Object(obj) => {
            let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
            if matches!(
                kind,
                "rich_text_section" | "rich_text_preformatted" | "rich_text_quote"
            ) {
                let elements = obj
                    .get("elements")
                    .and_then(Value::as_array)
                    .expect("nonempty elements list");
                assert!(!elements.is_empty(), "empty {kind} elements");
            }
            if kind == "text" {
                assert!(!obj["text"].as_str().unwrap_or("").is_empty());
            }
            if kind == "header" {
                assert!(!obj["text"]["text"].as_str().unwrap_or("").is_empty());
            }
            for child in obj.values() {
                assert_schema_valid(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                assert_schema_valid(child);
            }
        }
        _ => {}
    }
}

#[test]
fn empty_markdown_returns_none() {
    assert!(render_blocks("", None).is_none());
    assert!(render_blocks("   \n  ", None).is_none());
}

#[test]
fn header_becomes_plain_text_header_block() {
    let blocks = render("# Title");
    assert_eq!(blocks[0]["type"], json!("header"));
    assert_eq!(blocks[0]["text"]["type"], json!("plain_text"));
    assert_eq!(blocks[0]["text"]["text"], json!("Title"));
}

#[test]
fn emphasis_only_header_is_dropped_not_sent_empty() {
    assert!(render_blocks("# ***", None).is_none());
}

#[test]
fn mrkdwn_fn_is_applied_to_section_text() {
    let blocks = render_blocks("plain body", Some(&|s: &str| s.to_uppercase())).unwrap();
    assert_eq!(blocks[0]["type"], json!("section"));
    assert_eq!(blocks[0]["text"]["text"], json!("PLAIN BODY"));
}

#[test]
fn nested_bullets_produce_increasing_indent() {
    let blocks = render("- a\n  - b\n    - c");
    let rich = rich_blocks(&blocks);
    assert_eq!(rich.len(), 1);
    let indents: Vec<i64> = rich[0]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|element| element["type"] == "rich_text_list")
        .map(|element| element["indent"].as_i64().unwrap())
        .collect();
    let mut sorted = indents.clone();
    sorted.sort();
    assert_eq!(indents, sorted);
    assert!(indents.iter().max().unwrap() >= &2);
    assert_eq!(indents.iter().min().unwrap(), &0);
}

#[test]
fn slack_mrkdwn_link_in_bullet_becomes_link_element() {
    let blocks = render("- <https://example.com/x|GitLab #1> — allow `in_progress`");
    let rich = rich_blocks(&blocks);
    assert_eq!(rich.len(), 1);
    let elements = rich[0]["elements"][0]["elements"][0]["elements"]
        .as_array()
        .unwrap();
    let links: Vec<&Value> = elements
        .iter()
        .filter(|element| element["type"] == "link")
        .collect();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["url"], json!("https://example.com/x"));
    assert_eq!(links[0]["text"], json!("GitLab #1"));
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("<https://"))));
    assert!(elements.iter().any(|element| element
        .get("style")
        .and_then(|style| style.get("code"))
        .and_then(Value::as_bool)
        .unwrap_or(false)));
}

#[test]
fn markdown_link_becomes_link_element() {
    let blocks = render("- see [Hermes](https://example.com/hermes)");
    let elements = bullet_elements(&blocks);
    assert!(elements.iter().any(|element| element == &json!({
        "type": "link",
        "url": "https://example.com/hermes",
        "text": "Hermes",
    })));
}

#[test]
fn slack_mentions_in_bullet_are_not_links() {
    let blocks = render("- ping <@U123> in <#C456>");
    let elements = bullet_elements(&blocks);
    assert!(elements
        .iter()
        .all(|element| element["type"] != "link"));
    assert!(elements.contains(&json!({"type": "user", "user_id": "U123"})));
    assert!(elements.contains(&json!({"type": "channel", "channel_id": "C456"})));
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("<@") || text.contains("<#"))));
}

#[test]
fn blank_line_separated_ordered_items_stay_in_one_list() {
    let blocks = render("1. alpha\n\n1. beta\n\n1. gamma");
    let rich = rich_blocks(&blocks);
    assert_eq!(rich.len(), 1);
    let lists: Vec<&Value> = rich[0]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|element| element["type"] == "rich_text_list")
        .collect();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["elements"].as_array().unwrap().len(), 3);
}

#[test]
fn channel_mention_label_is_dropped() {
    let blocks = render("- see <#C0C6N2RF5HS|general>");
    let elements = bullet_elements(&blocks);
    assert!(elements.contains(&json!({
        "type": "channel",
        "channel_id": "C0C6N2RF5HS",
    })));
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("general"))));
}

#[test]
fn broadcast_mentions_map_to_range() {
    let blocks = render("- <!here> <!channel> <!everyone>");
    let elements = bullet_elements(&blocks);
    let ranges: Vec<&str> = elements
        .iter()
        .filter(|element| element["type"] == "broadcast")
        .map(|element| element["range"].as_str().unwrap())
        .collect();
    assert_eq!(ranges, vec!["here", "channel", "everyone"]);
}

#[test]
fn usergroup_mentions_become_usergroup_elements() {
    let blocks = render("- notify <!subteam^S0123ABC|@marketing> and <!subteam^S987XYZ>");
    let elements = bullet_elements(&blocks);
    for id in ["S0123ABC", "S987XYZ"] {
        assert!(elements.contains(&json!({"type": "usergroup", "usergroup_id": id})));
    }
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("marketing"))));
}

#[test]
fn mention_label_underscores_are_not_split_by_italic() {
    let blocks = render("- see <#C1|dev_ops_alerts> and <!subteam^S1|@eng_team_x>");
    let elements = bullet_elements(&blocks);
    assert!(elements.contains(&json!({"type": "channel", "channel_id": "C1"})));
    assert!(elements.contains(&json!({"type": "usergroup", "usergroup_id": "S1"})));
    assert!(elements
        .iter()
        .all(|element| element.get("style").is_none()));
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains('<'))));
}

#[test]
fn mention_in_quote_becomes_mention_element() {
    let blocks = render("> ping <@U123> now");
    let quote = &blocks[0]["elements"][0];
    assert_eq!(quote["type"], json!("rich_text_quote"));
    assert!(quote["elements"]
        .as_array()
        .unwrap()
        .contains(&json!({"type": "user", "user_id": "U123"})));
}

#[test]
fn mention_in_table_cell_becomes_mention_element() {
    let blocks = render("| who | note |\n| --- | --- |\n| <@U123> | ok |");
    assert_eq!(blocks[0]["type"], json!("table"));
    let cell = &blocks[0]["rows"][1][0]["elements"][0]["elements"];
    assert!(cell
        .as_array()
        .unwrap()
        .contains(&json!({"type": "user", "user_id": "U123"})));
}

#[test]
fn unmatched_angle_token_is_preserved_as_text() {
    let blocks = render("- a <b> c");
    let joined: String = bullet_elements(&blocks)
        .iter()
        .filter_map(|element| element.get("text").and_then(Value::as_str))
        .collect();
    assert!(joined.contains("a <b> c"));
}

#[test]
fn mention_inside_emphasis_keeps_style_and_mention() {
    let blocks = render("- **ping <@U123> now**");
    let elements = bullet_elements(&blocks);
    assert!(!elements.iter().any(|element| element
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("**"))));
    assert!(elements.contains(&json!({"type": "user", "user_id": "U123"})));
    assert!(elements.contains(&json!({
        "type": "text",
        "text": "ping ",
        "style": {"bold": true},
    })));
    assert!(elements.contains(&json!({
        "type": "text",
        "text": " now",
        "style": {"bold": true},
    })));

    let blocks = render("- *ping <#C456>*");
    let elements = bullet_elements(&blocks);
    assert!(elements.contains(&json!({"type": "channel", "channel_id": "C456"})));
    assert!(elements.contains(&json!({
        "type": "text",
        "text": "ping ",
        "style": {"italic": true},
    })));

    let blocks = render("- ~~hi <!here>~~");
    let elements = bullet_elements(&blocks);
    assert!(elements.contains(&json!({"type": "broadcast", "range": "here"})));
    assert!(elements.contains(&json!({
        "type": "text",
        "text": "hi ",
        "style": {"strike": true},
    })));
}

#[test]
fn pipe_table_renders_native_table_block() {
    let blocks = render("| Name | Status |\n|------|--------|\n| a | ok |\n| b | fail |");
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["type"], json!("table"));
    let rows = blocks[0]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.as_array().unwrap().len() == 2));
    assert_eq!(rows[0].to_string().matches("Name").count(), 1);
    assert!(rows[2].to_string().contains("fail"));
}

#[test]
fn table_alignment_is_carried_into_column_settings() {
    let blocks = render("| a | b | c |\n|---|---:|:--:|\n| 1 | 2 | 3 |");
    assert_eq!(blocks[0]["type"], json!("table"));
    assert_eq!(
        blocks[0]["column_settings"],
        json!([{"align": "left"}, {"align": "right"}, {"align": "center"}])
    );
}

#[test]
fn oversized_table_falls_back_to_monospace() {
    let big = format!(
        "| a | b |\n|---|---|\n{}",
        (0..120)
            .map(|i| format!("| x{i} | y |"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let blocks = render(&big);
    assert_eq!(blocks[0]["type"], json!("rich_text"));
    assert_eq!(
        blocks[0]["elements"][0]["type"],
        json!("rich_text_preformatted")
    );
}

#[test]
fn escaped_pipe_is_not_a_column_separator() {
    let blocks = render("| Expr | Meaning |\n|------|--------|\n| a \\| b | or |");
    assert_eq!(blocks[0]["type"], json!("table"));
    let body = &blocks[0]["rows"][1];
    assert_eq!(body.as_array().unwrap().len(), 2);
    assert!(body[0].to_string().contains('|'));
}

#[test]
fn too_many_blocks_returns_none() {
    let markdown = vec!["---"; MAX_BLOCKS + 10].join("\n\n");
    assert!(render_blocks(&markdown, None).is_none());
}

#[test]
fn ragged_and_empty_table_cells_are_schema_valid() {
    let blocks = render("| x | y | z |\n| --- | --- | --- |\n| 1 |  | 3 |\n| 4 |");
    assert_eq!(blocks[0]["type"], json!("table"));
    assert_schema_valid(&Value::Array(blocks));
}

#[test]
fn empty_code_fence_quote_and_list_item_are_schema_valid() {
    let blocks = render("```\n```\n\n> \n\n- \n- real item");
    assert_schema_valid(&Value::Array(blocks));
}

#[test]
fn oversized_section_text_is_clamped() {
    let blocks = vec![json!({
        "type": "section",
        "text": {"type": "mrkdwn", "text": "x".repeat(3500)},
    })];
    let out = sanitize_blocks(&blocks).unwrap();
    let text = out[0]["text"]["text"].as_str().unwrap();
    assert!(text.chars().count() <= MAX_SECTION_TEXT);
    assert!(text.ends_with('…'));
}

#[test]
fn html_escape_inflated_approval_update_is_clamped() {
    let inflated = format!("{}{}", "a".repeat(2990), "&amp;".repeat(10));
    assert_eq!(inflated.chars().count(), 3040);
    let blocks = vec![
        json!({
            "type": "section",
            "text": {"type": "mrkdwn", "text": inflated},
        }),
        json!({
            "type": "context",
            "elements": [{"type": "mrkdwn", "text": "✅ ok"}],
        }),
    ];
    let out = sanitize_blocks(&blocks).unwrap();
    assert!(out[0]["text"]["text"].as_str().unwrap().chars().count() <= MAX_SECTION_TEXT);
    assert_eq!(out[1], blocks[1]);
}

#[test]
fn null_column_settings_entries_are_fixed() {
    let table = json!({
        "type": "table",
        "rows": [[{"type": "rich_text", "elements": []}]],
        "column_settings": [null, {"align": "center"}, null],
    });
    let out = sanitize_blocks(&[table]).unwrap();
    assert_eq!(out[0]["column_settings"], json!([{}, {"align": "center"}]));
    assert!(out[0]["column_settings"]
        .as_array()
        .unwrap()
        .iter()
        .all(Value::is_object));
}

#[test]
fn all_null_column_settings_are_dropped() {
    let table = json!({
        "type": "table",
        "rows": [[{"type": "rich_text", "elements": []}]],
        "column_settings": [null, null],
    });
    let out = sanitize_blocks(&[table]).unwrap();
    assert!(out[0].get("column_settings").is_none());
}

#[test]
fn sanitize_drops_empty_blocks_and_caps_payload() {
    let mut blocks: Vec<Value> = vec![json!({"type": "section", "text": {"type": "mrkdwn", "text": " "}})];
    blocks.extend(
        (0..MAX_BLOCKS + 5)
            .map(|_| json!({"type": "divider"})),
    );
    let out = sanitize_blocks(&blocks).unwrap();
    assert_eq!(out.len(), MAX_BLOCKS);
}

#[test]
fn fenced_split_every_chunk_balanced() {
    let text = format!(
        "```\n{}\n```",
        (0..30)
            .map(|_| "y".repeat(20))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let chunks = split_text(&text, 100);
    assert!(chunks.len() >= 2);
    for (index, chunk) in chunks.iter().enumerate() {
        assert_eq!(
            chunk.matches("```").count() % 2,
            0,
            "chunk {index} has unbalanced fences"
        );
    }
}
