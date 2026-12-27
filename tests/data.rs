use aicode::{MAX_ITEMS, MAX_TEXT_BYTES, Program, Project, schema};
use serde_json::{Value, json};

fn run(src: &str, input: Value) -> Value {
    Program::compile(src).unwrap().run(&input).unwrap()
}

#[test]
fn floats_preserve_integer_arithmetic_and_support_checked_math() {
    for (expr, want) in [
        ("2.5", json!(2.5)),
        ("add 2 1.25e-1", json!(2.125)),
        ("div -9 4", json!(-2)),
        ("div -9 4.0", json!(-2.25)),
        ("mod -5.5 2", json!(-1.5)),
        ("eq -0.0 0", json!(true)),
        ("lt 1 1.5", json!(true)),
        ("min 1.75 2", json!(1.75)),
        ("max 1.75 2", json!(2.0)),
        ("floor -1.2", json!(-2)),
        ("ceil -1.2", json!(-1)),
        ("trunc -1.9", json!(-1)),
        ("round -2.5", json!(-3)),
        ("round 2.5", json!(3)),
        ("sqrt 2.25", json!(1.5)),
        ("abs -4.5", json!(4.5)),
        ("text abs -4", json!("4")),
        ("real 9007199254740993", json!(9007199254740992.0)),
        ("round -9223372036854775808.0", json!(i64::MIN)),
    ] {
        assert_eq!(run(&format!("return {expr}"), json!({})), want, "{expr}");
    }
    let p = Program::compile("float x return x").unwrap();
    for f in [
        0.1,
        0.125,
        1.2345678901234567,
        1.0e-200,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
    ] {
        let answer = p.run_json(&json!({"x":f}).to_string()).unwrap();
        assert_eq!(answer.as_f64().unwrap().to_bits(), f.to_bits());
    }
}

#[test]
fn unsafe_arithmetic_returns_errors() {
    for (expr, code) in [
        ("div 1 -0.0", "zero_divisor"),
        ("mod 1.1 0", "zero_divisor"),
        ("mul 1e308 10", "non_finite"),
        ("sqrt -1", "domain"),
        ("floor 9223372036854775808.0", "overflow"),
        ("abs -9223372036854775808", "overflow"),
        ("eq 9007199254740993 9007199254740992.0", "precision"),
    ] {
        let p = Program::compile(&format!("return {expr}")).unwrap();
        assert_eq!(p.run(&json!({})).unwrap_err().code, code, "{expr}");
    }
    assert_eq!(
        Program::compile("return 1e999").unwrap_err().code,
        "non_finite"
    );
    let p = Program::compile("float x return x").unwrap();
    assert_eq!(
        p.run_json(r#"{"x":9007199254740993}"#).unwrap_err().code,
        "precision"
    );
    for n in ["18446744073709551617", "-9223372036854775809"] {
        assert_eq!(
            p.run_json(&format!(r#"{{"x":{n}}}"#)).unwrap_err().code,
            "invalid_json"
        );
    }
    assert_eq!(
        run("str s return s", json!({"s":"\"18446744073709551617"})),
        "\"18446744073709551617"
    );
    assert!(aicode::parse_json(r#"{"text":"\"18446744073709551617","xs":[-9223372036854775808,18446744073709551617.0]}"#).is_ok());
}

#[test]
fn lists_infer_types_for_empty_and_fused_pipelines() {
    for (src, input, ty, expected) in [
        (
            "floats xs return sum xs",
            json!({"xs":[]}),
            "float",
            json!(0.0),
        ),
        (
            "floats xs return prod xs",
            json!({"xs":[]}),
            "float",
            json!(1.0),
        ),
        (
            "return map range 0 x real x",
            json!({}),
            "floats",
            json!([]),
        ),
        (
            "return map map range 3 x true y 2",
            json!({}),
            "ints",
            json!([2, 2, 2]),
        ),
        (
            "return map range 3 i ge i 1",
            json!({}),
            "bools",
            json!([false, true, true]),
        ),
        (
            "strs xs return map filter xs x gt len x 1 y trim y",
            json!({"xs":["😃"," Hi "]}),
            "strs",
            json!(["Hi"]),
        ),
        (
            "bools a strs b return zip a b x y if x upper y y",
            json!({"a":[true,false],"b":["hi","abc"]}),
            "strs",
            json!(["HI", "abc"]),
        ),
        (
            "return sum map range 3 x div x 2.0",
            json!({}),
            "float",
            json!(1.5),
        ),
        (
            "return map range 3 i sum map range i j real j",
            json!({}),
            "floats",
            json!([0.0, 0.0, 1.0]),
        ),
        (
            "new a bools push a true each x a push a not x end return a",
            json!({}),
            "bools",
            json!([true, false]),
        ),
        (
            r#"new a strs push a "Hi" return lower get a 0"#,
            json!({}),
            "str",
            json!("hi"),
        ),
    ] {
        let p = Program::compile(src).unwrap();
        assert_eq!(p.output_type(), ty, "{src}");
        assert_eq!(p.run(&input).unwrap(), expected, "{src}");
    }
}

#[test]
fn dictionary_reads_updates_copy_and_sorted_order() {
    let p = Program::compile(
        r#"dict:int d set a d put a "x" 4 put a "x" 8
        del a "z" del a "absent" assert has d "z" assert not has a "z"
        assert eq len a 2 assert eq lookup a "missing" 5 5 return values a"#,
    )
    .unwrap();
    let input = json!({"d":{"z":1,"a":9}});
    for _ in 0..2 {
        assert_eq!(p.run(&input).unwrap(), json!([9, 8]));
    }
    assert_eq!(
        run(
            "dict d return keys d",
            json!({"d":{"β":"ok","a":true,"":3}})
        ),
        json!(["", "a", "β"])
    );
    assert_eq!(
        run(
            r#"new d dict put d "a" 1 put d "b" true put d "" "ok" put d "n" 0.5 return d"#,
            json!({})
        ),
        json!({"a":1,"b":true,"":"ok","n":0.5})
    );
    assert_eq!(
        run(
            r#"new d dict:str return lookup d "no" "fallback""#,
            json!({})
        ),
        "fallback"
    );
    assert_eq!(
        run(
            r#"list a range i 3 new d dict:bool put d text i true push a len d end return a"#,
            json!({})
        ),
        json!([1, 1, 1])
    );
}

#[test]
fn dictionary_errors_are_precise() {
    let p = Program::compile(r#"dict d return lookup d "x" false"#).unwrap();
    assert_eq!(p.run(&json!({"d":{"x":0}})).unwrap_err().code, "type");
    assert_eq!(
        p.run_json(r#"{"d":{"k":1,"k":2}}"#).unwrap_err().code,
        "invalid_json"
    );
    assert_eq!(
        p.run(&json!({"d":{"a~/":[1]}})).unwrap_err().path,
        "/d/a~0~1"
    );
    let p = Program::compile(r#"dict:float d return get d "x""#).unwrap();
    assert_eq!(p.run(&json!({"d":{}})).unwrap_err().code, "missing_key");
    assert_eq!(p.run(&json!({"d":{"x":true}})).unwrap_err().path, "/d/x");
    assert_eq!(p.run(&json!({"d":{"x":2}})).unwrap(), json!(2.0));
}

#[test]
fn invalid_collection_programs_fail_before_execution() {
    for (src, code) in [
        ("new d int return d", "type"),
        ("dict d return values d", "type"),
        (r#"dict d return get d "n""#, "type"),
        ("dict:int d return get d 0", "type"),
        ("dict d return sum d", "type"),
        ("strs a return sum a", "type"),
        ("bools a return prod a", "type"),
        (r#"dict d put d "x" true return d"#, "read_only"),
        (r#"dict d del d "x" return d"#, "read_only"),
        (r#"new d dict:bool put d "x" 1 return d"#, "type"),
        (r#"dict:float d return lookup d "x" 0"#, "type"),
        ("new xs floats push xs 2 return xs", "type"),
        ("new d dict put d 1 false return d", "type"),
        ("new a strs each x a set a a end return a", "duplicate"),
        ("set x 1 set x 1.1 return x", "type"),
        ("return if true 1 1.0", "type"),
        ("return map range 2 i range i", "type"),
        ("new d dict put d \"x\" d return d", "type"),
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, code, "{src}");
    }
}

#[test]
fn budgets_cover_nested_inputs_copies_and_dictionary_writes() {
    let p = Program::compile("dict:bool d bools a return d").unwrap();
    assert_eq!(
        p.run(&json!({"a":vec![false;MAX_ITEMS],"d":{"a":true}}))
            .unwrap_err()
            .code,
        "item_limit"
    );
    let p = Program::compile("strs a set b a return b").unwrap();
    assert_eq!(
        p.run(&json!({"a":vec!["";MAX_ITEMS/2+1]}))
            .unwrap_err()
            .code,
        "item_limit"
    );
    let p = Program::compile(r#"dict d return d"#).unwrap();
    assert_eq!(
        p.run(&json!({"d":{"a":"b".repeat(MAX_TEXT_BYTES)}}))
            .unwrap_err()
            .code,
        "text_limit"
    );
    let p = Program::compile("new d dict:int range i 100001 put d text i i end return d").unwrap();
    assert_eq!(p.run(&json!({})).unwrap_err().code, "item_limit");
    let p = Program::compile("floats a return sum map a x mul x 1.5").unwrap();
    assert_eq!(
        p.run(&json!({"a":vec![1.0;MAX_ITEMS]})).unwrap(),
        json!(150000.0)
    );
}

#[test]
fn json_instructions_and_schema_cover_the_new_types() {
    let code = json!({"inputs":{"price":"float","d":"dict:float"},"code":[
        ["set","out","d"],["put","out",{"str":"a"},"price"],["get","v","out",{"str":"a"}],
        ["new","xs","floats"],["sqrt","r","v"],["push","xs","r"],["push","xs",0.125],["return","xs"]
    ]});
    assert_eq!(
        run(&code.to_string(), json!({"price":2.25,"d":{}})),
        json!([1.5, 0.125])
    );
    let s = schema();
    let types = s["properties"]["inputs"]["additionalProperties"]["enum"]
        .as_array()
        .unwrap();
    assert_eq!(types.len(), 14);
    for ty in types {
        let src = format!("{} x return x", ty.as_str().unwrap());
        assert_eq!(Program::compile(&src).unwrap().output_type(), ty);
    }
    assert!(Program::compile(r#"{"inputs":{},"code":[["@init"],["return",0]]}"#).is_err());
}

#[test]
fn project_calls_require_matching_collection_and_scalar_types() {
    for (src, callee) in [
        ("floats a return call f a", "ints a return a"),
        ("dict d return call f d", "dict:int d return d"),
        ("return call f 1", "float x return x"),
    ] {
        let files = [
            ("main".to_string(), src.to_string()),
            ("f".to_string(), callee.to_string()),
        ]
        .into_iter()
        .collect();
        assert_eq!(Project::compile(&files).err().unwrap().code, "type");
    }
}
