use aicode::{Program, Project, pack};
use serde_json::json;
use std::collections::BTreeMap;

fn files(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(file, src)| (file.to_string(), src.to_string()))
        .collect()
}

const MAIN: &str = include_str!("../examples/cart/main.ai");
const MODELS: &str = include_str!("../examples/cart/models.ai");
const STEP: &str = "class Step int size end impl Step fn times int n -> int return if le n 0 0 add self.size self.times sub n 1 end end fn main int n set s Step.new 3 return s.times n end";

#[test]
fn default_construction_readonly_methods_and_fields() {
    let code = r#"class User int id str name end
impl User
 fn greet str prefix return cat prefix self.name end
 fn welcome return self.greet "Welcome " end
end
fn main str who const u User.new 7 who return cat u.welcome text u.id end"#;
    for source in [code.to_owned(), pack(code)] {
        let p = Program::compile(&source).unwrap();
        assert_eq!(p.run(&json!({"who":"Ana"})).unwrap(), "Welcome Ana7");
        assert_eq!(
            p.describe()["types"]["User"]["class"],
            json!([["id", "int"], ["name", "str"]])
        );
        assert_eq!(p.audit()["functions"], 3);
    }
}

#[test]
fn explicit_constructor_enforces_return_and_arguments() {
    let p=Program::compile("class Num int x end impl Num fn new int n assert ge n 0 return make Num add n 1 end end fn main int n -> Num return Num.new n end").unwrap();
    assert_eq!(p.run(&json!({"n":5})).unwrap(), json!({"x":6}));
    assert_eq!(p.run(&json!({"n":-1})).unwrap_err().code, "assertion");
    let bad=Program::compile("class Num int x end impl Num fn new json obj return obj end end fn main json obj return Num.new obj end").unwrap();
    assert_eq!(bad.run(&json!({"obj":{"y":3}})).unwrap_err().code, "field");
    for (src, code) in [
        ("class A int x end fn main return A.new false end", "type"),
        (
            "class A int x end impl A fn new -> int return 3 end end fn main return A.new end",
            "constructor",
        ),
        (
            "class A int x end impl A fn new return 3 end end fn main return A.new end",
            "type",
        ),
        (
            "class A int x end impl A fn new int x return make A x end end fn main return make A 2 end",
            "constructor",
        ),
        (
            "class A int x end impl A fn new int x return make A x end end fn main return A.new false end",
            "type",
        ),
        (
            "class A int x end impl A fn f return self.x end fn f return 2 end end fn main return 1 end",
            "duplicate",
        ),
        (
            "class A int x end impl A fn x return self.x end end fn main return 1 end",
            "method",
        ),
        (
            "class A int x end impl A fn f return self.x end fn main return 1 end",
            "function_block",
        ),
        (
            "class A int x end impl B fn f return 1 end end fn main return 2 end",
            "impl",
        ),
        ("class A int x end fn main A a return a.oops end", "field"),
        (
            "class A int x end impl A fn f int self return self end end fn main return 2 end",
            "duplicate",
        ),
        (
            r#"class A int x end impl A fn f put self "x" 1 return self end end fn main return 1 end"#,
            "read_only",
        ),
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, code, "{src}");
    }
}

#[test]
fn methods_infer_declared_returns_and_nested_types() {
    let code="class Point int x end class Box Point point end
    impl Point fn shift int n -> Point return Point.new add self.x n end end
    impl Box fn unpack -> Point return self.point end end
    fn factory int x -> Box return Box.new Point.new x end
    fn main int x set b call factory x set p b.unpack set q p.shift 2 set r b.point return add q.x r.x end";
    let p = Program::compile(code).unwrap();
    assert_eq!(p.run(&json!({"x":20})).unwrap(), 42);
}

#[test]
fn conditional_locals_and_casts() {
    let p=Program::compile("class P int x end class Q int y end fn main json src bool flag if flag set v P.new 1 assert eq v.x 1 else set v Q.new 2 assert eq v.y 2 end set v as P src return v.x end").unwrap();
    for flag in [true, false] {
        assert_eq!(p.run(&json!({"src":{"x":42},"flag":flag})).unwrap(), 42);
    }
    assert_eq!(
        p.run(&json!({"src":{},"flag":false})).unwrap_err().code,
        "field"
    );
}
#[test]
fn methods_on_struct_and_recursive_limits() {
    let p=Program::compile("struct Pair int a int b end impl Pair fn sum return add self.a self.b end end fn main Pair pair return pair.sum end").unwrap();
    assert_eq!(p.run(&json!({"pair":{"a":4,"b":6}})).unwrap(), 10);
    let p = Program::compile(STEP).unwrap();
    assert_eq!(p.run(&json!({"n":4})).unwrap(), 12);
    assert_eq!(p.run(&json!({"n":40})).unwrap_err().code, "call_depth");
}

#[test]
fn shared_types_diamond_files_and_constant_isolation() {
    let mut inputs = files(&[
        (
            "base",
            "const LOCAL 42 type Id int enum State Ready Sent end struct Tag Id id State state end",
        ),
        ("left", "use base struct L Tag tag end"),
        ("right", "use base class R Tag tag end"),
        (
            "main",
            "use right use left fn main Tag tag -> R return R.new tag end",
        ),
    ]);
    let project = Project::compile(&inputs).unwrap();
    let p = project.function("main").unwrap();
    assert_eq!(p.describe()["types"].as_object().unwrap().len(), 5);
    let input = json!({"tag":{"id":3,"state":"Ready"}});
    assert_eq!(p.run(&input).unwrap(), input);
    assert_eq!(
        p.run(&json!({"tag":{"id":3,"state":"Other"}}))
            .unwrap_err()
            .code,
        "variant"
    );
    inputs.insert("main".into(), "use base fn main return LOCAL end".into());
    assert_eq!(Project::compile(&inputs).unwrap_err().code, "undefined");
}

#[test]
fn report_ambiguous_missing_and_cyclic_imports() {
    for (main, a, b, code) in [
        (
            "use a use b fn main return 1 end",
            "type Id int",
            "type Id str",
            "import",
        ),
        (
            "use a use a fn main return 1 end",
            "type Id int",
            "type X str",
            "import",
        ),
        (
            "use missing fn main return 1 end",
            "type Id int",
            "type X str",
            "import",
        ),
        (
            "use ../secret fn main return 1 end",
            "type Id int",
            "type X str",
            "import",
        ),
        (
            "use a fn main return 1 end",
            "use b type Y int",
            "use a type X str",
            "import_cycle",
        ),
        (
            "use a fn main return 1 end",
            "struct P Mystery value end",
            "type X str",
            "declaration",
        ),
        (
            "use a fn main return 1 end",
            "class A int x end",
            "use a impl A fn foo return 2 end end",
            "impl",
        ),
    ] {
        let error = Project::compile(&files(&[("main", main), ("a", a), ("b", b)])).unwrap_err();
        assert_eq!(error.code, code, "{main} {error:?}");
        assert!(error.path.contains(".ai:"), "{error:?}");
    }
}
#[test]
fn file_local_names_do_not_capture_unrelated_methods() {
    let p = Project::compile(&files(&[
        (
            "one",
            "class Box int n end impl Box fn new int n return make Box add n 1 end end",
        ),
        (
            "two",
            "class Box int n end fn main set b Box.new 10 return b.n end",
        ),
    ]))
    .unwrap();
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 10);
}

#[test]
fn methods_share_linker_and_edits_are_transactional() {
    let mut p = Project::compile(&files(&[("models", MODELS), ("main", MAIN)])).unwrap();
    let input = json!({"price":250,"qty":3});
    assert_eq!(p.function("main").unwrap().run(&input).unwrap(), 750);
    assert_eq!(
        p.function("main")
            .unwrap()
            .run(&json!({"price":-1,"qty":3}))
            .unwrap_err()
            .path,
        "models.ai:6:1"
    );
    assert!(
        p.signatures()
            .contains("Item.total Item self int qty -> Cents")
    );
    assert!(
        p.context("Item.total")
            .unwrap()
            .contains("impl Item fn total")
    );
    assert!(p.context("main").unwrap().contains("use models"));
    let change = p
        .expand_bodies(&files(&[("Item.total", "return add 1 mul self.price qty")]))
        .unwrap();
    assert!(!change["Item.total"].contains("Item self"));
    assert!(
        p.apply(&change, |preview| {
            assert_eq!(preview.function("main")?.run(&input)?, 751);
            Err::<(), _>(Program::compile("bad").unwrap_err())
        })
        .is_err()
    );
    assert_eq!(p.function("main").unwrap().run(&input).unwrap(), 750);
    let (changed, n) = p
        .revised_bodies(&files(&[(
            "Item.new",
            "return make Item label add price 1",
        )]))
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(changed.function("main").unwrap().run(&input).unwrap(), 753);
    assert!(
        p.revised_bodies(&files(&[("Item.total", "return self.typo")]))
            .is_err()
    );
}

#[test]
fn scoped_library_calls() {
    let p = Project::compile(&files(&[
        ("shop.models", MODELS),
        ("shop.cart", &MAIN.replace("fn main", "fn checkout")),
        ("main", "return call shop.checkout 8 4"),
    ]))
    .unwrap();
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 32);
    assert!(p.signatures().contains("shop.Item.total"));
}
