use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn invoke(args: &[&str], input: &str, success: bool) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aicode"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), success, "{args:?} -> {text}");
    text
}

#[test]
fn stdin_source_and_user_diagnostics() {
    let answer = invoke(&["run", "-", r#"{"n":7}"#], "int n return mul n n", true);
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap(),
        json!({"ok":true,"result":49})
    );
    let answer = invoke(&["check", "-"], "return add x 1", false);
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap()["error"]["code"],
        "undefined"
    );
    assert_eq!(
        invoke(&["pack", "-"], "int n # note\n return n", true).trim(),
        "int n return n"
    );
}

#[test]
fn bad_batch_lines_do_not_stop_later_runs() {
    let text = invoke(
        &["batch", "examples/positive.ai"],
        "{\"xs\":[-1,3]}\r\nnot json\n{\"xs\":[1],\"xs\":[]}\n{\"xs\":[0,2]}",
        false,
    );
    let rows = text
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["result"], 3);
    assert_eq!(rows[1]["error"]["code"], "invalid_json");
    assert_eq!(rows[2]["error"]["code"], "invalid_json");
    assert!(
        rows[2]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Duplicate")
    );
    assert_eq!(rows[3]["result"], 2);
}

#[test]
fn checked_in_cases_and_function_index() {
    let index = invoke(&["api", "examples/order"], "", true);
    assert!(index.contains("discount int amount int percent -> int"));
    for (file, cases) in [
        ("examples/frequency.ai", "examples/frequency.cases.json"),
        ("examples/summary.ai", "examples/summary.cases.json"),
        ("examples/checkout.ai", "examples/checkout.cases.json"),
        ("examples/positive.ai", "examples/positive.cases.json"),
        ("examples/positive.json", "examples/positive.cases.json"),
        ("examples/order", "examples/order/cases.json"),
        (
            "examples/order::shipping",
            "examples/order/shipping.cases.json",
        ),
        ("examples/scores", "examples/scores/cases.json"),
    ] {
        assert!(invoke(&["test", file, cases], "", true).contains("passed"));
    }
    let failure = invoke(
        &["test", "examples/positive.ai", "-"],
        r#"[{"input":{"xs":[2]},"expect":4}]"#,
        false,
    );
    assert_eq!(serde_json::from_str::<Value>(&failure).unwrap()["case"], 0);
}

#[test]
fn context_and_module_commands() {
    let ctx = invoke(&["context", "examples/scores", "report"], "", true);
    assert!(ctx.contains("summary int passed int total -> str"));
    assert!(ctx.contains("called by main"));
    assert!(!ctx.contains("display"));
    let answer = invoke(
        &[
            "run",
            "examples/scores::report",
            r#"{"scores":[42,90],"pass":60}"#,
        ],
        "",
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap()["result"],
        "1/2 passed"
    );
    invoke(&["check", "examples/order::unknown"], "", false);
}

#[test]
fn case_errors_are_checked_by_code() {
    let cmd = ["test", "examples/factorial.ai", "-"];
    invoke(
        &cmd,
        r#"[{"input":{"n":-1},"error":"negative_range"}]"#,
        true,
    );
    invoke(&cmd, r#"[{"input":{"n":-1},"error":"overflow"}]"#, false);
    invoke(&cmd, r#"[{"input":{"n":0},"error":"overflow"}]"#, false);
    invoke(
        &cmd,
        r#"[{"input":{"n":0},"expect":1,"error":"overflow"}]"#,
        false,
    );
}

#[test]
fn persistent_edits_commit_only_after_success() {
    let lines = invoke(
        &["session", "examples/order"],
        r#"{"body":{"shipping":"return mul due 3"},"run":"shipping","input":{"due":4},"expect":12}
{"edit":{"shipping":"int due return missing"}}
{"body":{"shipping":"return 0"},"run":"shipping","input":{"due":4},"expect":12}
{"run":"shipping","input":{"due":4}}
{"focus":["shipping","shipping"]}
{"api":"ship"}
{"body":{"shipping":"return div due 0"},"run":"shipping","input":{"due":4}}
{"run":"shipping","input":{"due":5}}"#,
        false,
    );
    let rows = lines
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows[0]["result"], json!({"rebuilt":2,"value":12}));
    assert_eq!(rows[1]["error"]["code"], "undefined");
    assert_eq!(rows[2]["error"]["code"], "mismatch");
    assert_eq!(rows[3]["result"]["value"], 12);
    assert!(
        rows[4]["result"]
            .as_str()
            .unwrap()
            .contains("int due return mul due 3")
    );
    assert_eq!(rows[5]["result"], "shipping int due -> int\n");
    assert_eq!(rows[6]["error"]["code"], "zero_divisor");
    assert_eq!(rows[7]["result"]["value"], 15);
    assert!(!invoke(&["context", "examples/order", "shipping"], "", true).contains("mul due 3"));
}

#[test]
fn link_local_libraries_and_request_specific_prompts() {
    assert!(
        invoke(
            &[
                "--lib",
                "stats=libraries/stats",
                "test",
                "examples/analytics::summarize",
                "examples/analytics/summary.cases.json"
            ],
            "",
            true
        )
        .contains("passed")
    );
    assert!(
        invoke(
            &["test", "examples/nested.ai", "examples/nested.cases.json"],
            "",
            true
        )
        .contains("passed")
    );
    let focus = invoke(
        &[
            "--lib",
            "stats=libraries/stats",
            "focus",
            "examples/analytics",
            "main",
            "summarize",
        ],
        "",
        true,
    );
    assert!(focus.contains("stats.mean floats xs -> float"));
    assert!(!focus.contains("stats.variance"));
    assert!(invoke(&["guide", "files"], "", true).contains("--fs"));
    assert!(invoke(&["guide", "all"], "", true).contains("session"));
    assert!(
        invoke(
            &[
                "--lib",
                "stats=libraries/stats",
                "run",
                "examples/analytics"
            ],
            "",
            false
        )
        .contains("files_disabled")
    );
}
