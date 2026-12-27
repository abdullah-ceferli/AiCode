use aicode::{Program, Project, pack};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SHIPMENT: &str = include_str!("../examples/shipment.ai");

#[test]
fn raw_and_packed_shipment_match() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/shipment.cases.json")).unwrap();
    for source in [SHIPMENT.to_string(), pack(SHIPMENT)] {
        let p = Program::compile(&source).unwrap();
        assert_eq!(p.describe()["inputs"]["parcel"], "Parcel");
        assert_eq!(
            p.describe()["types"]["State"]["enum"],
            json!(["Ready", "Sent"])
        );
        assert_eq!(p.result_name(), "Parcel");
        assert_eq!(p.output_type(), "json");
        for case in &cases {
            match p.run(&case["input"]) {
                Ok(v) => assert_eq!(case["expect"], v),
                Err(e) => assert_eq!(case["error"], e.code),
            }
        }
    }
}
#[test]
fn nested_structs_and_collections() {
    let p=Program::compile("type Tags strs struct Info Tags tags dict:int scores end struct Member Info info bool active end fn main Member user return get Info.scores Member.info user get Info.tags Member.info user 0 end").unwrap();
    let mut obj = json!({"user":{"info":{"tags":["a"],"scores":{"a":42}},"active":true}});
    assert_eq!(p.run(&obj).unwrap(), 42);
    obj["user"]["info"]["scores"]["a"] = json!(false);
    let err = p.run(&obj).unwrap_err();
    assert!(err.message.contains("Member.info") && err.message.contains("Info.scores"));
    assert!(err.path.starts_with("main.ai:"));
}
#[test]
fn constructor_types_and_spelling_checked_during_compilation() {
    for (src, code) in [
        ("struct A int x end fn main return make A false end", "type"),
        ("enum S A B end fn main return S.C end", "variant"),
        ("struct A int x end fn main A a return A.y a end", "field"),
        (
            "struct A int x int x end fn main return 1 end",
            "declaration",
        ),
        ("struct A A a end fn main return 1 end", "declaration"),
        ("enum A B B end fn main return 1 end", "declaration"),
        ("enum A end fn main return 1 end", "declaration"),
        (
            "type Id int type Id str fn main return 1 end",
            "declaration",
        ),
        ("type Id Unknown fn main return 1 end", "declaration"),
        ("type Id int fn main -> Id return false end", "type"),
        ("struct P int x end", "function_block"),
        (
            "struct P int x end fn main return make Missing 1 end",
            "struct",
        ),
        (
            "enum S A B struct P S status end fn main return S.A end",
            "declaration",
        ),
    ] {
        assert_eq!(Program::compile(src).unwrap_err().code, code, "{src}");
    }
}
#[test]
fn json_casts_outputs_and_mutated_values_are_checked() {
    let p=Program::compile("enum State On Off end struct Light State state end fn main json data -> State return Light.state as Light data end").unwrap();
    assert_eq!(p.run(&json!({"data":{"state":"On"}})).unwrap(), "On");
    assert_eq!(
        p.run(&json!({"data":{"state":"bad"}})).unwrap_err().code,
        "variant"
    );
    assert_eq!(p.run(&json!({"data":[]})).unwrap_err().code, "struct");
    let p = Program::compile(
        r#"struct P int x end fn main -> P set p make P 4 put p "x" "oops" return p end"#,
    )
    .unwrap();
    assert_eq!(p.run(&json!({})).unwrap_err().code, "input_type");
    let p = Program::compile(
        "enum State On Off end fn main json data -> State return as State data end",
    )
    .unwrap();
    assert_eq!(p.run(&json!({"data":"Off"})).unwrap(), "Off");
    assert_eq!(p.run(&json!({"data":"Other"})).unwrap_err().code, "variant");
}
#[test]
fn body_edits_preserve_contracts_and_rollback() {
    let mut project =
        Project::compile(&BTreeMap::from([("shipment".into(), SHIPMENT.into())])).unwrap();
    assert!(project.signatures().contains("ship Parcel p -> Parcel"));
    assert!(project.context("main").unwrap().contains("struct Parcel"));
    let edit = |v: &str| BTreeMap::from([("ship".to_owned(), v.into())]);
    assert_eq!(
        project
            .expand_bodies(&edit("Parcel q return q"))
            .unwrap_err()
            .code,
        "signature"
    );
    let changed = project.expand_bodies(&edit("return p")).unwrap();
    let input = json!({"parcel":{"id":22,"weight":3,"state":"Ready"}});
    assert!(
        project
            .apply(&changed, |p| {
                assert_eq!(p.function("main")?.run(&input)?["state"], "Ready");
                Err::<(), _>(Program::compile("bad").unwrap_err())
            })
            .is_err()
    );
    assert_eq!(
        project.function("main").unwrap().run(&input).unwrap()["state"],
        "Sent"
    );
    let (new, n) = project.revised_bodies(&edit("return p")).unwrap();
    assert_eq!(n, 2);
    assert_eq!(new.signatures(), project.signatures());
}
#[test]
fn file_local_types_cross_files_as_checked_values() {
    let p=Project::compile(&BTreeMap::from([
        ("main".into(),"json obj return call norm obj".into()),
        ("numbers".into(),"const K 2 type Count int struct Group Count n end fn norm Group g -> Count return mul K Group.n g end".into())
    ])).unwrap();
    let main = p.function("main").unwrap();
    assert_eq!(main.run(&json!({"obj":{"n":3}})).unwrap(), 6);
    let err = main.run(&json!({"obj":{}})).unwrap_err();
    assert_eq!(err.code, "field");
    assert!(err.path.starts_with("numbers.ai:"));
}
#[test]
fn old_identifiers_and_private_rows() {
    assert_eq!(
        Program::compile("int make return make")
            .unwrap()
            .run(&json!({"make":3}))
            .unwrap(),
        3
    );
    assert!(
        Program::compile(r#"{"inputs":{},"code":[["@expect",1,"int","Bad",true],["return",1]]}"#)
            .is_err()
    );
}
