use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "pkg-test-{}-{}-{}",
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, file: &str, data: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn run(&self, args: &[&str], stdin: &str, success: bool) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_aicode"))
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.success(), success, "{args:?}: {text}");
        text
    }
    fn ok(&self, args: &[&str]) -> Value {
        let result: Value = serde_json::from_str(&self.run(args, "", true)).unwrap();
        assert_eq!(result["ok"], true);
        result
    }
    fn error(&self, args: &[&str], code: &str) {
        let result: Value = serde_json::from_str(&self.run(args, "", false)).unwrap();
        assert_eq!(result["error"]["code"], code, "{args:?}: {result}");
    }
    fn init(&self) {
        self.ok(&["init", "app"]);
    }
    fn pins(&self) -> String {
        fs::read_to_string(self.0.join("app/aicode.json")).unwrap()
    }
    fn installed_path(&self, alias: &str) -> PathBuf {
        let m: Value = serde_json::from_str(&self.pins()).unwrap();
        self.0.join("app/aicode-packages").join(format!(
            "{}.json",
            m["dependencies"][alias]["sha256"].as_str().unwrap()
        ))
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        if self
            .0
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("pkg-test-")
            && self.0.symlink_metadata().unwrap().is_dir()
        {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

#[test]
fn init_preserves_existing_code_and_add_is_atomic() {
    let w = Workspace::new();
    w.write("app/main.ai", "return 23");
    w.init();
    assert_eq!(w.ok(&["run", "app"])["result"], 23);
    w.error(&["init", "app"], "package");
    let before = w.pins();
    w.error(&["add", "app", "std:math", "std:missing"], "package_source");
    w.error(
        &["add", "app", "math=std:math", "math=std:lists"],
        "package_alias",
    );
    w.error(&["add", "app", "evil.alias=std:math"], "package_alias");
    w.error(
        &["add", "app", "bad=https://example.invalid/a"],
        "package_source",
    );
    w.error(&["add", "app", "self=."], "package");
    assert_eq!(w.pins(), before);
}

#[test]
fn standard_aliases_work_from_any_directory_and_in_sessions() {
    let w = Workspace::new();
    w.init();
    assert_eq!(w.ok(&["run", "app"])["result"], 0);
    w.ok(&["add", "app", "m=std:math", "std:stats"]);
    w.write("app/main.ai", "int n return call m.gcd n 12");
    assert_eq!(w.ok(&["run", "app/main.ai", r#"{"n":18}"#])["result"], 6);
    assert!(
        w.run(&["api", "app", "m.g"], "", true)
            .contains("m.gcd int a int b -> int")
    );
    let focus = w.run(&["focus", "app", "main"], "", true);
    assert!(focus.contains("m.gcd") && !focus.contains("stats.mean"));
    let reply = w.run(
        &["session", "app"],
        r#"{"body":{"main":"return call m.gcd n 9"},"run":"main","input":{"n":18},"expect":9}"#,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap()["result"]["value"],
        9
    );
    w.error(
        &["--lib", "m=std:lists", "check", "app"],
        "package_conflict",
    );
    w.ok(&["remove", "app", "m"]);
    w.error(&["check", "app"], "function");
    w.ok(&["--lib", "m=std:math", "check", "app"]);
    assert_eq!(
        w.ok(&["list", "app"])["dependencies"]["stats"]["source"],
        "std:stats"
    );
}

#[test]
fn local_snapshots_are_portable_and_only_change_on_update() {
    let w = Workspace::new();
    w.init();
    w.write("lib dir/fee.ai", "int n return add n 2\r\n");
    w.ok(&["add", "app", "shop=../lib dir"]);
    w.write("app/main.ai", "return call shop.fee 5");
    let before = w.pins();
    fs::rename(w.0.join("lib dir"), w.0.join("moved")).unwrap();
    assert_eq!(w.ok(&["run", "app"])["result"], 7);
    w.ok(&["install", "app"]);
    w.write("lib dir/fee.ai", "return missing");
    w.error(&["update", "app"], "undefined");
    assert_eq!(w.pins(), before);
    w.write("lib dir/fee.ai", "int n return add n 3");
    w.write(
        "lib dir/aicode.json",
        r#"{"version":"1.2.3","dependencies":{}}"#,
    );
    assert_eq!(w.ok(&["run", "app"])["result"], 7);
    w.ok(&["update", "app", "shop"]);
    assert_eq!(
        w.ok(&["list", "app"])["dependencies"]["shop"]["version"],
        "1.2.3"
    );
    assert_eq!(w.ok(&["run", "app"])["result"], 8);
    w.ok(&["remove", "app", "shop"]);
    assert!(w.0.join("lib dir/fee.ai").exists());
}

#[test]
fn install_restores_only_verified_snapshots() {
    let w = Workspace::new();
    w.init();
    w.write("lib/answer.ai", "return 42\r\n");
    w.ok(&["add", "app", "local=../lib"]);
    w.write("app/main.ai", "return call local.answer");
    let saved = w.installed_path("local");
    let cache = fs::read_to_string(&saved).unwrap();
    fs::write(&saved, cache.replace("return 42", "return 99")).unwrap();
    w.error(&["check", "app"], "package_changed");
    w.ok(&["install", "app"]);
    fs::remove_file(&saved).unwrap();
    w.error(&["check", "app"], "package_missing");
    w.write("lib/answer.ai", "return 43\n");
    w.error(&["install", "app"], "package_changed");
    assert!(!saved.exists());
    w.write("lib/answer.ai", "return 42\n");
    w.ok(&["install", "app"]);
    assert_eq!(w.ok(&["run", "app"])["result"], 42);
}

#[test]
fn transitive_dependencies_share_exact_sources_and_reject_conflicts() {
    let w = Workspace::new();
    w.init();
    w.write("tools/average.ai", "floats xs return call stats.mean xs");
    w.ok(&["init", "tools"]);
    w.ok(&["add", "tools", "std:stats"]);
    w.ok(&["add", "app", "t=../tools", "std:stats"]);
    w.write("app/main.ai", "floats xs return call t.average xs");
    fs::rename(w.0.join("tools"), w.0.join("old")).unwrap();
    assert_eq!(
        w.ok(&["run", "app", r#"{"xs":[2,6]}"#])["result"],
        json!(4.0)
    );
    w.ok(&["remove", "app", "stats"]);
    w.error(&["add", "app", "stats=std:math"], "package_conflict");
    assert_eq!(
        w.ok(&["run", "app", r#"{"xs":[1,3]}"#])["result"],
        json!(2.0)
    );
    w.ok(&["export", "app", "out"]);
    let rust = fs::read_to_string(w.0.join("out/src/generated.rs")).unwrap();
    assert!(rust.contains("stats.mean") && !rust.contains("stats.deviation"));
}

#[test]
fn reject_invalid_pins_and_duplicate_manifest_keys() {
    let w = Workspace::new();
    w.write("app/main.ai", "return 1");
    for bad in [
        r#"{"version":"0.1.0","version":"0.1.1","dependencies":{}}"#,
        r#"{"version":"x","dependencies":{}}"#,
        r#"{"version":"0.1.0","dependencies":{"x":{"source":"../x","version":"1.0.0","sha256":"../x"}}}"#,
        r#"{"version":"0.1.0","dependencies":{},"ignored":true}"#,
    ] {
        w.write("app/aicode.json", bad);
        w.error(&["run", "app"], "package");
    }
}

#[test]
fn shipped_example_runs_with_only_the_embedded_libraries() {
    let w = Workspace::new();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/insights");
    let cases = format!("{dir}/cases.json");
    assert_eq!(w.ok(&["test", dir, &cases])["passed"], 3);
}

#[test]
fn every_standard_function_has_a_checked_example() {
    let w = Workspace::new();
    w.init();
    w.ok(&[
        "add",
        "app",
        "std:lists",
        "std:math",
        "std:stats",
        "std:strings",
        "std:records",
    ]);
    let cases = [
        ("math.clamp", json!({"x":12,"lo":2,"hi":5}), json!(5.0)),
        ("math.clamp_int", json!({"x":-3,"lo":2,"hi":5}), json!(2)),
        ("math.gcd", json!({"a":-54,"b":24}), json!(6)),
        ("math.lerp", json!({"a":2,"b":8,"t":0.5}), json!(5.0)),
        ("math.hypot", json!({"x":3,"y":4}), json!(5.0)),
        ("stats.mean", json!({"xs":[]}), json!(0.0)),
        ("stats.variance", json!({"xs":[1,3]}), json!(1.0)),
        ("stats.deviation", json!({"xs":[2,6]}), json!(2.0)),
        ("stats.minimum", json!({"xs":[7,2,4]}), json!(2.0)),
        ("stats.maximum", json!({"xs":[-7,-2,-4]}), json!(-2.0)),
        ("stats.span", json!({"xs":[-1,2,1]}), json!(3.0)),
        ("stats.dot", json!({"xs":[2,3],"ys":[3,-1]}), json!(3.0)),
        (
            "stats.weighted_mean",
            json!({"xs":[2,6],"weights":[1,3]}),
            json!(5.0),
        ),
        ("stats.center", json!({"xs":[5,1]}), json!([2.0, -2.0])),
        ("lists.unique", json!({"xs":[2,-1,2,3]}), json!([2, -1, 3])),
        ("lists.reverse", json!({"xs":[1,2,3]}), json!([3, 2, 1])),
        (
            "lists.prefix_sums",
            json!({"xs":[1,2,-3]}),
            json!([1, 3, 0]),
        ),
        (
            "lists.frequencies",
            json!({"xs":[1,1,-2]}),
            json!({"1":2,"-2":1}),
        ),
        ("lists.take", json!({"xs":[1,2,3],"n":2}), json!([1, 2])),
        ("lists.drop", json!({"xs":[1,2,3],"n":4}), json!([])),
        ("lists.index_of", json!({"xs":[3,4,4],"needle":4}), json!(1)),
        (
            "strings.join",
            json!({"xs":["","猫","",""],"sep":"|"}),
            json!("|猫||"),
        ),
        ("strings.is_blank", json!({"value":"  \n\t"}), json!(true)),
        (
            "strings.nonblank",
            json!({"xs":[" a ", "  ", "", "ბ"]}),
            json!(["a", "ბ"]),
        ),
        (
            "strings.unique",
            json!({"xs":["a","A","a"]}),
            json!(["a", "A"]),
        ),
        (
            "strings.frequencies",
            json!({"xs":["a","a","b"]}),
            json!({"a":2,"b":1}),
        ),
        (
            "strings.repeat",
            json!({"value":"hi","n":3}),
            json!("hihihi"),
        ),
        (
            "records.numbers",
            json!({"rows":[{"a":2},{"a":3.5}],"field":"a"}),
            json!([2.0, 3.5]),
        ),
        (
            "records.strings",
            json!({"rows":[{"s":"a"},{"s":"b"}],"field":"s"}),
            json!(["a", "b"]),
        ),
        (
            "records.matching",
            json!({"rows":[{"id":"a"},{"id":"b"}],"field":"id","value":"a"}),
            json!([{"id":"a"}]),
        ),
        (
            "records.index",
            json!({"rows":[{"id":"a","n":1}],"field":"id"}),
            json!({"a":{"id":"a","n":1}}),
        ),
    ];
    let index = w.run(&["std"], "", true);
    assert_eq!(index.lines().count(), cases.len());
    let mut input = String::new();
    for (name, args, want) in &cases {
        assert!(
            index
                .lines()
                .any(|l| l.split_whitespace().next() == Some(*name))
        );
        input.push_str(&format!(
            "{}\n",
            json!({"run":name,"input":args,"expect":want})
        ));
    }
    let replies = w.run(&["session", "app"], &input, true);
    assert_eq!(replies.lines().count(), cases.len());
    assert_eq!(
        w.run(&["std", "math.g"], "", true).trim(),
        "math.gcd int a int b -> int"
    );
}

#[test]
fn library_boundaries_are_checked() {
    let w = Workspace::new();
    w.init();
    w.ok(&[
        "add",
        "app",
        "std:lists",
        "std:math",
        "std:stats",
        "std:strings",
        "std:records",
    ]);
    for (func, case) in [
        (
            "lists.take",
            json!({"input":{"xs":[1],"n":-1},"error":"assertion"}),
        ),
        ("lists.reverse", json!({"input":{"xs":[]},"expect":[]})),
        (
            "math.clamp",
            json!({"input":{"x":1,"lo":2,"hi":0},"error":"assertion"}),
        ),
        ("math.hypot", json!({"input":{"x":0,"y":0},"expect":0.0})),
        ("stats.span", json!({"input":{"xs":[]},"error":"assertion"})),
        (
            "stats.weighted_mean",
            json!({"input":{"xs":[1],"weights":[0]},"error":"assertion"}),
        ),
        (
            "strings.join",
            json!({"input":{"xs":[],"sep":" "},"expect":""}),
        ),
        (
            "records.index",
            json!({"input":{"rows":[{"a":"x"},{"a":"x"}],"field":"a"},"error":"assertion"}),
        ),
    ] {
        w.run(
            &["test", &format!("app::{func}"), "-"],
            &json!([case]).to_string(),
            true,
        );
    }
}

#[test]
fn entry_files_in_an_initialized_project_can_call_siblings() {
    let w = Workspace::new();
    w.init();
    w.write("app/main.ai", "return call helper 9");
    w.write("app/helper.ai", "int x return call m.gcd x 6");
    w.ok(&["add", "app", "m=std:math"]);
    assert_eq!(w.ok(&["run", "app/main.ai"])["result"], 3);
    assert_eq!(w.ok(&["run", "app/helper.ai", r#"{"x":16}"#])["result"], 2);
}
