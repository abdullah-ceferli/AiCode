use aicode::Program;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static ID: AtomicU64 = AtomicU64::new(0);
        let folder = PathBuf::from("target").join(format!(
            "suite10-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        assert!(
            self.0
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("suite10-")
        );
        assert!(self.0.symlink_metadata().unwrap().is_dir());
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn invoke(args: &[&str], input: &str, success: bool) -> Vec<Value> {
    let mut p = Command::new(env!("CARGO_BIN_EXE_aicode"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = p.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), success, "{args:?} {text}");
    text.lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}
fn ok(args: &[&str]) -> Value {
    let v = invoke(args, "", true);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0]["ok"], true);
    v.into_iter().next().unwrap()
}

#[test]
fn protocol_and_embedded_examples_are_consistent() {
    let facts = ok(&["info"]);
    let info = &facts["result"];
    assert_eq!(info, &aicode::info());
    assert_eq!(info["protocol"], 1);
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["types"], aicode::schema()["$defs"]["type"]["enum"]);
    assert_eq!(info["limits"]["steps"], aicode::MAX_STEPS);
    assert_eq!(info["limits"]["modules"], aicode::MAX_MODULES);
    assert_eq!(
        ok(&["selftest"]),
        json!({"ok":true,"programs":6,"passed":27})
    );
}

#[test]
fn describe_handles_json_compact_and_linked_libraries() {
    let j = ok(&["describe", "examples/tag.json"]);
    assert_eq!(j["result"]["inputs"], json!({"label":"str","id":"int"}));
    assert_eq!(j["result"]["output"], "str");
    let code = r#"str url return fetch url"#;
    let result = invoke(&["describe", "-"], code, true);
    assert_eq!(
        result[0]["result"],
        Program::compile(code).unwrap().describe()
    );
    assert_eq!(
        result[0]["result"]["audit"]["operations"]["fetch"]["count"],
        1
    );
    let project = ok(&["--lib", "stats=std:stats", "describe", "examples/analytics"]);
    assert_eq!(project["result"]["inputs"], json!({}));
    assert_eq!(project["result"]["audit"]["functions"], 5);
    assert_eq!(project["result"]["audit"]["operations"]["save"]["count"], 1);
    assert_eq!(
        ok(&["describe", "examples/order::discount"])["result"]["inputs"],
        json!({"amount":"int","percent":"int"})
    );
}

#[test]
fn suite_discovery_covers_projects_named_targets_files_and_sql() {
    for (src, count) in [
        ("examples/positive.ai", 4),
        ("examples/order", 7),
        ("examples/order::main", 7),
        ("examples/order::shipping", 4),
        ("examples/insights/main.ai", 3),
        ("examples/tiers", 3),
    ] {
        assert_eq!(ok(&["test", src])["passed"], count);
    }
    assert_eq!(
        ok(&["--db", ":memory:", "test", "examples/notes.ai"])["passed"],
        2
    );
    assert_eq!(
        invoke(&["test", "-"], "return 7", false)[0]["error"]["code"],
        "cases"
    );
    assert_eq!(
        invoke(
            &["test", "examples/positive.ai", "-"],
            r#"[{"input":{"xs":[]},"expect":0}]"#,
            true
        )[0]["passed"],
        1
    );
}

#[test]
fn new_projects_start_with_a_test_and_existing_projects_keep_their_cases() {
    let d = Temp::new();
    let child = d.0.join("new project");
    ok(&["init", child.to_str().unwrap()]);
    assert_eq!(ok(&["test", child.to_str().unwrap()])["passed"], 1);
    let cases = r#"[{"input":{},"expect":42}]"#;
    d.write("main.ai", "return 42");
    d.write("cases.json", cases);
    ok(&["init", d.path()]);
    assert_eq!(ok(&["test", d.path()])["passed"], 1);
    assert_eq!(fs::read_to_string(d.0.join("cases.json")).unwrap(), cases);
}

#[test]
fn all_edit_kinds_rollback_when_a_caller_case_fails() {
    let lines = r#"{"test":true}
{"patch":{"shipping":["lt due 5000","le due 4999"]}}
{"body":{"shipping":"return 0"},"run":"shipping","input":{"due":0},"expect":0}
{"edit":{"shipping":"int due return 0"}}
{"fix":{"shipping":"int due retrun 0"}}
{"patch":{"shipping":["499","0"]}}
{"source":"shipping"}
{"test":true}
{"run":"shipping","input":{"due":1}}
{"describe":"shipping"}"#;
    let rows = invoke(&["session", "examples/order", "--test"], lines, false);
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[0]["result"]["passed"], 7);
    assert_eq!(rows[1]["result"], json!({"rebuilt":2,"passed":7}));
    for row in &rows[2..6] {
        assert_eq!(row["error"]["code"], "case_mismatch");
        assert_eq!(row["error"]["path"], "/cases/1");
    }
    assert!(
        rows[6]["result"]
            .as_str()
            .unwrap()
            .contains("le due 4999 499")
    );
    assert_eq!(rows[7]["result"]["passed"], 7);
    assert_eq!(rows[8]["result"], json!({"value":499}));
    assert_eq!(rows[9]["result"]["inputs"], json!({"due":"int"}));
}

#[test]
fn failed_multi_file_edits_preserve_sources_and_signatures() {
    let input = r#"{"edit":{"shipping":"int due return 0","extra":"int n return n"}}
{"source":"extra"}
{"describe":"shipping"}
{"run":"shipping","input":{"due":10}}
{"patch":{"shipping":["499","500"]},"run":"shipping","input":{"due":1},"expect":499}
{"test":true}"#;
    let rows = invoke(
        &["session", "examples/order::shipping", "--test"],
        input,
        false,
    );
    assert_eq!(rows[0]["error"]["code"], "case_mismatch");
    assert_eq!(rows[1]["error"]["code"], "function");
    assert_eq!(rows[2]["result"]["output"], "int");
    assert_eq!(rows[3]["result"]["value"], 499);
    assert_eq!(rows[4]["error"]["code"], "mismatch");
    assert_eq!(rows[5]["result"]["passed"], 4);
}

#[test]
fn explicit_suite_allows_fixing_a_failing_base_and_never_saves() {
    let d = Temp::new();
    d.write("main.ai", "int n return n");
    d.write(
        "checks.json",
        r#"[{"input":{"n":4},"expect":8},{"input":{"n":9223372036854775807},"error":"overflow"}]"#,
    );
    let path = d.0.join("checks.json");
    let lines = r#"{"test":true}
{"body":{"main":"return mul n 2"}}
{"body":{"main":"return if eq n 4 8 n"}}
{"test":true}
{"run":"main","input":{"n":3}}"#;
    let rows = invoke(&["session", d.path(), path.to_str().unwrap()], lines, false);
    assert_eq!(rows[0]["error"]["path"], "/cases/0");
    assert_eq!(rows[1]["result"]["passed"], 2);
    assert_eq!(rows[2]["error"]["path"], "/cases/1");
    assert_eq!(rows[3]["result"]["passed"], 2);
    assert_eq!(rows[4]["result"]["value"], 6);
    assert_eq!(
        fs::read_to_string(d.0.join("main.ai")).unwrap(),
        "int n return n"
    );
}

#[test]
fn malformed_cases_never_start_execution() {
    let d = Temp::new();
    d.write("main.ai", r#"write "out.txt" "changed" return 1"#);
    d.write(
        "cases.json",
        r#"[{"input":{},"expect":1},{"input":{},"expect":1,"error":"io"}]"#,
    );
    let bad = invoke(&["--fs", d.path(), "test", d.path()], "", false);
    assert_eq!(bad[0]["error"]["code"], "case");
    assert_eq!(bad[0]["error"]["path"], "/1");
    assert!(!d.0.join("out.txt").exists());
    for (text, code) in [
        ("[]", "cases"),
        ("null", "cases"),
        ("[null]", "case"),
        (r#"[{"input":{},"error":2}]"#, "case"),
        (r#"[{"input":{},"expect":1,"expect":2}]"#, "invalid_json"),
    ] {
        d.write("cases.json", text);
        assert_eq!(
            invoke(&["session", d.path(), "--test"], "", false)[0]["error"]["code"],
            code
        );
    }
}

#[test]
fn checked_sessions_reject_grants_and_cannot_replace_the_suite() {
    let d = Temp::new();
    d.write("main.ai", "return 1");
    d.write("cases.json", r#"[{"input":{},"expect":1}]"#);
    let lines = r#"{"edit":{"main":"write \"out.txt\" \"changed\" return 1"}}
{"test":"other.json"}
{"patch":{"main":["1","2"]},"test":false}
{"test":true}
{"run":"main"}"#;
    let rows = invoke(&["session", d.path(), "--test"], lines, false);
    assert_eq!(rows[0]["error"]["code"], "case_mismatch");
    assert!(
        rows[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("files_disabled")
    );
    assert_eq!(rows[1]["error"]["code"], "request");
    assert_eq!(rows[2]["error"]["code"], "request");
    assert_eq!(rows[3]["result"]["passed"], 1);
    assert_eq!(rows[4]["result"]["value"], 1);
    assert!(!d.0.join("out.txt").exists());
    assert_eq!(
        invoke(
            &["--fs", d.path(), "session", d.path(), "--test"],
            "",
            false
        )[0]["error"]["code"],
        "usage"
    );
    assert_eq!(
        invoke(&["session", d.path(), "-"], "", false)[0]["error"]["code"],
        "stdin"
    );
}

#[test]
fn unchecked_session_remains_opt_in_and_describes_accepted_changes() {
    let lines = r#"{"test":true}
{"edit":{"helper":"str n return n"}}
{"describe":"helper"}
{"run":"helper","input":{"n":"ok"}}"#;
    let rows = invoke(&["session", "examples/order"], lines, false);
    assert_eq!(rows[0]["error"]["code"], "cases");
    assert_eq!(rows[1]["result"], json!({"rebuilt":1}));
    assert_eq!(rows[2]["result"]["inputs"], json!({"n":"str"}));
    assert_eq!(rows[2]["result"]["output"], "str");
    assert_eq!(rows[3]["result"]["value"], "ok");
}

#[test]
fn suite_is_a_snapshot_and_never_reloads_between_requests() {
    use std::io::{BufRead, BufReader};
    let d = Temp::new();
    d.write("main.ai", "return 42");
    d.write("cases.json", r#"[{"input":{},"expect":42}]"#);
    let mut child = Command::new(env!("CARGO_BIN_EXE_aicode"))
        .args(["session", d.path(), "--test"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut rows = BufReader::new(child.stdout.take().unwrap()).lines();
    writeln!(stdin, "{}", json!({"test":true})).unwrap();
    let first: Value = serde_json::from_str(&rows.next().unwrap().unwrap()).unwrap();
    assert_eq!(first["result"]["passed"], 1);
    d.write("cases.json", r#"[{"input":{},"expect":43}]"#);
    writeln!(stdin, "{}", json!({"patch":{"main":["42","43"]}})).unwrap();
    writeln!(stdin, "{}", json!({"test":true})).unwrap();
    drop(stdin);
    let tail = rows
        .map(|s| serde_json::from_str::<Value>(&s.unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert!(!child.wait().unwrap().success());
    assert_eq!(tail[0]["error"]["code"], "case_mismatch");
    assert_eq!(tail[1]["result"]["passed"], 1);
    let fresh = invoke(&["test", d.path()], "", false);
    assert_eq!(
        fresh[0],
        json!({"ok":false,"case":0,"expected":43,"actual":{"ok":true,"result":42}})
    );
}

#[test]
fn long_diagnostics_preserve_utf8_and_the_next_request() {
    let d = Temp::new();
    d.write("main.ai", "return 1");
    d.write("cases.json", r#"[{"input":{},"expect":1}]"#);
    let input = format!(
        "{}\n{}\n",
        json!({"edit":{"main":format!("return \"{}\"","雪".repeat(2000))}}),
        json!({"run":"main"})
    );
    let rows = invoke(&["session", d.path(), "--test"], &input, false);
    assert_eq!(rows[0]["error"]["code"], "case_mismatch");
    let message = rows[0]["error"]["message"].as_str().unwrap();
    assert!(message.contains("雪…") && message.chars().count() < 240);
    assert_eq!(rows[1]["result"]["value"], 1);
}
