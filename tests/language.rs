use aicode::{MAX_BYTES, MAX_ITEMS, MAX_ROWS, Program, Project, pack, schema};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run(code: &str) -> Value {
    Program::compile(code).unwrap().run(&json!({})).unwrap()
}

fn files(sources: &[(&str, &str)]) -> BTreeMap<String, String> {
    sources
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn booleans_and_signed_math() {
    assert_eq!(run("return and not false or eq true false ne 5 4"), true);
    assert_eq!(run("return div -11 3"), -3);
    assert_eq!(run("return mod -11 3"), -2);
    assert_eq!(run("return sub min 8 9 max 1 6"), 2);
    assert_eq!(run("return ge -1 -1"), true);
    assert_eq!(run("return -9223372036854775808"), i64::MIN);
}

#[test]
fn lexical_scope_and_snapshot_loop_bounds() {
    assert_eq!(
        run(
            "set s 0 set n 4 range i n set n 0 if lt i 2 set x 1 set s add s x else set x 3 set s add s x end end return s"
        ),
        8
    );
    assert_eq!(
        run("list a push a 2 push a 3 each x a push a mul x x end return a"),
        json!([2, 3, 4, 9])
    );
    assert_eq!(
        run("list out range i 4 list tmp range j i push tmp j end push out len tmp end return out"),
        json!([0, 1, 2, 3])
    );
    assert_eq!(run("if false assert false end return 1"), 1);
    assert_eq!(run("each i range 0 assert false end return false"), false);
}

#[test]
fn compile_errors_before_execution() {
    for (code, kind) in [
        ("", "missing_return"),
        ("return 1 return 2", "return_position"),
        ("if true return 1", "return_position"),
        ("if false", "unclosed_block"),
        ("end return 1", "unexpected_block"),
        ("if true else else end return 1", "unexpected_else"),
        ("if false set a 2 end return a", "undefined"),
        ("set a 1 set a true return a", "type"),
        ("return eq 1 true", "type"),
        ("return add true 0", "type"),
        ("return len 1", "type"),
        ("return 2.5.1", "expression"),
        ("int n set n 1 return n", "read_only"),
        ("ints xs push xs 1 return xs", "read_only"),
        ("range i 4 set i 2 end return 0", "read_only"),
        ("int x int x return x", "duplicate"),
        ("list a each x a list a end return 1", "duplicate"),
        ("return map map range 3 x range 1 y 2", "type"),
        ("return zip range 1 range 1 x x x", "duplicate"),
        ("return __1", "expression"),
        ("int sum return sum", "name"),
        ("return add 1", "incomplete"),
        ("return call missing", "function"),
    ] {
        let err = Program::compile(code).unwrap_err();
        assert_eq!(err.code, kind, "{code}: {err}");
    }
}

#[test]
fn malformed_json_and_type_errors_have_paths() {
    for (value, kind, path) in [
        (json!({"code":[]}), "inputs", "/inputs"),
        (
            json!({"inputs":{"bad/name":"int"},"code":[]}),
            "name",
            "/inputs/bad~1name",
        ),
        (
            json!({"inputs":{},"code":[["return",1]],"extra":1}),
            "unknown_field",
            "/extra",
        ),
        (
            json!({"inputs":{},"code":[["add","x",2]]}),
            "arity",
            "/code/0",
        ),
        (
            json!({"inputs":{},"code":[["return","unknown"]]}),
            "undefined",
            "/code/0/1",
        ),
        (
            json!({"inputs":{},"code":[["add","x",1,true]]}),
            "type",
            "/code/0/3",
        ),
        (
            json!({"inputs":{},"code":[["what"]]}),
            "opcode",
            "/code/0/0",
        ),
        (
            json!({"inputs":{},"code":[["return",null]]}),
            "literal",
            "/code/0/1",
        ),
    ] {
        let err = Program::compile(&value.to_string()).unwrap_err();
        assert_eq!((err.code, err.path.as_str()), (kind, path));
    }
    assert_eq!(Program::compile("{").unwrap_err().code, "invalid_json");
    assert!(
        schema()["properties"]["code"]["items"]["oneOf"]
            .as_array()
            .unwrap()
            .len()
            > 20
    );
}

#[test]
fn input_types_and_isolation() {
    let p = Program::compile("ints xs bool yes set a 0 if yes set a sum xs end return a").unwrap();
    for (value, kind, path) in [
        (json!({}), "missing_input", "/xs"),
        (json!({"xs":[5.3],"yes":false}), "input_type", "/xs/0"),
        (json!({"xs":[],"yes":1}), "input_type", "/yes"),
        (json!({"xs":[],"yes":true,"bad":1}), "extra_input", "/bad"),
    ] {
        let e = p.run(&value).unwrap_err();
        assert_eq!((e.code, e.path.as_str()), (kind, path));
    }
    assert_eq!(p.run(&json!({"xs":[42],"yes":true})).unwrap(), 42);
    assert_eq!(p.run(&json!({"xs":[42],"yes":false})).unwrap(), 0);
    let p = Program::compile("int n return n").unwrap();
    assert_eq!(
        p.run_json(r#"{"n":9223372036854775808}"#).unwrap_err().code,
        "input_type"
    );
}

#[test]
fn checked_runtime_errors() {
    for (code, kind) in [
        ("return add 9223372036854775807 1", "overflow"),
        ("return div -9223372036854775808 -1", "overflow"),
        ("return mod -9223372036854775808 -1", "overflow"),
        ("return mul 9223372036854775807 3", "overflow"),
        ("return sub -9223372036854775808 1", "overflow"),
        ("return div 5 0", "zero_divisor"),
        ("return mod 5 0", "zero_divisor"),
        ("return get range 1 -1", "bounds"),
        ("return get range 1 1", "bounds"),
        ("assert false return 0", "assertion"),
        ("return range -1", "negative_range"),
        ("return zip range 1 range 2 x y add x y", "assertion"),
        ("range i 9223372036854775807 end return 0", "step_limit"),
        ("return range 100001", "item_limit"),
    ] {
        let err = Program::compile(code).unwrap().run(&json!({})).unwrap_err();
        assert_eq!(err.code, kind, "{code}: {err}");
        assert!(err.path.starts_with("source:1:"), "{code}: {err}");
    }
}

#[test]
fn fused_pipelines_and_nested_variables() {
    assert_eq!(
        run("return map filter range 6 x gt x 2 y mul y y"),
        json!([9, 16, 25])
    );
    assert_eq!(
        run("return map range 4 x sum map range x y add x y"),
        json!([0, 1, 5, 12])
    );
    assert_eq!(run("return sum filter map range 5 i mul i 2 x ge x 4"), 18);
    assert_eq!(run("return prod range 0"), 1);
    assert_eq!(run("return sum range 0"), 0);
    let p = Program::compile("ints a return sum map filter a i gt i 0 x mul x 2").unwrap();
    assert_eq!(
        p.run(&json!({"a":vec![1;MAX_ITEMS]})).unwrap(),
        2 * MAX_ITEMS
    );
    assert_eq!(
        p.run(&json!({"a":vec![1;MAX_ITEMS+1]})).unwrap_err().code,
        "item_limit"
    );
}

#[test]
fn compact_comments_and_locations() {
    let text = "\u{feff}int n # number\r\n  return div 10 n\n";
    assert_eq!(pack(text), "int n return div 10 n");
    let p = Program::compile(text).unwrap();
    assert_eq!(p.run(&json!({"n":0})).unwrap_err().path, "source:2:2");
    assert_eq!(
        Program::compile("int a\nreturn add a false")
            .unwrap_err()
            .path,
        "source:2:2"
    );
}

#[test]
fn module_calls_preserve_argument_order_and_types() {
    let sources = files(&[
        ("offset", "int z int a return sub z a"),
        ("vector", "ints xs int delta return map xs x add x delta"),
        ("main", "ints xs return call vector xs call offset 8 5"),
    ]);
    let project = Project::compile(&sources).unwrap();
    assert!(project.signatures().contains("offset int z int a -> int"));
    assert_eq!(
        project
            .function("main")
            .unwrap()
            .run(&json!({"xs":[1,2]}))
            .unwrap(),
        json!([4, 5])
    );
    assert_eq!(
        project
            .function("offset")
            .unwrap()
            .run(&json!({"z":10,"a":1}))
            .unwrap(),
        9
    );
}

#[test]
fn project_errors_point_to_the_callee() {
    let p = Project::compile(&files(&[
        ("fail", "int x\nreturn div x 0"),
        ("main", "return call fail 42"),
    ]))
    .unwrap();
    let e = p.function("main").unwrap().run(&json!({})).unwrap_err();
    assert_eq!(e.path, "fail.ai:2:2");
    let e =
        Project::compile(&files(&[("a", "return call b"), ("b", "return call a")])).unwrap_err();
    assert_eq!(e.code, "cycle");
    let e = Project::compile(&files(&[
        ("id", "int n return n"),
        ("main", "return call id true"),
    ]))
    .unwrap_err();
    assert_eq!(e.code, "type");
    assert_eq!(e.path, "main.ai:1:2");
}

#[test]
fn size_and_nesting_are_bounded() {
    assert_eq!(
        Program::compile(&"a".repeat(MAX_BYTES + 1))
            .unwrap_err()
            .code,
        "size_limit"
    );
    assert_eq!(
        Program::compile(&"assert true ".repeat(MAX_ROWS + 1))
            .unwrap_err()
            .code,
        "row_limit"
    );
    let text = format!("return {}true", "not ".repeat(1000));
    assert_eq!(
        Program::compile(&text).unwrap_err().code,
        "expression_depth"
    );
    let text = format!(
        "return sum {}range 1 {}",
        "map ".repeat(80),
        "x x ".repeat(80)
    );
    assert_eq!(
        Program::compile(&text).unwrap_err().code,
        "expression_depth"
    );
    let mut files = BTreeMap::new();
    files.insert("f0".to_string(), "return 0".to_string());
    for i in 1..32 {
        files.insert(format!("f{i}"), format!("return call f{}", i - 1));
    }
    let p = Project::compile(&files).unwrap();
    assert_eq!(p.function("f31").unwrap().run(&json!({})).unwrap(), 0);
    files.insert("f32".to_string(), "return call f31".to_string());
    assert_eq!(Project::compile(&files).unwrap_err().code, "call_depth");
}
