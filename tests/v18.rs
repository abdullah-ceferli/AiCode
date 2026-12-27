#[path = "support/packages.rs"]
mod support;
use serde_json::json;
use std::fs;
use support::Sandbox;

#[test]
fn environments_pin_different_versions_for_shared_source() {
    let s = Sandbox::new();
    s.write("lib/fee.ai", "int n return add n 2");
    s.ok(&["init", "app"]);
    s.ok(&["add", "app", "shop=../lib"]);
    s.write("app/main.ai", "return call shop.fee 3");
    let baseline = s.read("app/aicode.lock");
    s.ok(&["env", "app", "dev"]);
    s.write("lib/fee.ai", "int n return add n 9");
    s.write(
        "lib/aicode.json",
        r#"{"version":"2.0.0","dependencies":{}}"#,
    );
    s.ok(&["--env", "dev", "update", "app", "shop"]);
    assert_eq!(
        s.ok(&["--env", "dev", "--locked", "run", "app/main.ai"])["result"],
        12
    );
    assert_eq!(s.ok(&["--locked", "run", "app"])["result"], 5);
    assert_eq!(s.read("app/aicode.lock"), baseline);
    assert_eq!(
        s.ok(&["--env", "dev", "env", "app"])["dependencies"]["shop"]["version"],
        "2.0.0"
    );
    s.ok(&["--env", "dev", "env", "app", "stage"]);
    s.ok(&["--env", "dev", "remove", "app", "shop"]);
    assert_eq!(s.ok(&["--env", "stage", "run", "app"])["result"], 12);
    s.error(&["--env", "dev", "run", "app"], "function");
    assert_eq!(s.ok(&["run", "app"])["result"], 5);
}
#[test]
fn lock_is_deterministic_and_includes_transitive_libraries() {
    let s = Sandbox::new();
    s.write("lib/g.ai", "return call m.gcd 12 9");
    s.ok(&["init", "lib"]);
    s.ok(&["add", "lib", "m=std:math"]);
    s.ok(&["init", "app"]);
    s.ok(&["add", "app", "t=../lib"]);
    let file = s.json("app/aicode.lock");
    assert_eq!(file["format"], 1);
    assert_eq!(file["libraries"]["m"].as_str().unwrap().len(), 64);
    assert_eq!(file["dependencies"]["t"]["version"], "0.1.0");
    let saved = s.read("app/aicode.lock");
    s.ok(&["lock", "app"]);
    assert_eq!(s.read("app/aicode.lock"), saved);
    let mut damaged = file.clone();
    damaged["libraries"]["m"] = json!("altered");
    s.write("app/aicode.lock", &damaged.to_string());
    s.error(&["run", "app"], "lock_mismatch");
    s.error(&["--locked", "list", "app"], "lock_mismatch");
    s.ok(&["lock", "app"]);
    assert_eq!(s.json("app/aicode.lock"), file);
}
#[test]
fn legacy_manifests_opt_in_and_locked_mode_rejects_edits() {
    let s = Sandbox::new();
    s.write("app/main.ai", "return 6");
    s.write(
        "app/aicode.json",
        r#"{"version":"1.0.0","dependencies":{}}"#,
    );
    assert_eq!(s.ok(&["run", "app"])["result"], 6);
    s.error(&["--locked", "run", "app"], "lock_missing");
    s.ok(&["lock", "app"]);
    s.ok(&["--locked", "run", "app"]);
    s.error(&["--locked", "update", "app"], "locked");
    s.error(
        &["--lib", "m=std:math", "--locked", "check", "app"],
        "locked",
    );
    s.ok(&["add", "app", "std:math"]);
    s.write(
        "app/aicode.json",
        r#"{"version":"1.0.0","dependencies":{}}"#,
    );
    s.error(&["install", "app"], "lock_mismatch");
    s.error(&["run", "app"], "lock_mismatch");
    s.ok(&["lock", "app"]);
    s.ok(&["--locked", "check", "app"]);
}
#[test]
fn isolated_caches_restore_independently() {
    let s = Sandbox::new();
    s.write("lib/f.ai", "return 3");
    s.ok(&["init", "app"]);
    s.ok(&["add", "app", "thing=../lib"]);
    s.ok(&["env", "app", "ci"]);
    let digest = s.json("app/aicode.lock")["dependencies"]["thing"]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    let file =
        s.0.join(format!("app/.aicode/envs/ci/aicode-packages/{digest}.json"));
    fs::remove_file(&file).unwrap();
    s.error(&["--env", "ci", "check", "app"], "package_missing");
    s.ok(&["check", "app"]);
    s.ok(&["--env", "ci", "--locked", "install", "app"]);
    assert!(file.is_file());
    s.ok(&["--env", "ci", "--locked", "test", "app"]);
    s.ok(&["--env", "ci", "export", "app", "native"]);
}
#[test]
fn invalid_names_cannot_escape_or_overwrite() {
    let s = Sandbox::new();
    s.ok(&["init", "app"]);
    for name in ["..", "a/b", r"a\b", "COM1", "nul", "Dev", "9", ""] {
        s.error(&["env", "app", name], "environment");
    }
    s.ok(&["env", "app", "ci"]);
    s.error(&["env", "app", "ci"], "environment");
    s.error(&["--env", "missing", "run", "app"], "environment");
    let before = s.read("app/aicode.lock");
    s.error(&["add", "app", "std:math", "std:bogus"], "package_source");
    assert_eq!(s.read("app/aicode.lock"), before);
    assert_eq!(s.json("app/aicode.json")["dependencies"], json!({}));
}
