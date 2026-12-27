use aicode::{Access, MAX_STEPS, Program, Project};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = PathBuf::from("target").join(format!(
            "readonly09-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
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
                .starts_with("readonly09-")
        );
        assert!(self.0.symlink_metadata().unwrap().is_dir());
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn cli(args: &[&str], data: &str, ok: bool) -> Value {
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
        .write_all(data.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.success(), ok, "{args:?} {answer}");
    assert_eq!(answer["ok"], ok);
    answer
}

#[test]
fn numeric_results_match_independent_calculations() {
    let funcs = [
        "ints xs return sum xs",
        "ints xs return sum map xs x mul x x",
        "ints xs return sum filter xs x gt x 0",
        "ints xs return sum filter xs x ge x 0",
        "ints xs return sum filter xs x lt x 0",
        "ints xs return sum filter xs x le x 0",
        "ints xs return sum filter xs x eq x 0",
        "ints xs return sum filter xs x ne x 0",
        "ints xs return sum map filter xs x ge x 0 x mul x x",
        "ints xs return sum map xs x add x 3",
        "ints xs return sum filter xs x gt x x",
        "ints xs return sum map filter xs x gt x 1 x sub 10 x",
    ]
    .map(|code| Program::compile(code).unwrap());
    let mut seed = 125u64;
    for len in 0..200 {
        let xs: Vec<i64> = (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((seed >> 32) % 41) as i64 - 20
            })
            .collect();
        let args = json!({"xs":xs});
        let expected: [i64; 12] = [
            xs.iter().copied().sum(),
            xs.iter().map(|x| x * x).sum(),
            xs.iter().copied().filter(|x| *x > 0).sum(),
            xs.iter().copied().filter(|x| *x >= 0).sum(),
            xs.iter().copied().filter(|x| *x < 0).sum(),
            xs.iter().copied().filter(|x| *x <= 0).sum(),
            xs.iter().copied().filter(|x| *x == 0).sum(),
            xs.iter().copied().filter(|x| *x != 0).sum(),
            xs.iter().copied().filter(|x| *x >= 0).map(|x| x * x).sum(),
            xs.iter().map(|x| x + 3).sum(),
            0,
            xs.iter().copied().filter(|x| *x > 1).map(|x| 10 - x).sum(),
        ];
        for (i, (f, want)) in funcs.iter().zip(expected).enumerate() {
            assert_eq!(f.run(&args).unwrap(), want, "length {len} function {i}");
        }
    }
}

#[test]
fn numeric_input_paths_preserve_type_checks() {
    for (code, args, want) in [
        (
            "floats xs return sum xs",
            json!({"xs":[1,-0.5,4]}),
            json!(4.5),
        ),
        (
            "floats xs return prod xs",
            json!({"xs":[2,-0.5,4]}),
            json!(-4.0),
        ),
        ("floats xs return prod xs", json!({"xs":[]}), json!(1.0)),
        (
            "bools xs return count xs x x",
            json!({"xs":[false,true,true]}),
            json!(2),
        ),
        ("ints xs return prod xs", json!({"xs":[-3,2,5]}), json!(-30)),
        ("ints xs return prod xs", json!({"xs":[]}), json!(1)),
        (
            "floats xs return sum xs",
            json!({"xs":[1e20,1.0,-1e20]}),
            json!(0.0),
        ),
        (
            "json xs return sum as floats xs",
            json!({"xs":[1.5,2]}),
            json!(3.5),
        ),
        (
            "ints xs return map xs x sum filter xs y ge y x",
            json!({"xs":[1,-2,3]}),
            json!([4, 2, 3]),
        ),
    ] {
        assert_eq!(Program::compile(code).unwrap().run(&args).unwrap(), want);
    }
    for (ty, bad, error) in [
        ("floats", json!([1, 9007199254740993i64]), "precision"),
        ("floats", json!([1, true]), "input_type"),
        ("floats", json!([1, u64::MAX]), "input_type"),
        ("bools", json!([true, 1]), "input_type"),
        ("bools", json!([true, null]), "input_type"),
    ] {
        let p = Program::compile(&format!("{ty} xs return xs")).unwrap();
        let result = p.run(&json!({"xs":bad})).unwrap_err();
        assert_eq!((result.code, result.path.as_str()), (error, "/xs/1"));
    }
}

#[test]
fn arithmetic_errors_retain_locations() {
    for (code, xs, error) in [
        ("ints xs\nreturn sum xs", json!([i64::MAX, 1]), "overflow"),
        ("ints xs\nreturn prod xs", json!([i64::MIN, -1]), "overflow"),
        (
            "floats xs\nreturn sum xs",
            json!([1e308, 1e308]),
            "non_finite",
        ),
        ("floats xs\nreturn prod xs", json!([1e308, 2]), "non_finite"),
        (
            "ints xs\nreturn sum map filter xs x ge x 1 x mul x x",
            json!([i64::MAX]),
            "overflow",
        ),
        (
            "ints xs\nreturn sum map xs x mul x x",
            json!([3037000499i64, 3037000499i64]),
            "overflow",
        ),
    ] {
        let e = Program::compile(code)
            .unwrap()
            .run(&json!({"xs":xs}))
            .unwrap_err();
        assert_eq!(e.code, error);
        assert!(e.path.starts_with("source:2:"), "{e}");
    }
    let p = Program::compile("ints xs return sum map filter xs x ge x 0 x mul x x").unwrap();
    assert_eq!(p.run(&json!({"xs":[i64::MIN,-1,3]})).unwrap(), 9);
}

#[test]
fn loop_budgets_count_branches_and_preserve_error_order() {
    for (body, cost, value) in [
        ("sum xs", 6, 2),
        ("sum map xs x mul x x", 9, 6),
        ("sum filter xs x gt x 0", 13, 3),
        ("sum map filter xs x gt x 0 x mul x x", 15, 5),
        ("sum zip xs xs a b mul a b", 19, 6),
    ] {
        let p = Program::compile(&format!("ints xs int n range i n end return {body}")).unwrap();
        let args = |n: usize| json!({"n":n,"xs":[1,-1,2]});
        let boundary = MAX_STEPS - 4 - cost;
        assert_eq!(p.run(&args(boundary)).unwrap(), value);
        assert_eq!(p.run(&args(boundary + 1)).unwrap_err().code, "step_limit");
    }
    let p = Program::compile("ints xs int n range i n end return sum xs").unwrap();
    for (n, want) in [(MAX_STEPS - 5, "step_limit"), (MAX_STEPS - 6, "overflow")] {
        assert_eq!(
            p.run(&json!({"xs":[i64::MAX,1],"n":n})).unwrap_err().code,
            want
        );
    }
}

#[test]
fn dot_products_check_lengths_and_each_intermediate_result() {
    let p = Program::compile(include_str!("../examples/dot.ai")).unwrap();
    for (a, b, want) in [
        (json!([]), json!([]), 0),
        (json!([3, 1, -2]), json!([-1, 2, 5]), -11),
        (json!([i64::MAX, 1]), json!([1, -1]), i64::MAX - 1),
    ] {
        assert_eq!(p.run(&json!({"a":a,"b":b})).unwrap(), want);
    }
    for (a, b) in [
        (json!([i64::MAX, 1]), json!([1, 1])),
        (json!([i64::MIN]), json!([-1])),
    ] {
        assert_eq!(p.run(&json!({"a":a,"b":b})).unwrap_err().code, "overflow");
    }
    assert!(p.run(&json!({"a":[0],"b":[]})).is_err());
}

#[test]
fn read_only_files_allow_reads_but_no_mutation() {
    let dir = Temp::new();
    let path = dir.0.join("data.json");
    fs::write(&path, r#"{"number":9}"#).unwrap();
    let args = ["--fs-read", dir.0.to_str().unwrap(), "run", "-"];
    assert_eq!(
        cli(
            &args,
            r#"assert exists "data.json" return load "data.json""#,
            true
        )["result"],
        json!({"number":9})
    );
    assert_eq!(
        cli(&args, r#"return read "data.json""#, true)["result"],
        r#"{"number":9}"#
    );
    for src in [
        r#"write "data.json" "new" return 0"#,
        r#"append "data.json" "new" return 0"#,
        r#"save "new.json" 1 return 0"#,
    ] {
        assert_eq!(cli(&args, src, false)["error"]["code"], "files_read_only");
    }
    assert_eq!(fs::read_to_string(path).unwrap(), r#"{"number":9}"#);
    assert!(!dir.0.join("new.json").exists());
    assert_eq!(
        cli(&args, r#"return read "../data.json""#, false)["error"]["code"],
        "file_name"
    );
}

#[test]
fn read_only_sqlite_never_creates_or_changes_data() {
    let dir = Temp::new();
    let path = dir.0.join("sample.sqlite");
    let db = path.to_str().unwrap();
    let args = ["--db-read", db, "run", "-"];
    let select = r#"return query "SELECT n FROM t" []"#;
    assert_eq!(cli(&args, select, false)["error"]["code"], "sqlite");
    assert!(!path.exists());
    cli(
        &["--db", db, "run", "-"],
        r#"exec "CREATE TABLE t(n INTEGER)" [] exec "INSERT INTO t VALUES (?)" 17 return 1"#,
        true,
    );
    let before = fs::read(&path).unwrap();
    let want = json!([{"n":17}]);
    assert_eq!(cli(&args, select, true)["result"], want);
    assert_eq!(
        cli(&args, r#"exec "UPDATE t SET n=42" [] return 0"#, false)["error"]["code"],
        "database_read_only"
    );
    cli(
        &args,
        r#"return query "UPDATE t SET n=42 RETURNING n" []"#,
        false,
    );
    cli(&args, r#"return query "PRAGMA query_only" []"#, false);
    assert_eq!(cli(&args, select, true)["result"], want);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn conflicting_file_or_database_grants_are_rejected() {
    for (first, second) in [
        ("--fs-read", "--fs"),
        ("--fs", "--fs-read"),
        ("--db-read", "--db"),
        ("--mysql", "--db-read"),
        ("--db-read", "--mysql"),
        ("--db-read", "--db-read"),
    ] {
        let mut a = Access::default();
        assert!(a.option(first, "demo").unwrap());
        assert_eq!(a.option(second, "demo").unwrap_err().code, "access");
    }
    let mut a = Access::default();
    assert_eq!(
        a.option("--db-read", ":memory:").unwrap_err().code,
        "access"
    );
    assert!(a.is_empty());
    a.option("--fs-read", "demo").unwrap();
    a.option("--db-read", "test.sqlite").unwrap();
    assert!(!a.is_empty());
}

#[test]
fn audit_includes_branches_and_shared_calls_without_running() {
    let files=[
        ("main",r#"bool live set a call child live set b call child false return add a b"#),
        ("child",r#"bool live if live set response fetch "https://example.test/private" end return call lib.lookup_data"#),
        ("lib.lookup_data",r#"set rows query "SELECT 1 AS secret" [] return len rows"#),
        ("unused",r#"write "a.txt" "secret" return 1"#),
    ].into_iter().map(|(k,v)|(k.to_owned(),v.to_owned())).collect();
    let p = Project::compile(&files).unwrap();
    let report = p.function("main").unwrap().audit();
    assert_eq!(report["functions"], 3);
    assert_eq!(report["operations"]["fetch"]["count"], 1);
    assert_eq!(
        report["operations"]["query"]["first"],
        "lib.lookup_data.ai:1:3"
    );
    assert_eq!(report["operations"].as_object().unwrap().len(), 2);
    assert!(!report.to_string().contains("private"));
    assert!(!report.to_string().contains("secret"));
}

#[test]
fn audit_handles_cli_session_and_json_sources() {
    let report = cli(&["audit", "examples/sync.ai"], "", true);
    assert_eq!(report["result"]["operations"]["exec"]["count"], 2);
    assert_eq!(
        report["result"]["operations"]["fetch"]["first"],
        "source:2:3"
    );
    let json_source = r#"{"inputs":{},"code":[["read","s",{"str":"secret.txt"}],["return","s"]]}"#;
    let report = cli(&["audit", "-"], json_source, true);
    assert_eq!(report["result"]["operations"]["read"]["first"], "/code/0");
    let pure = cli(
        &["session", "examples/insights"],
        r#"{"audit":"main"}"#,
        true,
    );
    assert_eq!(pure["result"]["operations"], json!({}));
    let mixed = cli(
        &["--lib", "stats=std:stats", "audit", "examples/analytics"],
        "",
        true,
    );
    assert_eq!(mixed["result"]["operations"].as_object().unwrap().len(), 2);
    assert_eq!(mixed["result"]["operations"]["load"]["count"], 1);
    assert_eq!(mixed["result"]["operations"]["save"]["count"], 1);
}

#[test]
fn http_headers_reject_case_duplicates_before_connecting() {
    let mut a = Access::default();
    a.allow_network("http://127.0.0.1:1").unwrap();
    let p = Program::compile(r#"json opts return http "http://127.0.0.1:1/data" opts"#).unwrap();
    for headers in [
        json!({"X-Flag":"1","x-flag":"2"}),
        json!({"Content-Type":"text/plain","CONTENT-TYPE":"text/plain"}),
        json!({"Host":"elsewhere.test"}),
    ] {
        let args = json!({"opts":{"headers":headers}});
        assert_eq!(
            p.run_with_access(&args, &a).unwrap_err().code,
            "http_options"
        );
        assert_eq!(p.run(&args).unwrap_err().code, "network_denied");
    }
}
