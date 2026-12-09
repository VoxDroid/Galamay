//! Twenty broken call blocks of the kinds chat sites produce, and what the
//! second reading layer of section 4 makes of each: repaired to exactly the
//! calls meant, or refused without guessing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::parse::{ParseOutcome, parse_reply};
use serde_json::{Value, json};

/// What one input must give.
enum Want {
    /// Repaired calls: each `(tool, args)`.
    Repaired(Vec<(&'static str, Value)>),
    /// Calls that needed no repair.
    Strict(Vec<(&'static str, Value)>),
    /// Malformed: nothing runs.
    Malformed,
}

fn fence(body: &str) -> String {
    format!("Here you go.\n\n```galamay\n{body}\n```\n")
}

fn check(name: &str, text: &str, complete: bool, want: Want) {
    let got = parse_reply(text, complete);
    let (calls, repaired) = match (&got, &want) {
        (ParseOutcome::Malformed(_), Want::Malformed) => return,
        (ParseOutcome::Calls(b), Want::Repaired(c)) => (c, b.repaired),
        (ParseOutcome::Calls(b), Want::Strict(c)) => (c, !b.repaired),
        _ => panic!("{name}: got {got:?}"),
    };
    assert!(repaired, "{name}: the repaired flag is wrong: {got:?}");
    let ParseOutcome::Calls(b) = &got else {
        unreachable!()
    };
    assert_eq!(b.calls.len(), calls.len(), "{name}: {got:?}");
    for (call, (tool, args)) in b.calls.iter().zip(calls) {
        assert_eq!(call.tool, *tool, "{name}");
        assert_eq!(Value::Object(call.args.clone()), *args, "{name}");
    }
}

#[test]
fn twenty_broken_blocks_are_repaired_or_refused() {
    use Want::{Malformed, Repaired, Strict};
    let cases: Vec<(&str, String, bool, Want)> = vec![
        (
            "1 single backslashes in a Windows path",
            fence(r#"{"tool":"fs.read","args":{"path":"C:\Users\Ana\Desktop\data.txt"}}"#),
            true,
            Repaired(vec![(
                "fs.read",
                json!({"path": r"C:\Users\Ana\Desktop\data.txt"}),
            )]),
        ),
        (
            "2 a UNC path with single backslashes",
            fence(r#"{"tool":"fs.list","args":{"path":"\\server\share\docs"}}"#),
            true,
            // `\\` is a valid escape and stays one backslash; `\s` and `\d`
            // are doubled.
            Repaired(vec![("fs.list", json!({"path": r"\server\share\docs"}))]),
        ),
        (
            "3 a raw line break inside a string",
            fence(
                "{\"tool\":\"fs.write\",\"args\":{\"path\":\"a.txt\",\"content\":\"line one\nline two\"}}",
            ),
            true,
            Repaired(vec![(
                "fs.write",
                json!({"path": "a.txt", "content": "line one\nline two"}),
            )]),
        ),
        (
            "4 a raw CRLF and a tab inside a string",
            fence("{\"tool\":\"fs.write\",\"args\":{\"path\":\"a.txt\",\"content\":\"a\r\n\tb\"}}"),
            true,
            Repaired(vec![(
                "fs.write",
                json!({"path": "a.txt", "content": "a\n\tb"}),
            )]),
        ),
        (
            "5 smart double quotes around every string",
            fence(
                "{\u{201c}tool\u{201d}:\u{201c}fs.stat\u{201d},\u{201c}args\u{201d}:{\u{201c}path\u{201d}:\u{201c}a.txt\u{201d}}}",
            ),
            true,
            Repaired(vec![("fs.stat", json!({"path": "a.txt"}))]),
        ),
        (
            "6 smart quotes facing the wrong way",
            fence(
                "{\u{201d}tool\u{201c}:\u{201d}fs.stat\u{201c},\u{201d}args\u{201c}:{\u{201d}path\u{201c}:\u{201d}b.txt\u{201c}}}",
            ),
            true,
            Repaired(vec![("fs.stat", json!({"path": "b.txt"}))]),
        ),
        (
            "7 smart single quotes as string quotes",
            fence(
                "{\u{2018}tool\u{2019}:\u{2018}fs.stat\u{2019},\u{2018}args\u{2019}:{\u{2018}path\u{2019}:\u{2018}c.txt\u{2019}}}",
            ),
            true,
            Repaired(vec![("fs.stat", json!({"path": "c.txt"}))]),
        ),
        (
            "8 a trailing comma in an object",
            fence(r#"{"tool":"fs.stat","args":{"path":"a.txt",},}"#),
            true,
            Repaired(vec![("fs.stat", json!({"path": "a.txt"}))]),
        ),
        (
            "9 a trailing comma in a list of calls",
            fence(
                r#"{"calls":[{"tool":"fs.stat","args":{"path":"a"}},{"tool":"fs.stat","args":{"path":"b"}},]}"#,
            ),
            true,
            Repaired(vec![
                ("fs.stat", json!({"path": "a"})),
                ("fs.stat", json!({"path": "b"})),
            ]),
        ),
        (
            "10 every repair at once",
            fence(
                "{\u{201c}tool\u{201d}:\"fs.write\",\"args\":{\"path\":\"C:\\Temp\\x.txt\",\"content\":\"one\ntwo\",},}",
            ),
            true,
            Repaired(vec![(
                "fs.write",
                json!({"path": r"C:\Temp\x.txt", "content": "one\ntwo"}),
            )]),
        ),
        (
            "11 a valid escape stays an escape: \\n in a path is a line break",
            fence(r#"{"tool":"fs.stat","args":{"path":"C:\new\a.txt"}}"#),
            true,
            Repaired(vec![("fs.stat", json!({"path": "C:\new\\a.txt"}))]),
        ),
        (
            "12 strict JSON is not touched",
            fence(r#"{"tool":"fs.stat","args":{"path":"C:\\Users\\a.txt"}}"#),
            true,
            Strict(vec![("fs.stat", json!({"path": r"C:\Users\a.txt"}))]),
        ),
        (
            "13 a block cut off in the middle of a string is never closed",
            "```galamay\n{\"tool\":\"fs.write\",\"args\":{\"path\":\"a.txt\",\"content\":\"half"
                .to_string(),
            false,
            Malformed,
        ),
        (
            "14 a block cut off after a comma is never closed",
            "```galamay\n{\"calls\":[{\"tool\":\"fs.stat\",\"args\":{\"path\":\"a\"}},".to_string(),
            false,
            Malformed,
        ),
        (
            "15 a complete reply whose block lacks its closing brace",
            fence(r#"{"tool":"fs.stat","args":{"path":"a.txt"}"#),
            true,
            Malformed,
        ),
        (
            "16 a straight quote inside a smart-quoted string is not guessed at",
            fence("{\"tool\":\"fs.stat\",\"args\":{\"path\":\u{201c}a\", \"tool\": \"x\u{201d}}}"),
            true,
            Malformed,
        ),
        (
            "17 a comma after an opening bracket is not trailing",
            fence(r#"{"calls":[,{"tool":"fs.stat","args":{"path":"a"}}]}"#),
            true,
            Malformed,
        ),
        (
            "18 single-quoted Python dictionaries are not repaired",
            fence("{'tool': 'fs.stat', 'args': {'path': 'a.txt'}}"),
            true,
            Malformed,
        ),
        (
            "19 a backslash before the closing quote is not read as an escape of it",
            fence(r#"{"tool":"fs.list","args":{"path":"C:\Users\"}}"#),
            true,
            Malformed,
        ),
        (
            "20 a repeated key stays refused after repair",
            fence("{\"tool\":\"fs.stat\",\"tool\":\"fs.delete\",\"args\":{\"path\":\"a\nb\"}}"),
            true,
            Malformed,
        ),
    ];
    assert_eq!(cases.len(), 20);
    for (name, text, complete, want) in cases {
        check(name, &text, complete, want);
    }
}
