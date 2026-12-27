use aicode::{Error, Program};
use serde_json::{Value, json};

fn run(src: &str) -> Result<Value, Error> {
    Program::compile(src)?.run(&json!({}))
}

#[test]
fn optionals_retain_false_zero_empty_and_lists() {
    for (src, expected) in [
        ("return none", Value::Null),
        ("return present none", json!(false)),
        ("return present some false", json!(true)),
        ("return unwrap bool some false", json!(false)),
        ("return unwrap int some 0", json!(0)),
        (r#"return unwrap str some """#, json!("")),
        ("return unwrap ints some range 3", json!([0, 1, 2])),
        ("return present some none", json!(false)),
        ("return if present none unwrap int none 99", json!(99)),
        ("return try unwrap int none catch e 7", json!(7)),
        ("return try 9 catch e div 1 0", json!(9)),
    ] {
        assert_eq!(run(src).unwrap(), expected, "{src}");
    }
    assert_eq!(run("return unwrap int none").unwrap_err().code, "none");
    assert_eq!(run("return present 1").unwrap_err().code, "type");
}
#[test]
fn errors_have_code_message_and_original_location() {
    let src = "fn bad -> int\n throw \"invalid\"\n return 0 end\nfn main\n new obj object try set x call bad catch e put obj \"cause\" e end return obj end";
    let result = run(src).unwrap();
    assert_eq!(
        result["cause"],
        json!({"code":"thrown","message":"invalid","path":"main.ai:2:1"})
    );
    assert_eq!(
        run("return try div 3 0 catch e div 1 0").unwrap_err().code,
        "zero_divisor"
    );
    assert_eq!(
        run("return try try div 1 0 catch inner unwrap int none catch outer 5").unwrap(),
        5
    );
    assert_eq!(
        run(
            r#"set msg "ok" try throw "oops" catch e set msg as str get e "message" end return msg"#
        )
        .unwrap(),
        "oops"
    );
}
#[test]
fn unwinds_inner_loops_without_losing_outer_state() {
    let src = "set hits 0 range x 4 try range y 3 assert ne y 1 end catch err set hits add hits x end end return hits";
    assert_eq!(run(src).unwrap(), 6);
    assert_eq!(
        run("set hits 0 try range x 2 break end set hits 1 catch e set hits 2 end return hits")
            .unwrap(),
        1
    );
    assert_eq!(run("set hits 0 try try assert false catch e assert false end catch e set hits 1 end return hits").unwrap(),1);
}
#[test]
fn rejects_invalid_scope_and_control_flow() {
    for src in [
        "try assert true end return 0",
        "catch e end return 1",
        "try catch e catch f end return 1",
        "try set a 1 catch e set b a end return 0",
        "try catch e end return e",
        "range x 1 try break catch e end end return 1",
        "try throw 4 catch e end return 1",
        "return try 1 catch e false",
        "return try 1 else 2",
        "return unwrap bool 42",
        "set e 0 try catch e end return 1",
    ] {
        assert!(Program::compile(src).is_err(), "{src}");
    }
}
#[test]
fn budgets_and_capabilities_cannot_be_caught() {
    for (src, code) in [
        (
            r#"return try read "private" catch e "ok""#,
            "files_disabled",
        ),
        (
            r#"return try fetch "http://localhost/" catch e none"#,
            "network_denied",
        ),
        ("try range i 1100000 end catch e end return 1", "step_limit"),
        (
            "fn f -> int return try call f catch e 1 end fn main return call f end",
            "call_depth",
        ),
        (
            "try list xs range i 100001 push xs i end catch e end return 1",
            "item_limit",
        ),
    ] {
        assert_eq!(run(src).unwrap_err().code, code, "{src}");
    }
}
#[test]
fn json_instructions_and_guide() {
    let doc = json!({"inputs":{},"code":[["some","a",0],["present","ok","a"],["assert","ok"],["none","v"],["set","ans",0],["try"],["unwrap","bad","int","v"],["catch","err"],["set","ans",7],["end"],["return","ans"]]});
    assert_eq!(run(&doc.to_string()).unwrap(), 7);
    let p = Program::compile(include_str!("../prompts/errors.md")).unwrap();
    assert_eq!(p.run(&json!({"data":{}})).unwrap(), 0);
    assert_eq!(p.run(&json!({"data":{"count":3}})).unwrap(), 3);
}
#[test]
fn recovery_example() {
    let p = Program::compile(include_str!("../examples/recovery.ai")).unwrap();
    for case in
        serde_json::from_str::<Vec<Value>>(include_str!("../examples/recovery.cases.json")).unwrap()
    {
        assert_eq!(p.run(&case["input"]).unwrap(), case["expect"], "{case}");
    }
}
