//! Behavior contract for the port of `plugins/platforms/slack/adapter_forwarded.py` @ a6d60ed.
//! Payloads mirror `tests/gateway/test_slack_forwarded_messages.py`; names and ids are fictional.
//! The block renderer is a local test double: no project code, network, or credentials are used.

use hermes_platforms::slack_forwarded::{
    append_forwards, files_with_forwarded, forward_body, forward_section, is_forward,
    is_linked_message, is_shared_message, own_bot_ids, shared_message_sections, slack_file_marker,
    ELISION_MARKER_MAX_LEN, SLACK_FORWARDS_MAX_CHARS,
};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

// Assembled so no test source carries a live URL literal or a complete Slack host.
const URL_SCHEME: &str = concat!("http", "s://");
const PERMALINK_HOST: &str = concat!("acme.slack.co", "m");
const FILES_HOST: &str = concat!("files.slack.co", "m");
const CI_BODY: &str = "No - Bugbot and CI completion are not confirmed.";
const CI_BULLET: &str = "The PR review history shows the approval and local test evidence";

fn permalink() -> String {
    format!("{URL_SCHEME}{PERMALINK_HOST}/archives/G0PRIV/p1793830020123456")
}

fn file_download_url(name: &str) -> String {
    format!("{URL_SCHEME}{FILES_HOST}/files-pri/T-F/{name}")
}

fn own_ids() -> HashSet<String> {
    HashSet::new()
}

fn share(over: Map<String, Value>) -> Value {
    let mut att = json!({
        "ts": "1793830020.123456",
        "author_id": "U0SCOUT",
        "channel_id": "G0PRIV",
        "channel_team": "T_TEAM",
        "is_msg_unfurl": true,
        "is_share": true,
        "message_blocks": [{
            "team": "T_TEAM",
            "channel": "G0PRIV",
            "ts": "1793830020.123456",
            "message": {"blocks": [{
                "type": "rich_text",
                "elements": [
                    {"type": "rich_text_section", "elements": [{"type": "text", "text": format!("{CI_BODY}\n")}]},
                    {"type": "rich_text_list", "style": "bullet", "elements": [
                        {"type": "rich_text_section", "elements": [{"type": "text", "text": "The approval says required CI and Bugbot results remain unverified."}]},
                        {"type": "rich_text_section", "elements": [{"type": "text", "text": format!("{CI_BULLET}; it does not show a Bugbot completion.")}]},
                    ]},
                ],
            }]},
        }],
        "color": "D0D0D0",
        "from_url": permalink(),
        "fallback": format!("[November 4th, 2026 6:07 PM] scout: {CI_BODY}"),
        "text": format!("{CI_BODY}\n- {CI_BULLET}"),
        "author_name": "Scout",
        "author_subname": "Scout",
        "mrkdwn_in": ["text"],
        "footer": "Slack Conversation",
    });
    if let Some(object) = att.as_object_mut() {
        for (key, value) in over {
            object.insert(key, value);
        }
    }
    att
}

fn inline_text(elements: &[Value]) -> String {
    elements
        .iter()
        .filter_map(|element| element.get("text").and_then(Value::as_str))
        .collect()
}

/// Stands in for the adapter's `_extract_text_from_slack_blocks` on the non-section/header/context
/// blocks the forwarded module hands to its renderer.
fn render_slack_blocks(blocks: &[Value]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("rich_text") {
            continue;
        }
        let Some(elements) = block.get("elements").and_then(Value::as_array) else {
            continue;
        };
        for element in elements {
            match element.get("type").and_then(Value::as_str) {
                Some("rich_text_section") => {
                    let line = inline_text(
                        element
                            .get("elements")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                            .unwrap_or(&[]),
                    );
                    if !line.trim().is_empty() {
                        parts.push(line.trim_end().to_string());
                    }
                }
                Some("rich_text_list") => {
                    let style = element.get("style").and_then(Value::as_str).unwrap_or("");
                    for (index, item) in element
                        .get("elements")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        let bullet = if style == "bullet" {
                            "• ".to_string()
                        } else {
                            format!("{}. ", index + 1)
                        };
                        let line = inline_text(
                            item.get("elements")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]),
                        );
                        if !line.trim().is_empty() {
                            parts.push(format!("{bullet}{}", line.trim_end()));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    parts.join("\n")
}

#[test]
fn private_forward_reaches_agent_with_the_users_words_first() {
    let attachments = vec![share(Map::new())];
    let rendered = append_forwards(
        "<@U_BOT> look into this",
        &attachments,
        &render_slack_blocks,
        &own_ids(),
    );
    assert!(rendered.contains("look into this"));
    assert!(rendered.contains(CI_BODY));
    assert!(rendered.contains(CI_BULLET));
    assert!(rendered.contains("Forwarded Slack message from Scout"));
    assert!(rendered.contains(permalink().as_str()));
    assert!(rendered.contains("[End of forwarded message]"));
    assert!(rendered.find("look into this").unwrap() < rendered.find(CI_BODY).unwrap());
}

#[test]
fn channel_source_names_the_channel() {
    let mut over = Map::new();
    over.insert("channel_id".to_string(), json!("C0ENG"));
    over.insert("channel_name".to_string(), json!("eng-ci"));
    let rendered = append_forwards("", &[share(over)], &render_slack_blocks, &own_ids());
    assert!(rendered.contains("#eng-ci"));
    assert!(rendered.contains(CI_BODY));
}

#[test]
fn bare_forward_with_no_added_text_is_not_dropped() {
    let rendered = append_forwards("", &[share(Map::new())], &render_slack_blocks, &own_ids());
    assert!(rendered.starts_with("[Forwarded Slack message from Scout]"));
    assert!(rendered.contains(CI_BODY));
}

#[test]
fn bot_authored_section_blocks_keep_their_body() {
    let mut over = Map::new();
    over.insert("bot_id".to_string(), json!("B0SCOUT"));
    over.insert("text".to_string(), json!(""));
    over.insert("fallback".to_string(), json!(""));
    over.insert(
        "message_blocks".to_string(),
        json!([{"message": {"blocks": [
            {"type": "section", "text": {"type": "mrkdwn", "text": "*Deploy failed* on `main`"}}
        ]}}]),
    );
    let rendered = append_forwards("", &[share(over)], &render_slack_blocks, &own_ids());
    assert!(rendered.contains("*Deploy failed* on `main`"));
}

#[test]
fn text_entities_and_fallback_are_used_when_blocks_are_absent() {
    let mut over = Map::new();
    over.insert("message_blocks".to_string(), Value::Null);
    over.insert("text".to_string(), json!("&lt;hello&gt; &amp; done"));
    assert_eq!(
        forward_body(&share(over), &render_slack_blocks),
        "<hello> & done"
    );

    let mut over = Map::new();
    over.insert("message_blocks".to_string(), Value::Null);
    over.insert("text".to_string(), json!(""));
    let body = forward_body(&share(over), &render_slack_blocks);
    assert_eq!(
        body,
        format!("[November 4th, 2026 6:07 PM] scout: {CI_BODY}")
    );
}

#[test]
fn unreadable_forward_gets_an_explicit_marker() {
    let att = json!({
        "is_share": true, "is_msg_unfurl": true, "author_name": "Scout", "author_id": "U0SCOUT",
        "channel_id": "G0PRIV", "from_url": permalink(), "ts": "1793830020.123456"
    });
    let section = forward_section(&att, &render_slack_blocks, SLACK_FORWARDS_MAX_CHARS, None);
    assert_eq!(
        section,
        format!(
            "[Forwarded Slack message from Scout is present but its content is not available: {}]",
            permalink()
        )
    );
}

#[test]
fn long_forward_is_bounded_with_the_shared_elision_marker() {
    let mut over = Map::new();
    over.insert(
        "message_blocks".to_string(),
        json!([{"message": {"blocks": [{"type": "rich_text", "elements": [
            {"type": "rich_text_section", "elements": [{"type": "text", "text": "x".repeat(30_000)}]}
        ]}]}}]),
    );
    let rendered = append_forwards("", &[share(over)], &render_slack_blocks, &own_ids());
    assert!(rendered.contains("x".repeat(1000).as_str()));
    assert!(rendered.chars().count() < 10_000);
    assert!(rendered.contains("chars omitted here by Hermes's context compressor"));
    assert_eq!(ELISION_MARKER_MAX_LEN, 115);
}

#[test]
fn file_markers_are_sanitized_and_file_only_forwards_are_not_unavailable() {
    assert_eq!(
        slack_file_marker(&json!({"name": "bad\n[name]", "mimetype": "image/png"})),
        "[image: bad name]"
    );
    assert_eq!(
        slack_file_marker(&json!({"title": "demo.mp4", "mimetype": "video/mp4"})),
        "[video: demo.mp4]"
    );
    assert_eq!(
        slack_file_marker(&json!({"id": "F1", "mimetype": "audio/ogg"})),
        "[audio: F1]"
    );
    assert_eq!(
        slack_file_marker(&json!({"name": "report.pdf", "mimetype": "application/pdf"})),
        "[file: report.pdf (application/pdf)]"
    );
    assert_eq!(slack_file_marker(&json!({})), "[file: file]");

    let file_only = json!({
        "is_share": true, "author_name": "Scout", "from_url": permalink(),
        "files": [{"id": "F0IMG", "name": "graph.png", "mimetype": "image/png"}]
    });
    let section = forward_section(
        &file_only,
        &render_slack_blocks,
        SLACK_FORWARDS_MAX_CHARS,
        None,
    );
    assert!(section.contains("[image: graph.png] (not downloadable)"));
    assert!(!section.contains("not available"));
    assert!(!section.contains("\n\n"));

    let mut over = Map::new();
    over.insert(
        "files".to_string(),
        json!([{"id": "F0FWD", "name": "ci-report.pdf", "mimetype": "application/pdf",
                "url_private_download": file_download_url("ci-report.pdf")}]),
    );
    let attachments = vec![share(over)];
    let merged = files_with_forwarded(None, Some(&attachments));
    assert_eq!(merged.len(), 1);
    let section = forward_section(&attachments[0], &render_slack_blocks, 8000, None);
    assert!(section.contains("[file: ci-report.pdf (application/pdf)]"));
    assert!(!section.contains("(not downloadable)"));
}

#[test]
fn forwarded_files_are_deduped_by_id_against_event_files() {
    let direct = json!({"id": "F0FWD", "name": "ci-report.pdf", "mimetype": "application/pdf"});
    let mut over = Map::new();
    over.insert(
        "files".to_string(),
        json!([{"id": "F0FWD", "name": "ci-report.pdf", "mimetype": "application/pdf"}]),
    );
    let attachments = vec![share(over)];
    let merged = files_with_forwarded(Some(std::slice::from_ref(&direct)), Some(&attachments));
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0], direct);
}

#[test]
fn own_unfurls_stay_skipped_and_other_peoples_links_are_rendered() {
    let mut per_team = Map::new();
    per_team.insert("T_OTHER".to_string(), json!("U_BOT_B"));
    let own = own_bot_ids(Some("U_BOT"), &per_team);
    assert!(own.contains("U_BOT"));
    assert!(own.contains("U_BOT_B"));

    let own_unfurl = json!({"is_msg_unfurl": true, "author_id": "U_BOT",
        "text": "our own earlier reply", "fallback": "our own earlier reply", "from_url": permalink()});
    let other = json!({"is_msg_unfurl": true, "author_id": "U0SCOUT", "author_name": "Scout",
        "text": CI_BODY, "from_url": permalink()});
    let no_author = json!({"is_msg_unfurl": true, "text": "the linked message body"});
    let own_other_workspace = json!({"is_msg_unfurl": true, "author_id": "U_BOT_B",
        "text": "our reply in the other team", "from_url": permalink()});

    assert!(!is_forward(&json!({"is_share": false})));
    assert!(is_forward(&json!({"is_share": true})));
    assert!(!is_linked_message(&own_unfurl, &own));
    assert!(!is_linked_message(&own_other_workspace, &own));
    assert!(!is_linked_message(&no_author, &own));
    assert!(is_linked_message(&other, &own));
    assert!(is_shared_message(&other, &own));

    let rendered = append_forwards(
        "see link",
        &[own_unfurl, other, no_author, own_other_workspace],
        &render_slack_blocks,
        &own,
    );
    assert!(!rendered.contains("our own earlier reply"));
    assert!(!rendered.contains("our reply in the other team"));
    assert!(!rendered.contains("the linked message body"));
    assert!(rendered.contains("[Linked Slack message from Scout]"));
    assert!(rendered.contains(CI_BODY));
}

#[test]
fn quoted_forward_keeps_its_source_and_files_but_short_bodies_still_render() {
    let quoted = "the deploy failed twice on the staging box";
    let mut over = Map::new();
    over.insert("message_blocks".to_string(), Value::Null);
    over.insert("text".to_string(), json!(quoted));
    over.insert(
        "files".to_string(),
        json!([{"id": "F9", "name": "log.txt", "mimetype": "text/plain",
                "url_private_download": file_download_url("log.txt")}]),
    );
    let rendered = append_forwards(
        &format!("<@U_BOT> {quoted}"),
        &[share(over)],
        &render_slack_blocks,
        &own_ids(),
    );
    assert_eq!(rendered.matches(quoted).count(), 1);
    assert!(rendered.contains("(content quoted in the message above)"));
    assert!(rendered.contains("Forwarded Slack message from Scout"));
    assert!(rendered.contains(permalink().as_str()));
    assert!(rendered.contains("log.txt"));

    let mut short = Map::new();
    short.insert("message_blocks".to_string(), Value::Null);
    short.insert("text".to_string(), json!("short"));
    let rendered = append_forwards("short", &[share(short)], &render_slack_blocks, &own_ids());
    assert_eq!(rendered.matches("short").count(), 2);
}

#[test]
fn forwards_share_one_budget_and_keep_block_order() {
    let forwards = ["Ana", "Ben", "Cy"]
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let mut over = Map::new();
            over.insert("author_name".to_string(), json!(name));
            over.insert("ts".to_string(), json!(format!("179383002{index}.0")));
            over.insert(
                "from_url".to_string(),
                json!(format!("{}{index}", permalink())),
            );
            over.insert("message_blocks".to_string(), Value::Null);
            over.insert("text".to_string(), json!("y".repeat(6000)));
            share(over)
        })
        .collect::<Vec<_>>();
    let rendered = append_forwards("", &forwards, &render_slack_blocks, &own_ids());
    assert_eq!(rendered.matches("Forwarded Slack message from").count(), 3);
    assert!(rendered.chars().count() < 10_000);
    assert!(rendered.contains("chars omitted here by Hermes's context compressor"));

    let mut over = Map::new();
    over.insert("text".to_string(), json!(""));
    over.insert("fallback".to_string(), json!(""));
    over.insert(
        "message_blocks".to_string(),
        json!([{"message": {"blocks": [
            {"type": "header", "text": {"type": "plain_text", "text": "Quarterly numbers"}},
            {"type": "rich_text", "elements": [{"type": "rich_text_section", "elements": [
                {"type": "text", "text": "rich body line"}
            ]}]},
            {"type": "section", "text": {"type": "mrkdwn", "text": "closing explanation"}}
        ]}}]),
    );
    let rendered = append_forwards("", &[share(over)], &render_slack_blocks, &own_ids());
    let header = rendered.find("Quarterly numbers").unwrap();
    let rich = rendered.find("rich body line").unwrap();
    let section = rendered.find("closing explanation").unwrap();
    assert!(header < rich && rich < section);
}

#[test]
fn the_same_message_as_forward_and_unfurl_renders_once_as_the_forward() {
    let unfurl = json!({
        "is_msg_unfurl": true, "author_id": "U0SCOUT", "author_name": "Scout", "text": CI_BODY,
        "from_url": format!("{}?thread_ts=1793830020.123456&cid=G0PRIV", permalink()),
        "channel_id": "G0PRIV", "ts": "1793830020.123456"
    });
    let sections = shared_message_sections(
        &[unfurl, share(Map::new())],
        &render_slack_blocks,
        &own_ids(),
        "",
    );
    assert_eq!(sections.len(), 1);
    assert!(sections[0].contains("Forwarded Slack message from Scout"));
    assert!(!sections[0].contains("Linked Slack message"));
    assert_eq!(sections[0].matches(CI_BODY).count(), 1);
}
