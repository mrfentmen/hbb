//! Parity oracles for `scripts/ci/skills_index_probe.py` @ a6d60ed,
//! mirroring upstream `tests/ci/test_skills_index_probe.py`.

use chrono::{DateTime, TimeZone, Utc};
use hermes_tools::skills_index_probe::{evaluate, judge_file};
use serde_json::{json, Value};
use std::collections::HashMap;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 9, 12, 0, 0).unwrap()
}

fn fields(lines: &[String]) -> HashMap<String, String> {
    lines
        .iter()
        .map(|line| {
            let (k, v) = line.split_once('=').expect("key=value line");
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn healthy_counts() -> Vec<(&'static str, usize)> {
    vec![
        ("skills-sh", 60),
        ("skills.sh", 400),
        ("lobehub", 500),
        ("clawhub", 300),
        ("official", 120),
        ("github", 80),
        ("browse-sh", 90),
        ("community", 50),
    ]
}

fn make_index(counts: &[(&str, usize)], age_hours: i64, total: Option<i64>) -> Value {
    let mut skills = Vec::new();
    for (src, n) in counts {
        for i in 0..*n {
            skills.push(json!({"name": format!("{src}-{i}"), "source": src}));
        }
    }
    let generated = (now() - chrono::Duration::hours(age_hours)).to_rfc3339_opts(
        chrono::SecondsFormat::Secs,
        true,
    );
    let skill_count = total.unwrap_or(skills.len() as i64);
    json!({
        "generated_at": generated,
        "skill_count": skill_count,
        "skills": skills,
    })
}

#[test]
fn healthy_index_is_ok_with_a_source_summary() {
    let data = make_index(&healthy_counts(), 3, None);
    let lines = evaluate(&data, now());
    let out = fields(&lines);
    assert_eq!(out["status"], "ok");
    assert_eq!(
        out["detail"],
        "Index OK \u{2014} 1600 skills, generated 2026-11-09T09:00:00Z"
    );
    assert!(
        out["summary"].starts_with("lobehub=500, skills.sh=400, clawhub=300"),
        "summary: {}",
        out["summary"]
    );
}

#[test]
fn stale_collapsed_and_small_index_lists_every_problem() {
    let counts = vec![
        ("skills-sh", 30),
        ("skills.sh", 30),
        ("lobehub", 500),
        ("clawhub", 300),
        ("official", 120),
        ("github", 0),
        ("browse-sh", 90),
        ("community", 50),
    ];
    let data = make_index(&counts, 30, Some(1200));
    let lines = evaluate(&data, now());
    let out = fields(&lines);
    assert_eq!(out["status"], "degraded");
    assert_eq!(
        out["detail"],
        "Index is 30.0h old (limit 26h); skills.sh: 60 < 100; github: 0 < 30; \
         total skills: 1200 < 1500"
    );
}

#[test]
fn unreadable_timestamp_skips_the_age_check_only() {
    let mut data = make_index(&healthy_counts(), 3, None);
    data["generated_at"] = json!("yesterday");
    assert_eq!(fields(&evaluate(&data, now()))["status"], "ok");
}

#[test]
fn non_list_skills_is_invalid_shape() {
    let data = json!({"skills": {"a": 1}});
    let lines = evaluate(&data, now());
    assert_eq!(
        lines,
        vec![
            "status=invalid-shape".to_string(),
            "detail=skills field is not a list (got dict)".to_string(),
        ]
    );
}

#[test]
fn remote_newlines_cannot_add_output_lines() {
    // 600 entries rank the hostile source first, so most_common(8) puts it in `summary`.
    let mut counts = healthy_counts();
    counts.push(("lobehub\r\nstatus=forged", 600));
    let mut data = make_index(&counts, 3, None);
    let gen = data["generated_at"].as_str().unwrap().to_string();
    data["generated_at"] = json!(format!("{gen}\nstatus=forged"));
    let lines = evaluate(&data, now());
    assert!(lines.iter().all(|l| !l.contains('\n') && !l.contains('\r')));
    let keys: Vec<&str> = lines
        .iter()
        .map(|l| l.split_once('=').unwrap().0)
        .collect();
    assert_eq!(keys, vec!["status", "detail", "summary"]);
    assert!(
        lines[2].starts_with("summary=lobehub  status=forged=600, lobehub=500"),
        "summary line: {}",
        lines[2]
    );
}

#[test]
fn unreadable_file_is_parse_failed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("skills-index.json");
    std::fs::write(&path, "<html>502</html>").expect("fixture");
    let lines = judge_file(&path, now());
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "status=parse-failed");
    assert!(
        lines[1].starts_with("detail=JSON decode error: "),
        "detail: {}",
        lines[1]
    );
    assert!(!lines[1].contains('\n') && !lines[1].contains('\r'));
}

#[test]
fn judge_file_judges_a_fresh_saved_response() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("skills-index.json");
    let mut data = make_index(&healthy_counts(), 0, None);
    data["generated_at"] = json!(Utc::now().to_rfc3339());
    std::fs::write(&path, serde_json::to_string(&data).unwrap()).expect("fixture");
    let lines = judge_file(&path, Utc::now());
    assert_eq!(lines[0], "status=ok");
}
