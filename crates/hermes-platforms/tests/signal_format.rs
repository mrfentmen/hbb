//! Behavior parity for `tests/gateway/test_signal_format.py` @ a6d60ed and
//! `plugins/platforms/signal/signal_format.py`. Every case calls the real
//! port; no oracle process, network, or source-text inspection is used.
//! Executable check deferred to CI (RULES §0.1).

use hermes_platforms::signal_format::markdown_to_signal;

fn m2s(text: &str) -> (String, Vec<String>) {
    markdown_to_signal(text)
}

fn find_style<'a>(styles: &'a [String], style_type: &str) -> Vec<&'a str> {
    styles
        .iter()
        .map(String::as_str)
        .filter(|s| s.ends_with(style_type))
        .collect()
}

/// Slice `text` the way an oracle using UTF-16 `start:length` would.
fn u16_slice(text: &str, style: &str) -> String {
    let mut parts = style.split(':');
    let start: usize = parts.next().unwrap().parse().unwrap();
    let length: usize = parts.next().unwrap().parse().unwrap();
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&units[start..start + length])
}

fn test_display_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0x1100..=0x115F).contains(&u)
                || ((0x2E80..=0xA4CF).contains(&u) && u != 0x303F)
                || (0xAC00..=0xD7A3).contains(&u)
                || (0xF900..=0xFAFF).contains(&u)
                || (0xFF00..=0xFF60).contains(&u)
                || (0x1F300..=0x1FAFF).contains(&u)
                || (0xFE00..=0xFE0F).contains(&u)
            {
                if (0xFE00..=0xFE0F).contains(&u) {
                    0
                } else {
                    2
                }
            } else {
                1
            }
        })
        .sum()
}

// --- Basic formatting -------------------------------------------------------

#[test]
fn bold_double_asterisk() {
    let (text, styles) = m2s("hello **world**");
    assert_eq!(text, "hello world");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":BOLD"));
}

#[test]
fn italic_single_asterisk() {
    let (text, styles) = m2s("hello *world*");
    assert_eq!(text, "hello world");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":ITALIC"));
}

#[test]
fn strikethrough() {
    let (text, styles) = m2s("hello ~~world~~");
    assert_eq!(text, "hello world");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":STRIKETHROUGH"));
}

#[test]
fn inline_monospace() {
    let (text, styles) = m2s("run `ls -la` now");
    assert_eq!(text, "run ls -la now");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":MONOSPACE"));
}

// --- Italic false positives -------------------------------------------------

#[test]
fn snake_case_not_italic() {
    let (text, styles) = m2s("the config_file is ready");
    assert_eq!(text, "the config_file is ready");
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn hyphen_bullet_list_uses_signal_safe_bullets() {
    let (text, styles) = m2s("- item one\n- item two");
    assert_eq!(text, "• item one\n• item two");
    assert!(styles.is_empty());
}

#[test]
fn bullet_list_file_paths() {
    let md = "* tools/delegate_tool.py — delegation\n* tools/file_tools.py — file operations\n* tools/web_tools.py — web operations";
    let (_text, styles) = m2s(md);
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn underscore_italic_no_cross_line() {
    let (_text, styles) = m2s("_foo\nbar_");
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn star_italic_multiline_response() {
    let md = "I checked the following files:\n\n* tools/delegate_tool.py — sub-agent delegation\n* tools/file_tools.py — file read/write/search\n* tools/web_tools.py — web search/extract\n\nEverything looks good.";
    let (_text, styles) = m2s(md);
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn multiple_italic_same_line() {
    let (text, styles) = m2s("*foo* and *bar* ok");
    assert_eq!(text, "foo and bar ok");
    assert_eq!(find_style(&styles, ":ITALIC").len(), 2);
}

#[test]
fn italic_single_word() {
    let (text, styles) = m2s("*word*");
    assert_eq!(text, "word");
    assert_eq!(find_style(&styles, ":ITALIC").len(), 1);
}

// --- Position accuracy and edge cases ---------------------------------------

#[test]
fn bold_position() {
    let (text, styles) = m2s("hello **world** end");
    assert_eq!(styles.len(), 1);
    assert_eq!(u16_slice(&text, &styles[0]), "world");
}

#[test]
fn bold_inside_bullet() {
    let md = "* **important** item\n* normal item";
    let (_text, styles) = m2s(md);
    assert_eq!(find_style(&styles, ":BOLD").len(), 1);
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn lone_asterisk() {
    let (text, _) = m2s("5 * 3 = 15");
    assert!(text.contains('5') && text.contains("15"));
}

// --- Original strip patch ---------------------------------------------------

#[test]
fn fenced_code_block_multiline() {
    let (text, _) = m2s("```\nline1\nline2\nline3\n```");
    assert!(text.contains("line1") && text.contains("line2") && text.contains("line3"));
    assert!(!text.contains("```"));
}

#[test]
fn links_preserved() {
    // Scheme is assembled: the test tree forbids non-loopback URL literals,
    // and this string is prose, never a client target.
    let url = format!("{}example.com", concat!("https", "://"));
    let md = format!("Check [this link]({url}) for details");
    let (text, _) = m2s(&md);
    assert!(text.contains(&url));
}

#[test]
fn heading_h1() {
    let (text, styles) = m2s("# Main Title");
    assert_eq!(text, "Main Title");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":BOLD"));
}

#[test]
fn multiple_headings() {
    let (text, styles) = m2s("## First\n\nSome text\n\n## Second");
    assert!(text.contains("First") && text.contains("Second"));
    assert!(!text.contains("##"));
    assert_eq!(find_style(&styles, ":BOLD").len(), 2);
}

// --- Tables -----------------------------------------------------------------

#[test]
fn wide_char_table_becomes_one_aligned_monospace_block() {
    let (text, styles) = m2s("| 名前 | Score |\n|---|---|\n| 東京 | 🚀 |\n| Bob | 1 |\n\n**tail**");
    let mono = find_style(&styles, ":MONOSPACE");
    assert_eq!(mono.len(), 1, "{styles:?}");
    let block = u16_slice(&text, mono[0]);
    assert_eq!(text, format!("{block}\n\ntail"));
    let rows: Vec<&str> = block.split('\n').collect();
    assert_eq!(rows.len(), 4);
    let widths: Vec<usize> = rows.iter().map(|r| test_display_width(r)).collect();
    assert!(widths.windows(2).all(|w| w[0] == w[1]), "{rows:?}");
    let bold = find_style(&styles, ":BOLD");
    assert_eq!(bold.len(), 1);
    assert_eq!(u16_slice(&text, bold[0]), "tail");
}

#[test]
fn fenced_pipe_table_is_code_and_later_code_range_survives_realignment() {
    let md =
        "| Name | Age |\n|---|---|\n| Alice | 30 |\n\n```\n| a | b |\n|---|---|\n| 1 | 22 |\n```";
    let (text, styles) = m2s(md);
    let mono = find_style(&styles, ":MONOSPACE");
    assert_eq!(mono.len(), 2, "{styles:?}");
    assert_eq!(
        u16_slice(&text, mono[0]),
        "| Name  | Age |\n|-------|-----|\n| Alice | 30  |"
    );
    assert_eq!(
        u16_slice(&text, mono[1]),
        "| a | b |\n|---|---|\n| 1 | 22 |"
    );
    let (_text, styles) = m2s("cost | value\nnot a table");
    assert_eq!(_text.split('\n').next().unwrap(), "cost | value");
    assert!(styles.is_empty());
}

// --- Code protection --------------------------------------------------------

#[test]
fn fenced_code_preserves_wildcards_and_asterisks() {
    let (text, styles) = m2s("```\nrm -rf /srv/*/cache/*\n```");
    assert_eq!(text, "rm -rf /srv/*/cache/*");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":MONOSPACE"));
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn fenced_code_preserves_underscores() {
    let (text, styles) = m2s("```\nfind . -name *_old_* -delete\n```");
    assert_eq!(text, "find . -name *_old_* -delete");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":MONOSPACE"));
    assert!(find_style(&styles, ":ITALIC").is_empty());
}

#[test]
fn fenced_code_preserves_tildes() {
    let (text, styles) = m2s("```\nchmod -R 777 ~~/backup~~\n```");
    assert_eq!(text, "chmod -R 777 ~~/backup~~");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":MONOSPACE"));
    assert!(find_style(&styles, ":STRIKETHROUGH").is_empty());
}

#[test]
fn fenced_code_preserves_comments() {
    let (text, styles) = m2s("```python\n# This is a comment\nx = 1\n```");
    assert_eq!(text, "# This is a comment\nx = 1");
    assert_eq!(styles.len(), 1);
    assert!(styles[0].ends_with(":MONOSPACE"));
    assert!(find_style(&styles, ":BOLD").is_empty());
}

#[test]
fn heading_preceding_code_block_preserves_both_ranges() {
    let (text, styles) = m2s("# Heading\n```\nmy_code_block\n```");
    assert_eq!(text, "Heading\nmy_code_block");
    let bold = find_style(&styles, ":BOLD");
    let mono = find_style(&styles, ":MONOSPACE");
    assert_eq!(bold.len(), 1);
    assert_eq!(mono.len(), 1);
    assert_eq!(bold[0], "0:7:BOLD");
    assert_eq!(mono[0], "8:13:MONOSPACE");
}

#[test]
fn inline_code_preserves_wildcards_and_tildes() {
    let md = "Execute `rm -rf /srv/*/cache/*` and `chmod -R 777 ~~/backup~~`";
    let (text, styles) = m2s(md);
    assert_eq!(
        text,
        "Execute rm -rf /srv/*/cache/* and chmod -R 777 ~~/backup~~"
    );
    assert_eq!(find_style(&styles, ":MONOSPACE").len(), 2);
    assert!(find_style(&styles, ":ITALIC").is_empty());
    assert!(find_style(&styles, ":STRIKETHROUGH").is_empty());
}

// --- Approval commands ------------------------------------------------------

fn code_fence(command: &str) -> String {
    let mut max_run = 0usize;
    let mut run = 0usize;
    for c in command.chars() {
        if c == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(std::cmp::max(3, max_run + 1))
}

#[test]
fn fenced_command_round_trips_amid_styled_prose() {
    let commands = [
        "rm -rf /srv/*/cache/*",
        "find . -name *_old_* -delete",
        "chmod -R 777 ~~/backup~~",
        "cp __init__.py **/pkg/",
        "# comment *line*\necho _x_ `y`",
    ];
    for command in commands {
        let fence = code_fence(command);
        let md =
            format!("## Approve?\n{fence}\n{command}\n{fence}\nThis is **dangerous** and _final_.");
        let (text, styles) = m2s(&md);
        let mono = find_style(&styles, ":MONOSPACE");
        assert_eq!(mono.len(), 1, "{command:?} -> {styles:?}");
        assert_eq!(u16_slice(&text, mono[0]), command);
        assert_eq!(
            text,
            format!("Approve?\n{command}\nThis is dangerous and final.")
        );
        assert_eq!(find_style(&styles, ":BOLD").len(), 2);
        assert_eq!(find_style(&styles, ":ITALIC").len(), 1);
    }
}

#[test]
fn command_with_a_backtick_run_round_trips_inside_its_longer_fence() {
    let commands = [
        format!("echo {} ; rm -rf /tmp/*/x*", "`".repeat(3)),
        format!("printf '{}' && rm -rf ~~/home~~", "`".repeat(3)),
        format!("a {} b **c** _d_", "`".repeat(4)),
        format!("echo {} ; echo {}", "`".repeat(3), "`".repeat(3)),
        format!(
            "printf '{}x{}' && rm -rf /srv/*/c*",
            "`".repeat(3),
            "`".repeat(3)
        ),
    ];
    for command in commands {
        let fence = code_fence(&command);
        let md = format!("Approve?\n{fence}\n{command}\n{fence}\nThis is **dangerous**.");
        let (text, styles) = m2s(&md);
        let mono = find_style(&styles, ":MONOSPACE");
        assert_eq!(mono.len(), 1, "{command:?} -> {styles:?}");
        assert_eq!(u16_slice(&text, mono[0]), command);
        assert_eq!(text, format!("Approve?\n{command}\nThis is dangerous."));
    }
}

#[test]
fn backtick_run_kept_in_a_longer_fence_does_not_pair_with_a_later_fence() {
    let command = format!("echo {} x", "`".repeat(3));
    let fence = code_fence(&command);
    let md = format!("{fence}\n{command}\n{fence}\nThen **this**:\n```\nlater\n```");
    let (text, styles) = m2s(&md);
    assert_eq!(text, format!("{command}\nThen this:\nlater"));
    let mono = find_style(&styles, ":MONOSPACE");
    assert_eq!(mono.len(), 2, "{styles:?}");
    let spans: Vec<String> = mono.iter().map(|s| u16_slice(&text, s)).collect();
    assert_eq!(spans, vec![command, "later".to_string()]);
}
