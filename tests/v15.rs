use aicode::{Program, Project, pack};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn files(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(file, body)| (file.to_string(), body.to_string()))
        .collect()
}
fn pricing() -> Project {
    Project::compile(&files(&[
        (
            "contracts",
            include_str!("../examples/pricing/contracts.ai"),
        ),
        ("items", include_str!("../examples/pricing/items.ai")),
        ("main", include_str!("../examples/pricing/main.ai")),
    ]))
    .unwrap()
}

#[test]
fn two_contracts_two_types_across_files() {
    let p = pricing();
    let main = p.function("main").unwrap();
    assert_eq!(
        main.describe()["traits"]["Priced"]["total"],
        json!({"args":["int"],"result":"int"})
    );
    assert_eq!(main.describe()["traits"]["Named"]["label"]["result"], "str");
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/pricing/cases.json")).unwrap();
    for case in cases {
        match main.run(&case["input"]) {
            Ok(answer) => assert_eq!(answer, case["expect"]),
            Err(e) => assert_eq!(case["error"], e.code),
        }
    }
    let api = p.signatures();
    assert!(api.contains("quote<T:Priced> T item int qty -> int"));
    assert!(!api.contains("quote<Single>") && !api.contains("checked") && !api.contains("charged"));
    assert_eq!(p.function("TwoForOne.charged").unwrap_err().code, "private");
    assert_eq!(p.function("checked").unwrap_err().code, "private");
}

#[test]
fn primitives_lists_multi_parameter_and_nested_calls() {
    for (src, answer) in [
        (
            r#"fn choose<T> bool b T x T y -> T return if b x y end fn main return call choose<str> false "a" "b" end"#,
            json!("b"),
        ),
        (
            "fn id<T> T x -> T return x end fn main ints xs return sum call id<ints> xs end",
            json!(9),
        ),
        (
            r#"fn first<X,Y> X a Y b -> X return a end fn main return call first<int,str> 7 "T" end"#,
            json!(7),
        ),
        (
            "fn id<T> T x -> T return x end fn twice<T> T x -> T return call id<T> call id<T> x end fn main return call twice<int> 42 end",
            json!(42),
        ),
        (
            r#"fn literal<T> T x -> str return "T id<T> # not a parameter" end fn main return call literal<bool> false end"#,
            json!("T id<T> # not a parameter"),
        ),
    ] {
        let p = Program::compile(src).unwrap();
        let input = if src.contains("ints xs") {
            json!({"xs":[2,3,4]})
        } else {
            json!({})
        };
        assert_eq!(p.run(&input).unwrap(), answer);
    }
}

#[test]
fn packed_guide_and_repeated_instances() {
    let code = include_str!("../prompts/traits.md");
    for src in [code.to_owned(), pack(code)] {
        let p = Program::compile(&src).unwrap();
        assert_eq!(p.run(&json!({})).unwrap(), 750);
    }
    let p = Program::compile(
        "fn id<T> T a -> T return a end fn main return add call id<int> 3 call id<int> 4 end",
    )
    .unwrap();
    assert_eq!(p.audit()["functions"], 2);
    assert_eq!(p.run(&json!({})).unwrap(), 7);
}

#[test]
fn recursive_generics_keep_runtime_limits() {
    let p=Program::compile("fn repeat<T> T x int n -> T return if le n 0 x call repeat<T> x sub n 1 end fn main int n return call repeat<int> 7 n end").unwrap();
    assert_eq!(p.run(&json!({"n":5})).unwrap(), 7);
    assert_eq!(p.run(&json!({"n":64})).unwrap_err().code, "call_depth");
}
#[test]
fn missing_wrong_or_private_trait_methods_are_rejected() {
    for body in [
        "fn amount int n -> int return n end",
        "fn amount bool n -> int return 0 end fn ok -> bool return true end",
        "fn amount int n -> bool return true end fn ok -> bool return true end",
        "fn other int n -> int return n end fn ok -> bool return true end",
        "private fn amount int n -> int return n end fn ok -> bool return true end",
    ] {
        let src = format!(
            "trait Sale fn amount int n -> int fn ok -> bool end struct A int a end impl Sale for A {body} end fn main return 1 end"
        );
        assert_eq!(Program::compile(&src).unwrap_err().code, "trait", "{src}");
    }
    let src = "interface Sale fn amount int n -> int fn ok -> bool end struct A int a end impl Sale for A public fn amount int num return mul self.a num end fn ok return true end end fn main A item return if item.ok item.amount 3 0 end";
    assert_eq!(
        Program::compile(src)
            .unwrap()
            .run(&json!({"item":{"a":7}}))
            .unwrap(),
        21
    );
}

#[test]
fn malformed_templates_and_wrong_arguments() {
    for (src, err) in [
        (
            "fn id<T> T x -> T return x end fn main return call id<Missing> 1 end",
            "generic",
        ),
        (
            "fn id<T> T x -> T return x end fn main return call id<int,int> 1 end",
            "generic",
        ),
        (
            "fn id<T,T> T x -> T return x end fn main return 1 end",
            "generic",
        ),
        ("fn id<T> T x return x end fn main return 1 end", "generic"),
        (
            "fn id<T:Missing> T x -> T return x end fn main return 1 end",
            "generic",
        ),
        (
            "fn id<T> T x -> T return x end fn main return call id<int> true end",
            "type",
        ),
        (
            "trait Mark fn ok -> bool end class A int x end fn f<T:Mark> T x -> bool return x.ok end fn main return call f<A> A.new 4 end",
            "generic",
        ),
        (
            "class A int x end class B int x end fn id<T> T x -> T return x end fn main return call id<A> B.new 1 end",
            "generic",
        ),
        (
            "trait Mark fn ok -> bool end fn f<T:Mark> T x -> bool return x.ok end fn main return call f<int> 1 end",
            "generic",
        ),
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, err, "{src}");
    }
}

#[test]
fn access_checks_cover_member_calls_and_function_calls() {
    let prefix = r#"class Account private int balance public str name end
impl Account
 public fn new int n return make Account n "demo" end
 private fn raw return self.balance end
 public fn show return self.raw end
end"#;
    for expr in [
        "x.raw",
        "Account.raw x",
        "call Account.raw x",
        "x.balance",
        "Account.balance x",
        r#"get x "balance""#,
        r#"make Account 2 "demo""#,
    ] {
        let src = format!("{prefix} fn main set x Account.new 21 return {expr} end");
        assert_eq!(
            Program::compile(&src).unwrap_err().code,
            "private",
            "{expr}"
        );
    }
    let src = format!("{prefix} fn main set x Account.new 21 return cat x.name text x.show end");
    assert_eq!(
        Program::compile(&src).unwrap().run(&json!({})).unwrap(),
        "demo21"
    );
}
#[test]
fn cross_file_helpers_and_private_constructors() {
    let shared = "private fn hidden return 8 end public fn expose return call hidden end";
    let p = Project::compile(&files(&[("util", shared), ("main", "return call expose")])).unwrap();
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 8);
    assert_eq!(p.function("hidden").unwrap_err().code, "private");
    assert_eq!(
        p.revised(&files(&[("main", "return call hidden")]))
            .unwrap_err()
            .code,
        "private"
    );
    for src in [
        "class Secret private int n end fn main return Secret.new 1 end",
        "class Secret int n end impl Secret private fn new int x return make Secret x end end fn main return Secret.new 1 end",
        "private fn main return 5 end",
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, "private");
    }
}
#[test]
fn original_program_survives_failed_contract_edits() {
    let mut p = pricing();
    let input = json!({"price":250,"qty":3,"deal":true});
    let change = files(&[("TwoForOne.total", "bool flag -> int return 5")]);
    assert_eq!(p.revised(&change).unwrap_err().code, "trait");
    assert_eq!(
        p.function("main").unwrap().run(&input).unwrap()["total"],
        500
    );
    let patch = p
        .expand_bodies(&files(&[("TwoForOne.charged", "return qty")]))
        .unwrap();
    let err = p
        .apply(&patch, |view| {
            assert_eq!(view.function("main")?.run(&input)?["total"], 750);
            view.function("TwoForOne.charged").map(|_| ())
        })
        .unwrap_err();
    assert_eq!(err.code, "private");
    assert_eq!(
        p.function("main").unwrap().run(&input).unwrap()["total"],
        500
    );
    let (new, count) = p.revised(&patch).unwrap();
    assert_eq!(count, 4);
    assert_eq!(
        new.function("main").unwrap().run(&input).unwrap()["total"],
        750
    );
}
#[test]
fn sessions_can_request_new_specializations() {
    let p = Project::compile(&files(&[(
        "entry",
        "fn id<T> T x -> T return x end fn main return call id<int> 1 end",
    )]))
    .unwrap();
    let (new, rebuilt) = p
        .revised_bodies(&files(&[("main", r#"return call id<str> "two""#)]))
        .unwrap();
    assert_eq!(rebuilt, 2);
    assert_eq!(
        new.function("main").unwrap().run(&json!({})).unwrap(),
        "two"
    );
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 1);
}
#[test]
fn imported_traits_do_not_merge_on_name_alone() {
    let src = files(&[
        ("one", "trait A fn id -> int end"),
        ("two", "interface A fn id -> int end"),
        ("main", "use one use two fn main return 0 end"),
    ]);
    assert_eq!(Project::compile(&src).unwrap_err().code, "import");
    let source = files(&[
        (
            "shop.tools",
            "fn id<T> T x -> T return x end fn getid int x return call id<int> x end",
        ),
        ("main", "return call shop.getid 7"),
    ]);
    assert_eq!(
        Project::compile(&source)
            .unwrap()
            .function("main")
            .unwrap()
            .run(&json!({}))
            .unwrap(),
        7
    );
}
