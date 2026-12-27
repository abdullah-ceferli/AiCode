use aicode::{MAX_ITEMS, Program, Project, pack};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run(src: &str) -> Value {
    Program::compile(src).unwrap().run(&json!({})).unwrap()
}

#[test]
fn quoted_text_round_trips_through_pack() {
    let source = r##"
        # first line
        set note "A  # tag \"quoted\" \\ \n 🚀" # remove this
        return cat note "   "#comment
    "##;
    let packed = pack(source);
    assert_eq!(
        packed,
        r#"set note "A  # tag \"quoted\" \\ \n 🚀" return cat note "   ""#
    );
    assert_eq!(run(source), "A  # tag \"quoted\" \\ \n 🚀   ");
    assert_eq!(run(source), run(&packed));
    assert_eq!(run(r#"return "\uD83D\uDE80""#), "🚀");
    assert_eq!(
        run(&format!("return \"{}\"", "x".repeat(500))),
        "x".repeat(500)
    );
    for invalid in [
        r#"return "missing"#,
        r#"return "bad\q""#,
        r#"return "ok"oops"#,
    ] {
        let e = Program::compile(invalid).unwrap_err();
        assert_eq!(e.code, "string");
        assert_eq!(e.path, "source:1:2");
    }
}

#[test]
fn unicode_text_and_typed_values() {
    assert_eq!(run(r#"return len "é水🙂""#), 3);
    assert_eq!(run(r#"return upper trim "  Straße ""#), "STRASSE");
    assert_eq!(run(r#"return lower "ZÜRICH""#), "zürich");
    assert_eq!(run(r#"return and starts "αβγ" "α" ends "αβγ" "γ""#), true);
    assert_eq!(run(r#"return contains "hello world" " w""#), true);
    assert_eq!(run(r#"return eq trim "  " """#), true);
    assert_eq!(run(r#"return ne "Hello" "hello""#), true);
    assert_eq!(
        run(r#"return cat cat text false " " text -42"#),
        "false -42"
    );
    assert_eq!(
        run(r#"set a "a" set b a set a cat a "b" return cat b a"#),
        "aab"
    );
    let p = Program::compile(r#"str s return cat trim s "!""#).unwrap();
    assert_eq!(p.output_type(), "str");
    assert_eq!(p.run(&json!({"s":"yes"})).unwrap(), "yes!");
    assert_eq!(p.run(&json!({"s":"あ"})).unwrap(), "あ!");
    assert_eq!(p.run(&json!({"s":23})).unwrap_err().path, "/s");
    for src in [
        r#"return cat 7 "a""#,
        r#"return eq "1" 1"#,
        r#"return add "a" "b""#,
        r#"return text range 1"#,
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, "type");
    }
}

#[test]
fn json_strings_are_unambiguous() {
    let p = Program::compile(include_str!("../examples/tag.json")).unwrap();
    assert_eq!(
        p.run(&json!({"label":" desk ","id":42})).unwrap(),
        "DESK #42"
    );
    assert_eq!(
        run(r#"{"inputs":{},"code":[["return",{"str":"name"}]]}"#),
        "name"
    );
    assert_eq!(
        Program::compile(r#"{"inputs":{},"code":[["return","name"]]}"#)
            .unwrap_err()
            .code,
        "undefined"
    );
    for invalid in [
        r#"{"inputs":{},"code":[["return",{"str":3}]]}"#,
        r#"{"inputs":{},"code":[["return",{"str":"x","extra":1}]]}"#,
        r#"{"inputs":{},"code":[["@yield","x",1],["return","x"]]}"#,
    ] {
        assert!(Program::compile(invalid).is_err());
    }
}

#[test]
fn conditional_expressions_are_lazy_on_both_sides() {
    assert_eq!(run("return if false div 1 0 42"), 42);
    assert_eq!(run("return if true 99 get range 0 2"), 99);
    assert_eq!(run("return if true if false false true false"), true);
    assert_eq!(run(r#"return if eq 5 6 "a" cat "x" "y""#), "xy");
    assert_eq!(run("return sum if false range 5 range 3"), 3);
    assert_eq!(
        run("return map range 5 i if eq i 0 0 div 12 i"),
        json!([0, 12, 6, 4, 3])
    );
    assert_eq!(
        run("set n 5 if true set n if eq n 5 1 0 else set n 8 end return n"),
        1
    );
    assert_eq!(
        Program::compile(r#"return if true 5 "oops""#)
            .unwrap_err()
            .code,
        "type"
    );
    assert_eq!(
        Program::compile("return if true 5 unknown")
            .unwrap_err()
            .code,
        "undefined"
    );
    assert_eq!(
        Program::compile("return if 42 1 2").unwrap_err().code,
        "type"
    );
}

#[test]
fn reductions_stop_early_and_handle_empty_lists() {
    assert_eq!(run("return count range 0 x true"), 0);
    assert_eq!(run("return any range 0 x true"), false);
    assert_eq!(run("return all range 0 x false"), true);
    assert_eq!(run("return any range 999999999 x eq x 5"), true);
    assert_eq!(run("return all range 999999999 x lt x 2"), false);
    assert_eq!(run("return any range 2 i eq div 1 sub 1 i 1"), true);
    assert_eq!(run("return all range 2 i eq div 1 sub 1 i 7"), false);
    assert_eq!(
        run("return count filter range 10 i gt i 3 x eq mod x 2 0"),
        3
    );
    assert_eq!(run("return all map range 7 x add x 4 y gt y 0"), true);
    assert_eq!(run("return count range 5 i any range 3 j eq i j"), 3);
    assert_eq!(
        Program::compile("return count range 1 i i")
            .unwrap_err()
            .code,
        "type"
    );
    let p = Program::compile("ints xs return count xs x gt x 0").unwrap();
    assert_eq!(p.run(&json!({"xs":vec![1;MAX_ITEMS]})).unwrap(), MAX_ITEMS);
}

#[test]
fn break_exits_just_the_enclosing_loop() {
    assert_eq!(
        run("list a range i 4 range j 10 if eq i j break end push a j end end return a"),
        json!([0, 0, 1, 0, 1, 2])
    );
    assert_eq!(
        run("set a 0 each x range 5 if lt x 3 set a add a 1 else break end end return a"),
        3
    );
    assert_eq!(
        Program::compile("if true break end return 0")
            .unwrap_err()
            .code,
        "break_position"
    );
    assert_eq!(
        run(
            r#"{"inputs":{},"code":[["range","i",100],["break"],["assert",false],["end"],["return",true]]}"#
        ),
        true
    );
}

#[test]
fn text_budget_is_cumulative_and_resets_between_runs() {
    let p = Program::compile(r#"str s int n set v s range i n set v cat v v end return len v"#)
        .unwrap();
    assert_eq!(
        p.run(&json!({"s":"x","n":30})).unwrap_err().code,
        "text_limit"
    );
    assert_eq!(p.run(&json!({"s":"x","n":3})).unwrap(), 8);
    let p = Program::compile(r#"str s range i 100 assert contains s "a" end return true"#).unwrap();
    assert_eq!(
        p.run(&json!({"s":"a".repeat(100000)})).unwrap_err().code,
        "text_limit"
    );
}

#[test]
fn focused_context_uses_only_direct_calls() {
    let files: BTreeMap<_, _> = [
        ("main", r#"return call label "Ada""#),
        (
            "label",
            "str who return cat call greet who call greet who # call unused",
        ),
        ("greet", "str n return call clean n"),
        ("clean", "str n return trim n"),
        ("unused", r#"return "call label""#),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let p = Project::compile(&files).unwrap();
    assert_eq!(
        p.context("label").unwrap(),
        "label.ai -> str\nstr who return cat call greet who call greet who\ngreet str n -> str\ncalled by main\n"
    );
    assert_eq!(p.context("missing").unwrap_err().code, "function");
    assert_eq!(
        p.function("main").unwrap().run(&json!({})).unwrap(),
        "AdaAda"
    );
}
