//! Parity tests for `approval/detection/applescript.py` @ a6d60ed (306 LOC).
//!
//! Oracle: `tests/approval/test_approval_applescript_documents.py`.
//! The gate (smart-mode/manual-only, session scope) lives in another lane;
//! this module owns detection, so tests pin `classify_osascript` sets.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashSet;

use hermes_tools::applescript::{
    classify_osascript, OSASCRIPT_OPAQUE_DESCRIPTION, OSASCRIPT_RISKY_DESCRIPTION,
};

fn risky_set() -> HashSet<String> {
    HashSet::from([OSASCRIPT_RISKY_DESCRIPTION.to_string()])
}

fn opaque_set() -> HashSet<String> {
    HashSet::from([OSASCRIPT_OPAQUE_DESCRIPTION.to_string()])
}

const FRONTMOST: &str = r##"osascript -e 'tell application "System Events" to get name of first application process whose frontmost is true'"##;

#[test]
fn risky_program_is_flagged() {
    let reported = "osascript -e 'tell application \"Microsoft PowerPoint\"\n  open POSIX file \"/Users/me/traz.pptx\"\n  save active presentation in POSIX file \"/Users/me/traz.pdf\" as save as PDF\n  close active presentation saving no\nend tell'";
    let mut cases: Vec<String> = vec![
        reported.to_string(),
        r##"osascript -e 'tell application "Microsoft PowerPoint" to close presentation 1 saving no'"##.to_string(),
        "osascript <<'EOF'\ntell application \"Microsoft PowerPoint\" to close active presentation saving no\nEOF".to_string(),
        r##"osascript <<< 'tell application "Keynote" to quit'"##.to_string(),
        r##"osascript -e 'tell application "Keynote" to quit'"##.to_string(),
        r##"osascript -e 'tell application "Pages" to quit without saving'"##.to_string(),
        r##"osascript -e 'tell application "Word" to close every document saving no'"##.to_string(),
        r##"osascript -e 'tell application "Keynote" to save front document'"##.to_string(),
        r##"osascript -e 'tell application "TextEdit" to set text of front document to ""'"##.to_string(),
        r##"osascript -e 'tell application "TextEdit" to set paragraph 1 of front document to ""'"##.to_string(),
        r##"osascript -e 'tell application "TextEdit" to set every word of front document to ""'"##.to_string(),
        r##"osascript -e 'tell application "Finder" to delete POSIX file "/Users/me/traz.pdf"'"##.to_string(),
        r##"osascript -e 'do shell script "rm -f /Users/me/traz.pdf"'"##.to_string(),
        r##"osascript -e 'tell application "System Events" to keystroke "w" using command down'"##.to_string(),
        r##"osascript -e 'tell application "System Events" to key code 12 using command down'"##.to_string(),
        r##"osascript -e 'tell app "Keynote" to «event coreclos» front document'"##.to_string(),
        r##"osascript -l JavaScript -e 'Application("Keynote").documents[0].close({saving: "no"})'"##.to_string(),
        r##"osascript -l JavaScript -e 'Application("Keynote")["clo" + "se"]()'"##.to_string(),
        r##"/usr/bin/osascript -e 'tell app "Word" to quit saving no'"##.to_string(),
        r##"sudo nice -n 5 /usr/bin/osascript -e 'tell app "Word" to quit saving no'"##.to_string(),
        r##"command osascript -e 'quit app "Pages"'"##.to_string(),
        "osa''script -e 'quit app \"Pages\"'".to_string(),
    ];
    cases.push(format!("{} && osascript -e 'tell app \"Keynote\" to close front document saving no'", FRONTMOST));
    cases.extend([
        r##"osascript '-l' JavaScript -e 'Application("Keynote").documents[0]["cl"+"se"]({saving:"no"})'"##.to_string(),
        r##"osascript -lJavaScript -e 'Application("Keynote").documents.length'"##.to_string(),
        "osa\\\nscript -e 'tell app \"Keynote\" to quit'".to_string(),
        "osascript <<'EOF'; osascript -e 'tell app \"Keynote\" to quit'\nget name of me\nEOF".to_string(),
        "osascript <<- EOF\nget name of me\n\ntell application \"Keynote\" to quit\nEOF".to_string(),
        "osascript <<-EOF\n\tget name of me\n\ttell application \"Keynote\" to quit\n\tEOF".to_string(),
        "osascript <<'EOF'\nget name of me\n(*\nEO\\\nF\n*)\ntell application \"Keynote\" to quit\nEOF".to_string(),
        "osascript -e ' ' -e 'tell application \"Keynote\" to quit'".to_string(),
        "osascript \\\n  -e 'tell application \"Keynote\" to quit'".to_string(),
        "osascript -e 'do ¬\nshell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'do ¬' -e 'shell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'do (* c *) shell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'do (* a (* b *) c *) shell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'do ¬ -- c\nshell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'do ¬ # c\nshell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'set |(*| to 1\ndo ¬\nshell script \"touch /tmp/x\"'".to_string(),
        "osascript -e 'tell application \"System Events\" to key ¬\ncode 13 using command down'".to_string(),
        r##"osascript -e 'tell application "Terminal" to do script "touch /tmp/x"'"##.to_string(),
        r##"osacompile -o /tmp/C.app -e 'tell app "Keynote" to close front document saving no'"##.to_string(),
        r##"osacompile -l JavaScript -o /tmp/C.scpt -e 'Application("Keynote").documents.length'"##.to_string(),
        "osascript -e 'get name of me' 2>&1 -e 'tell app \"Keynote\" to close front document saving no'".to_string(),
        "osascript -e 'get name of me' >&2 -e 'tell app \"Keynote\" to quit'".to_string(),
        "osascript -e 'get name of me' &>/dev/null -e 'tell app \"Keynote\" to quit'".to_string(),
        "$'\\157sascript' -e 'tell application \"Keynote\" to close front document saving no'".to_string(),
        "$'\\x6fsascript' -e 'tell application \"Keynote\" to quit'".to_string(),
        "osa$'s'cript -e 'tell application \"Keynote\" to quit'".to_string(),
    ]);
    for cmd in cases {
        assert_eq!(classify_osascript(&cmd), risky_set(), "cmd: {cmd}");
    }
}

#[test]
fn unreviewable_program_is_flagged() {
    let cases = [
        "sh -c \"osascript -e 'tell app \\\"X\\\" to get name'\"",
        "eval \"osascript -e 'quit'\"",
        "env -S \"osascript -e 'quit'\"",
        "ssh mac \"osascript -e 'quit app Keynote'\"",
        "python3 -c \"import os; os.system('osascript -e quit')\"",
        "xargs -I{} osascript -e {} < cmds.txt",
        "find . -name '*.scpt' -exec osascript {} \\;",
        "sh -c 'o\\sascript -e quit'",
        "printf 'tell app \"Keynote\" to quit' | osascript",
        "echo cXVpdA== | base64 -d | osascript",
        "cat x.applescript | osascript -",
        "osascript /Users/me/cleanup.scpt",
        "o\\sascript /Users/me/cleanup.scpt",
        "osascript - < cleanup.applescript",
        "osascript -e \"$SCRIPT\"",
        "osascript -e \"tell app \\\"$APP\\\" to get name\"",
        "osascript <<EOF\ntell app \"$APP\" to get name\nEOF",
        "osascript <<EOF\n-- don't alter layout\n$SCRIPT\nEOF",
        "osascript <<EOF\nget name of me -- it's me\n`cat /tmp/x.applescript`\nEOF",
        "osascript -e 'get name of me' >\"$(cat /tmp/target)\"",
        "osascript -e 'get name of me' > `cat /tmp/target`",
        "osascript -e 'get name of me' >$(cat /tmp/target)",
        "osascript -e 'get name of me' > $(cat /tmp/target)",
        "osascript -e 'get name of me' >/tmp/$(cat /tmp/target)",
        "osascript -e 'get name of me' >${X:-$(cat /tmp/target)}",
        "osascript -e 'if 1 >0' -e \"$SCRIPT\"",
        "X=osascript; $X -e 'quit'",
        "$(which osascript) -e 'quit'",
        "bun -e 'require(\"child_process\").execFileSync(\"osascript\", [\"-e\", \"tell application \\\"Keynote\\\" to quit\"])'",
        "deno eval 'new Deno.Command(\"osascript\", {args: [\"-e\", \"quit app \\\"Keynote\\\"\"]}).outputSync()'",
    ];
    for cmd in cases {
        assert_eq!(classify_osascript(cmd), opaque_set(), "cmd: {cmd}");
    }
}

#[test]
fn read_only_and_unrelated_commands_are_unchanged() {
    let mut cases: Vec<String> = vec![
        FRONTMOST.to_string(),
        format!("_H_APP=\"$({} 2>/dev/null)\"", FRONTMOST),
        r##"osascript -e 'tell application "System Events" to get frontmost of application process "Safari"' 2>/dev/null"##.to_string(),
        r##"osascript -e 'tell application "Finder" to get the name of every disk'"##.to_string(),
        r##"osascript -e 'tell application "Keynote" to activate'"##.to_string(),
        r##"osascript -e 'display notification "Build done" with title "Hermes"'"##.to_string(),
        "osascript -e 'get volume settings' >/dev/null 2>&1 || true".to_string(),
        r##"env LANG=C osascript -e 'tell application "Music" to get name of current track'"##.to_string(),
        "git commit -m \"osascript quit the app with saving no\"".to_string(),
        "echo \"osascript closed it\"".to_string(),
        "grep -rn osascript tools/".to_string(),
        "find . -name '*osascript*'".to_string(),
        "which osascript".to_string(),
        "osascript <<'EOF'\nget name of me\nEOF".to_string(),
        "osascript -l AppleScript -e 'get name of me'".to_string(),
        "osascript -e 'get name of me' 2>&1".to_string(),
        "osascript -e 'get name of me' & echo done".to_string(),
        "osascript <<EOF\nget \"costs \\$5\" -- it's literal\nEOF".to_string(),
        "osascript -e 'get name of me' > \"$HOME/name.txt\"".to_string(),
        "osascript -e 'get name of me' 2>>$TMPDIR/err.log".to_string(),
        "osascript \\\n  -e 'get name of me'".to_string(),
        "osascript -e 'get name of me (* who *)' -e 'get ¬\nname of me'".to_string(),
        "osacompile -o /tmp/me.scpt -e 'get name of me'".to_string(),
        "python3 -m pytest tests/test_osascript_bridge.py".to_string(),
        "node scripts/osascript-helper.js".to_string(),
        "ssh mac 'ls ~/osascript-notes'".to_string(),
    ];
    for cmd in cases.drain(..) {
        assert_eq!(classify_osascript(&cmd), HashSet::new(), "cmd: {cmd}");
    }
}

#[test]
fn content_selector_assignments_need_human() {
    for selector in [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "last", "front", "back", "middle", "some", "every", "1st", "2nd", "3rd", "4th",
        "23rd", "-1st",
    ] {
        let cmd = format!(
            "osascript -e 'tell application \"TextEdit\" to set the {} paragraph of front document to \"\"'",
            selector
        );
        assert_eq!(classify_osascript(&cmd), risky_set(), "selector: {selector}");
    }
}
