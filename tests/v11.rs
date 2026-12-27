use aicode::{MAX_MODULES, Program, Project, pack};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

fn files(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn cli(args: &[&str], input: &str, success: bool) -> Vec<Value> {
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

#[test]
fn single_file_compact_and_packed_keep_declarations() {
    let code = r#"# fn ignored
const GREETING "fn # end "
const BONUS 0.25
const SHOW true
fn main int n
  const total call price n 2
  return if SHOW call greet text total ""
end
fn greet str who
  return cat GREETING who
end
fn price int n int scale -> float
  return add BONUS mul n scale
end"#;
    for source in [code.to_string(), pack(code)] {
        let p = Program::compile(&source).unwrap();
        assert_eq!(p.output_type(), "str");
        assert_eq!(p.audit()["functions"], 3);
        assert_eq!(p.run(&json!({"n":4})).unwrap(), "fn # end 8.25");
    }
}

#[test]
fn constant_values_are_immutable_and_block_scoped() {
    for code in [
        "const count1 2 set count1 3 return count1",
        "const xs range 3 push xs 0 return xs",
        "const obj parse \"{}\" put obj \"k\" 2 return obj",
        "const obj parse \"{}\" del obj \"k\" return obj",
        "const A 1 fn main set A 2 return A end",
    ] {
        assert_eq!(
            Program::compile(code).unwrap_err().code,
            "read_only",
            "{code}"
        );
    }
    for code in [
        "int a const a 1 return a",
        "const a 1 const a 2 return a",
        "const A 3 fn main int A return A end",
    ] {
        assert_eq!(Program::compile(code).unwrap_err().code, "duplicate");
    }
    assert_eq!(
        Program::compile("if true const local 4 end return local")
            .unwrap_err()
            .code,
        "undefined"
    );
    let p = Program::compile("ints a const copy a set b copy push b 9 return copy").unwrap();
    assert_eq!(p.run(&json!({"a":[1,2]})).unwrap(), json!([1, 2]));
    let p = Program::compile("int n set s 0 range i n const v add i 1 set s add s v end return s")
        .unwrap();
    assert_eq!(p.run(&json!({"n":4})).unwrap(), 10);
}

#[test]
fn direct_recursion_has_checked_argument_and_result_types() {
    let f =
        Program::compile("int n -> int return if lt n 2 n add call main sub n 1 call main sub n 2")
            .unwrap();
    let (mut a, mut b) = (0, 1);
    for n in 0..=17 {
        assert_eq!(f.run(&json!({"n":n})).unwrap(), a);
        (a, b) = (b, a + b);
    }
    assert_eq!(f.run(&json!({"n":29})).unwrap_err().code, "step_limit");
    for (src, code) in [
        ("fn main return call main end", "cycle"),
        (
            "fn main -> bool return call other end fn other return call main end",
            "cycle",
        ),
        ("fn main int n -> int return call main true end", "type"),
        ("fn main -> bool return 1 end", "return_type"),
        ("fn main -> mystery return 1 end", "return_type"),
        ("fn main return 1 end fn main return 2 end", "duplicate"),
        ("fn main return 1", "function_block"),
        ("fn main return 1 fn other return 2 end", "function_block"),
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, code, "{src}");
    }
}

#[test]
fn depth_is_per_active_call_and_resets_on_return() {
    let p=Program::compile("fn main int n return add call f n call f n end fn f int n -> int return if eq n 0 1 call f sub n 1 end").unwrap();
    assert_eq!(p.run(&json!({"n":30})).unwrap(), 2);
    assert_eq!(p.run(&json!({"n":31})).unwrap_err().code, "call_depth");
    assert_eq!(p.run(&json!({"n":30})).unwrap(), 2);
    let endless = Program::compile("-> int return call main").unwrap();
    assert_eq!(endless.run(&json!({})).unwrap_err().code, "call_depth");
}

#[test]
fn recursive_parameter_slots_follow_names_and_declared_order() {
    let src = r#"fn main return call f 3 "x" 4 5 end
fn f int z str label int a int b -> str
 return if eq z 0 cat label text sub a b call f sub z 1 cat label "!" add a 1 sub b 1
end"#;
    assert_eq!(
        Program::compile(src).unwrap().run(&json!({})).unwrap(),
        "x!!!5"
    );
}

#[test]
fn libraries_keep_file_constants_private_and_audit_cycles_once() {
    let project = Project::compile(&files(&[
        ("main", "const ONE 10 return add ONE call lib.even 4"),
        (
            "lib.pair",
            r#"const ONE 1
fn even int n -> int return if eq n 0 ONE call odd sub n 1 end
fn odd int n -> int return if eq n 0 0 call even sub n ONE end
fn unused return read "secret" end"#,
        ),
    ]))
    .unwrap();
    let p = project.function("main").unwrap();
    assert_eq!(p.run(&json!({})).unwrap(), 11);
    assert_eq!(p.audit(), json!({"functions":3,"operations":{}}));
    assert_eq!(project.function("lib.odd").unwrap().audit()["functions"], 2);
    let q = Program::compile(
        r#"fn main bool done -> str return if done read "file.txt" call main true end"#,
    )
    .unwrap();
    assert_eq!(q.audit()["operations"]["read"]["count"], 1);
    assert_eq!(
        q.run(&json!({"done":false})).unwrap_err().code,
        "files_disabled"
    );
}

#[test]
fn reports_original_file_line_and_word_for_grouped_functions() {
    let src =
        "# docs\nconst ZERO 0\nfn main return call helper end\nfn helper\n  return div 1 ZERO\nend";
    let project = Project::compile(&files(&[("tools", src)])).unwrap();
    assert_eq!(
        project
            .function("main")
            .unwrap()
            .run(&json!({}))
            .unwrap_err()
            .path,
        "tools.ai:5:2"
    );
    assert_eq!(project.file_functions("tools.ai"), ["helper", "main"]);
    assert!(project.context("helper").unwrap().contains("const ZERO 0"));
    assert!(
        project
            .brief(&["helper".into()])
            .unwrap()
            .contains("const ZERO 0")
    );
    let problem =
        Project::compile(&files(&[("tools", "fn main return div 1 missing end")])).unwrap_err();
    assert_eq!(problem.path, "tools.ai:1:4");
    assert_eq!(
        Project::compile(&files(&[("tools", "fn f return 1 end"), ("f", "return 2")]))
            .unwrap_err()
            .code,
        "duplicate"
    );
}

#[test]
fn edits_rebuild_recursive_groups_and_preserve_prior_versions() {
    let mut p = Project::compile(&files(&[
        ("main", include_str!("../examples/parity/main.ai")),
        ("odd", include_str!("../examples/parity/odd.ai")),
        ("unrelated", "return 10"),
    ]))
    .unwrap();
    let original = p.clone();
    let changes = files(&[("odd", "return if eq n 0 true call even sub n 1")]);
    let edits = p.expand_bodies(&changes).unwrap();
    assert!(edits["odd"].contains("-> bool"));
    let err = p
        .apply(&edits, |candidate| {
            assert_eq!(candidate.function("main")?.run(&json!({"n":3}))?, true);
            Err::<(), _>(aicode::Error::new("reject", "", "rejected"))
        })
        .unwrap_err();
    assert_eq!(err.code, "reject");
    assert_eq!(
        p.function("main").unwrap().run(&json!({"n":3})).unwrap(),
        false
    );
    let (new, count) = p.revised(&edits).unwrap();
    assert_eq!(count, 3);
    assert!(std::ptr::eq(
        p.function("unrelated").unwrap(),
        new.function("unrelated").unwrap()
    ));
    assert_eq!(
        new.function("main").unwrap().run(&json!({"n":3})).unwrap(),
        true
    );
    assert_eq!(
        original
            .function("main")
            .unwrap()
            .run(&json!({"n":3}))
            .unwrap(),
        false
    );
    let (without_cycle, _) = new
        .revised(&files(&[("odd", "int n return false")]))
        .unwrap();
    assert_eq!(
        without_cycle.function("odd").unwrap().audit()["functions"],
        1
    );
    assert!(
        without_cycle
            .revised(&files(&[("odd", "int n -> bool return call even sub n 1")]))
            .is_ok()
    );
}

#[test]
fn project_sized_cycle_is_bounded_without_recursive_graph_walks() {
    let mut graph = BTreeMap::new();
    for i in 0..MAX_MODULES {
        graph.insert(
            format!("f{i}"),
            format!("-> int return call f{}", (i + 1) % MAX_MODULES),
        );
    }
    let p = Project::compile(&graph).unwrap();
    let entry = p.function("f0").unwrap();
    assert_eq!(entry.audit()["functions"], MAX_MODULES);
    assert_eq!(entry.run(&json!({})).unwrap_err().code, "call_depth");
    graph.insert("z".into(), "return 0".into());
    assert_eq!(Project::compile(&graph).unwrap_err().code, "module_count");
}

#[test]
fn cli_fixtures_session_repair_and_rollback() {
    for (name, count) in [("examples/factorials.ai", 7), ("examples/parity", 6)] {
        assert_eq!(cli(&["test", name], "", true)[0]["passed"], count);
    }
    assert_eq!(
        cli(
            &["run", "examples/factorials.ai::factorial", r#"{"n":5}"#],
            "",
            true
        )[0]["result"],
        120
    );
    let lines = r#"{"test":true}
{"patch":{"factorial":["mul n","add n"]}}
{"run":"main","input":{"n":6}}
{"body":{"factorial":"return if le n ONE ONE mul n call factorial sub n ONE"}}
{"describe":"factorial"}"#;
    let rows = cli(
        &["session", "examples/factorials.ai", "--test"],
        lines,
        false,
    );
    assert_eq!(rows[0]["result"]["passed"], 7);
    assert_eq!(rows[1]["error"]["code"], "case_mismatch");
    assert_eq!(rows[2]["result"]["value"], 720);
    assert_eq!(rows[3]["result"]["passed"], 7);
    assert_eq!(rows[4]["result"]["output"], "int");
    let fixed = cli(
        &["fix", "-"],
        "fn main retrun call other end fn other return 2 end",
        true,
    );
    assert_eq!(
        fixed[0]["source"],
        "fn main return call other end fn other return 2 end"
    );
}

#[test]
fn legacy_names_and_literals_are_not_rewritten() {
    let old = Program::compile("int fn int const return add fn const").unwrap();
    assert_eq!(old.run(&json!({"fn":3,"const":5})).unwrap(), 8);
    let p = Program::compile(r#"return "fn main const end""#).unwrap();
    assert_eq!(p.run(&json!({})).unwrap(), "fn main const end");
}

#[test]
fn grouped_cli_preserves_source_positions_in_runs_and_sessions() {
    let bad = r#"{"n":-1}"#;
    let run = cli(&["run", "examples/factorials.ai", bad], "", false);
    assert_eq!(run[0]["error"]["path"], "factorials.ai:5:1");
    let session = cli(
        &["session", "examples/factorials.ai"],
        r#"{"run":"main","input":{"n":-1}}"#,
        false,
    );
    assert_eq!(session[0], run[0]);
    let verdict = cli(
        &[
            "fix",
            "examples/factorials.ai",
            "examples/factorials.cases.json",
        ],
        "",
        true,
    );
    assert_eq!(verdict[0]["passed"], 7);
    assert_eq!(verdict[0]["written"], false);
}
