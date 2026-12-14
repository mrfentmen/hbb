//! Parity oracles for `optional-skills/research/rss-feeds/scripts/feed.py`
//! @ a6d60ed (246 LOC). Fixtures are hand-built from the upstream format
//! (Atom/RSS/RDF/JSON Feed shapes, `<link rel=alternate>` discovery,
//! sniffing, `--since`/`--limit` filtering, text rendering); network paths
//! use an offline `read_with_fetch` double, never the network.

use hermes_tools::rss_feed::{
    candidate_feeds_for_page, discover_from_html, filter_entries, looks_like_feed, origin_of,
    parse_date, parse_feed, parse_json_feed, parse_xml, read_with_fetch, render_text, resolve_url,
    strip_html, Feed, FeedEntry, FeedError, FeedFormat,
};

fn entry(
    title: &str,
    link: Option<&str>,
    published: Option<&str>,
    author: Option<&str>,
    summary: &str,
) -> FeedEntry {
    FeedEntry {
        title: title.to_string(),
        link: link.map(str::to_string),
        published: published.map(str::to_string),
        author: author.map(str::to_string),
        summary: summary.to_string(),
    }
}

#[test]
fn strip_html_collapses_tags_entities_and_whitespace() {
    assert_eq!(
        strip_html(Some("<p>Hello <b>world</b> &amp; friends</p>")),
        "Hello world & friends"
    );
    assert_eq!(
        strip_html(Some("a&nbsp;&nbsp;b"))
            .chars()
            .collect::<Vec<_>>(),
        vec!['a', ' ', 'b']
    );
}

#[test]
fn strip_html_none_and_empty_map_to_empty() {
    assert_eq!(strip_html(None), "");
    assert_eq!(strip_html(Some("")), "");
    assert_eq!(strip_html(Some("   ")), "");
}

#[test]
fn parse_date_rfc822_and_iso_to_utc() {
    assert_eq!(
        parse_date(Some("Mon, 02 Sep 2024 10:00:00 +0000")).as_deref(),
        Some("2024-09-02T10:00:00+00:00")
    );
    assert_eq!(
        parse_date(Some("2024-09-02T12:00:00+02:00")).as_deref(),
        Some("2024-09-02T10:00:00+00:00")
    );
}

#[test]
fn parse_date_naive_passthrough_and_blank() {
    assert_eq!(
        parse_date(Some("2024-09-02")).as_deref(),
        Some("2024-09-02T00:00:00+00:00")
    );
    assert_eq!(
        parse_date(Some("not a date")).as_deref(),
        Some("not a date")
    );
    assert_eq!(parse_date(None), None);
    assert_eq!(parse_date(Some("")), None);
    assert_eq!(parse_date(Some("   ")), None);
}

const ATOM_XML: &str = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom">
<title>Example Feed</title>
<entry>
<title>First &amp; post</title>
<link href="https://example.com/1" rel="alternate"/>
<link href="https://example.com/1-enclosure" rel="enclosure"/>
<published>2024-09-02T10:00:00+00:00</published>
<author><name>Ada</name></author>
<summary>Hi there</summary>
</entry>
<entry>
<title>Second</title>
<link href="https://example.com/2"/>
<updated>Mon, 02 Sep 2024 09:00:00 +0000</updated>
</entry>
</feed>"#;

#[test]
fn parse_xml_atom_entry_fields_and_link_choice() {
    let feed = parse_xml(ATOM_XML.as_bytes()).expect("atom parses");
    assert_eq!(feed.format, FeedFormat::Atom);
    assert_eq!(feed.title, "Example Feed");
    assert_eq!(feed.entries.len(), 2);
    let first = &feed.entries[0];
    assert_eq!(first.title, "First & post");
    assert_eq!(first.link.as_deref(), Some("https://example.com/1"));
    assert_eq!(
        first.published.as_deref(),
        Some("2024-09-02T10:00:00+00:00")
    );
    assert_eq!(first.author.as_deref(), Some("Ada"));
    assert_eq!(first.summary, "Hi there");
    let second = &feed.entries[1];
    assert_eq!(second.link.as_deref(), Some("https://example.com/2"));
    assert_eq!(
        second.published.as_deref(),
        Some("2024-09-02T09:00:00+00:00")
    );
    assert_eq!(second.author, None);
    assert_eq!(second.summary, "");
}

const RSS_XML: &str = r#"<?xml version="1.0"?>
<rss version="2.0">
<channel>
<title>News</title>
<item>
<title>Item 1</title>
<link> https://example.com/a </link>
<pubDate>Tue, 03 Sep 2024 08:30:00 +0000</pubDate>
<author>bob@example.com</author>
<description><![CDATA[<p>Body here</p>]]></description>
</item>
</channel>
</rss>"#;

#[test]
fn parse_xml_rss2_channel_item_and_cdata_summary() {
    let feed = parse_xml(RSS_XML.as_bytes()).expect("rss parses");
    assert_eq!(feed.format, FeedFormat::Rss);
    assert_eq!(feed.title, "News");
    assert_eq!(feed.entries.len(), 1);
    let item = &feed.entries[0];
    assert_eq!(item.title, "Item 1");
    assert_eq!(item.link.as_deref(), Some("https://example.com/a"));
    assert_eq!(item.published.as_deref(), Some("2024-09-03T08:30:00+00:00"));
    assert_eq!(item.author.as_deref(), Some("bob@example.com"));
    assert_eq!(item.summary, "Body here");
}

const RDF_XML: &str = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/">
<channel><title>RDF Feed</title></channel>
<item>
<title>R1</title>
<link>https://example.com/r1</link>
<dc:creator xmlns:dc="http://purl.org/dc/elements/1.1/">Zed</dc:creator>
</item>
</rdf:RDF>"#;

#[test]
fn parse_xml_rdf_and_unknown_root() {
    let feed = parse_xml(RDF_XML.as_bytes()).expect("rdf parses");
    assert_eq!(feed.format, FeedFormat::Rss);
    assert_eq!(feed.title, "RDF Feed");
    assert_eq!(feed.entries.len(), 1);
    assert_eq!(
        feed.entries[0].link.as_deref(),
        Some("https://example.com/r1")
    );
    assert_eq!(feed.entries[0].author.as_deref(), Some("Zed"));
    assert_eq!(feed.entries[0].published, None);

    let err = parse_xml(b"<foo><bar/></foo>").expect_err("unknown root errors");
    assert_eq!(
        err,
        FeedError::Parse("unrecognised XML root <foo>".to_string())
    );
}

const JSON_FEED: &str = r#"{
  "title": "JSON <b>Blog</b>",
  "items": [
    {
      "title": "Hello",
      "url": "https://example.com/h",
      "date_published": "2024-09-02T10:00:00+00:00",
      "authors": [{"name": "Ann"}, {"name": "Bob"}],
      "summary": "<p>Hi</p>"
    },
    {
      "title": null,
      "external_url": "https://example.com/x",
      "date_modified": "2024-09-01",
      "author": "Solo",
      "content_text": "plain"
    }
  ]
}"#;

#[test]
fn parse_json_feed_authors_and_fallbacks() {
    let feed = parse_json_feed(JSON_FEED.as_bytes()).expect("json feed parses");
    assert_eq!(feed.format, FeedFormat::JsonFeed);
    assert_eq!(feed.title, "JSON Blog");
    assert_eq!(feed.entries.len(), 2);
    let first = &feed.entries[0];
    assert_eq!(first.title, "Hello");
    assert_eq!(first.link.as_deref(), Some("https://example.com/h"));
    assert_eq!(
        first.published.as_deref(),
        Some("2024-09-02T10:00:00+00:00")
    );
    assert_eq!(first.author.as_deref(), Some("Ann, Bob"));
    assert_eq!(first.summary, "Hi");
    // Plain-string `author` is not a dict, so upstream drops it.
    let second = &feed.entries[1];
    assert_eq!(second.title, "");
    assert_eq!(second.link.as_deref(), Some("https://example.com/x"));
    assert_eq!(
        second.published.as_deref(),
        Some("2024-09-01T00:00:00+00:00")
    );
    assert_eq!(second.author, None);
    assert_eq!(second.summary, "plain");
}

#[test]
fn parse_feed_dispatch_by_content_and_sniffing() {
    let json = br#"{"title": "T", "items": []}"#;
    let feed = parse_feed(json, "text/plain").expect("brace sniffing");
    assert_eq!(feed.format, FeedFormat::JsonFeed);
    assert_eq!(feed.title, "T");

    let feed = parse_feed(RSS_XML.as_bytes(), "application/rss+xml").expect("xml parses");
    assert_eq!(feed.format, FeedFormat::Rss);

    parse_feed(RSS_XML.as_bytes(), "application/feed+json").expect_err("json type wins");
}

const PAGE_HTML: &str = r#"<html><head>
<link rel="alternate" type="application/rss+xml" href="/feed.xml">
<link rel="alternate" TYPE="Application/Atom+XML" HREF="https://cdn.example.com/atom?x=1&amp;y=2">
<link rel="stylesheet" type="text/css" href="/style.css">
<link rel="shortcut icon" type="image/x-icon" href="/favicon.ico">
<link rel="alternate" type="application/rss+xml" href="/feed.xml">
<link type="application/rss+xml" href="/no-rel.xml">
<link rel="alternate" type="text/html" href="/page2">
</head></html>"#;

#[test]
fn discover_alternate_links_type_rel_filters_and_resolution() {
    let found = discover_from_html("https://example.com/blog/post", PAGE_HTML.as_bytes());
    assert_eq!(
        found,
        vec![
            "https://example.com/feed.xml".to_string(),
            "https://cdn.example.com/atom?x=1&y=2".to_string(),
            "https://example.com/no-rel.xml".to_string(),
        ]
    );
}

#[test]
fn discover_falls_back_to_well_known_paths() {
    let found = discover_from_html(
        "https://example.com/blog/post",
        b"<html><head></head><body>no links</body></html>",
    );
    assert_eq!(found.len(), 9);
    assert_eq!(found[0], "https://example.com/feed");
    assert_eq!(found[8], "https://example.com/blog/rss.xml");
    assert_eq!(
        candidate_feeds_for_page("https://example.com/blog/post"),
        found
    );
}

#[test]
fn looks_like_feed_sniffing_ignores_content_type() {
    assert!(looks_like_feed(br#"<rss version="2.0">"#, "text/html"));
    assert!(looks_like_feed("  \n <feed xmlns=\"x\">".as_bytes(), ""));
    assert!(looks_like_feed(b"<?xml version=\"1.0\"?><rdf:RDF", ""));
    assert!(looks_like_feed(
        br#"{"version":"https://jsonfeed.org/version/1","items":[]}"#,
        ""
    ));
    assert!(!looks_like_feed(br#"{"a":1}"#, ""));
    assert!(!looks_like_feed(b"<html><head>", ""));
    // Content type never matters, exactly like upstream.
    assert!(!looks_like_feed(b"<html><head>", "application/rss+xml"));
}

#[test]
fn resolve_url_joins_relative_references() {
    assert_eq!(
        resolve_url("https://example.com/blog/post", "https://other.example/f"),
        "https://other.example/f"
    );
    assert_eq!(
        resolve_url("https://example.com/blog/post", "//cdn.example/x"),
        "https://cdn.example/x"
    );
    assert_eq!(
        resolve_url("https://example.com/blog/post", "/feed.xml"),
        "https://example.com/feed.xml"
    );
    assert_eq!(
        resolve_url("https://example.com/blog/post", "feed.xml"),
        "https://example.com/blog/feed.xml"
    );
    assert_eq!(
        resolve_url("https://example.com/blog/post", "../rss"),
        "https://example.com/rss"
    );
    assert_eq!(
        origin_of("https://example.com/blog/post"),
        "https://example.com"
    );
}

#[test]
fn filter_entries_since_limit_and_sort() {
    let entries = vec![
        entry("c", None, Some("2024-09-01T00:00:00+00:00"), None, ""),
        entry("a", None, Some("2024-09-03T08:30:00+00:00"), None, ""),
        entry("b", None, Some("2024-09-02T10:00:00+00:00"), None, ""),
        entry("d", None, None, None, ""),
    ];
    let kept = filter_entries(&entries, 20, Some("2024-09-02"));
    assert_eq!(
        kept.iter()
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    let kept = filter_entries(&entries, 1, Some("2024-09-02"));
    assert_eq!(
        kept.iter()
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>(),
        vec!["a"]
    );
    // Offset-aware cutoff.
    let kept = filter_entries(&entries, 20, Some("2024-09-02T10:00:00+02:00"));
    assert_eq!(kept.len(), 2);
    // Unparseable dates drop only while a date filter is active, and the
    // no-filter sort stays a plain descending string sort.
    let dated = vec![
        entry("old", None, Some("2024-09-01T00:00:00+00:00"), None, ""),
        entry("soon", None, Some("soon"), None, ""),
    ];
    assert_eq!(filter_entries(&dated, 20, Some("2024-09-01")).len(), 1);
    let kept = filter_entries(&dated, 20, None);
    assert_eq!(kept[0].title, "soon");
}

#[test]
fn render_text_shape() {
    let feed = Feed {
        format: FeedFormat::Rss,
        title: "News".to_string(),
        entries: vec![
            entry(
                "Item 1",
                Some("https://example.com/a"),
                Some("2024-09-03T08:30:00+00:00"),
                Some("bob"),
                "Body",
            ),
            entry("", None, Some("2024-09-01T00:00:00+00:00"), None, ""),
        ],
        url: Some("https://example.com/feed".to_string()),
        discovered_from: None,
    };
    assert_eq!(
        render_text(&feed),
        "News  [rss]  https://example.com/feed\n\
         - 2024-09-03  Item 1  — bob\n  \
         https://example.com/a\n  \
         Body\n\
         - 2024-09-01  (no title)\n  "
    );
}

#[test]
fn read_with_fetch_discovers_behind_page() {
    let fetch = |url: &str| -> Result<(Vec<u8>, String), FeedError> {
        if url.ends_with("/feed.xml") {
            Ok((
                RSS_XML.as_bytes().to_vec(),
                "application/rss+xml".to_string(),
            ))
        } else {
            Ok((
                b"<html><head><link rel=\"alternate\" type=\"application/rss+xml\" href=\"/feed.xml\"></head></html>"
                    .to_vec(),
                "text/html".to_string(),
            ))
        }
    };
    let feed = read_with_fetch("https://example.com/", &fetch).expect("discovers feed");
    assert_eq!(feed.format, FeedFormat::Rss);
    assert_eq!(feed.url.as_deref(), Some("https://example.com/feed.xml"));
    assert_eq!(
        feed.discovered_from.as_deref(),
        Some("https://example.com/")
    );
    assert_eq!(feed.entries.len(), 1);
}

#[test]
fn read_with_fetch_no_feed_reports_candidates() {
    let fetch = |url: &str| -> Result<(Vec<u8>, String), FeedError> {
        if url == "https://example.com/" {
            Ok((
                b"<html><body>no feed here</body></html>".to_vec(),
                "text/html".to_string(),
            ))
        } else {
            Err(FeedError::Fetch("boom".to_string()))
        }
    };
    let err = read_with_fetch("https://example.com/", &fetch).expect_err("no feed");
    match err {
        FeedError::NoFeed { url, tried, errors } => {
            assert_eq!(url, "https://example.com/");
            assert_eq!(tried, 9);
            assert_eq!(errors.len(), 9);
            assert!(errors[0].starts_with("https://example.com/feed: "));
        }
        other => panic!("wrong error: {other}"),
    }
}
