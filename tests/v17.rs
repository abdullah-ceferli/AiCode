use aicode::{Access, Database, Program, Project, pack};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn run(src: &str) -> aicode::Result<Value> {
    Program::compile(src)?.run(&json!({}))
}

#[test]
fn spawn_two_and_collect_in_either_order() {
    let guide = include_str!("../prompts/async.md");
    assert_eq!(run(guide).unwrap(), 25);
    assert_eq!(run(&pack(guide)).unwrap(), 25);
    let src = r#"async fn tag str label -> str return cat label "!" end
fn main spawn a call tag "first" spawn b call tag "second" return cat await b await a end"#;
    assert_eq!(run(src).unwrap(), "second!first!");
    assert_eq!(run("async fn id<T> T n -> T return n end fn main spawn a call id<int> 5 return add await a await call id<int> 7 end").unwrap(),12);
}
#[test]
fn worker_arguments_are_snapshots_and_results_are_typed() {
    let src = "async fn copy ints xs -> ints return xs end fn main list xs push xs 1 spawn t call copy xs push xs 2 return await t end";
    assert_eq!(run(src).unwrap(), json!([1]));
    let src = "class Item int price end async fn item -> Item return Item.new 45 end fn main spawn t call item set x await t return x.price end";
    assert_eq!(run(src).unwrap(), 45);
    let src =
        "async fn f float n -> float return n end fn main spawn t call f 1.5 return await t end";
    assert_eq!(run(src).unwrap(), 1.5);
}
#[test]
fn worker_errors_are_delivered_at_await() {
    let src = "async fn fail -> int\n throw \"bad\"\n return 1 end\nfn main spawn job call fail return await job end";
    let error = run(src).unwrap_err();
    assert_eq!((error.code, error.path.as_str()), ("thrown", "main.ai:2:1"));
    let caught = src.replace("return await job", "return try await job catch e 9");
    assert_eq!(run(&caught).unwrap(), 9);
    let p = Program::compile(include_str!("../examples/parallel.ai")).unwrap();
    for case in
        serde_json::from_str::<Vec<Value>>(include_str!("../examples/parallel.cases.json")).unwrap()
    {
        assert_eq!(p.run(&case["input"]).unwrap(), case["expect"]);
    }
}
#[test]
fn task_ownership_is_checked_before_execution() {
    for main in [
        "return call f 1",
        "spawn t call f 1 return 1",
        "spawn t call f 1 return add await t await t",
        "spawn t call f 1 spawn t call f 2 return await t",
        "set t 5 spawn t call f 1 return await t",
        "spawn t call f 1 return if true await t 0",
        "if true spawn t call f 1 end return await t",
        "spawn t call f 1 range x 1 set z await t end return 1",
        "spawn t call f 1 return try 0 catch err await t",
        "return await missing",
        "spawn t call g return await t",
        "spawn t call f false return await t",
        "return await call g",
    ] {
        let src =
            format!("async fn f int n -> int return n end fn g return 7 end fn main {main} end");
        assert!(Program::compile(&src).is_err(), "{src}");
    }
}
#[test]
fn task_limits_and_worker_capabilities() {
    let src = "async fn f -> int return 1 end fn main spawn t call f return await t end";
    let body = "spawn t call f set n await t ".repeat(9);
    assert_eq!(
        run(&src.replace("spawn t call f return await t", &format!("{body}return n")))
            .unwrap_err()
            .code,
        "task_limit"
    );
    let src = "async fn f -> int return 1 end async fn g -> int spawn a call f return await a end fn main spawn b call g return await b end";
    assert_eq!(run(src).unwrap_err().code, "task_limit");
    let src = "async fn f -> int range i 120000 end return 0 end fn main spawn t call f return try await t catch e 3 end";
    assert_eq!(run(src).unwrap_err().code, "step_limit");
    let mut access = Access::default();
    access.database = Some(Database::Sqlite(":memory:".into()));
    for (action, code) in [
        (r#"write "test" "data""#, "files_read_only"),
        (r#"set rows query "select 1" []"#, "database_disabled"),
    ] {
        let program=Program::compile(&format!("async fn f -> int {action} return 0 end fn main spawn t call f return try await t catch e 1 end")).unwrap();
        assert_eq!(
            program
                .run_with_access(&json!({}), &access)
                .unwrap_err()
                .code,
            code
        );
    }
}
#[test]
fn worker_http_keeps_grants_and_audit_metadata() {
    let p = Program::compile(include_str!("../examples/parallel_http.ai")).unwrap();
    assert_eq!(p.audit()["operations"]["fetch"]["count"], 1);
    let input = json!({"first":"http://127.0.0.1/","second":"http://127.0.0.1/"});
    assert_eq!(p.run(&input).unwrap_err().code, "network_denied");
}
#[test]
fn cross_file_async_edits_relink_the_callers() {
    let p = Project::compile(&BTreeMap::from([
        (
            "util".into(),
            "async fn job int n -> int return add n 1 end".into(),
        ),
        (
            "main".into(),
            "fn main spawn t call job 4 return await t end".into(),
        ),
    ]))
    .unwrap();
    assert!(p.api("job").contains("async job int n -> int"));
    assert_eq!(p.function("job").unwrap().describe()["async"], true);
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 5);
    let (new, rebuilt) = p
        .revised_bodies(&BTreeMap::from([("job".into(), "return mul n 2".into())]))
        .unwrap();
    assert_eq!(rebuilt, 2);
    assert_eq!(new.function("main").unwrap().run(&json!({})).unwrap(), 8);
    assert!(
        p.revised_bodies(&BTreeMap::from([(
            "main".into(),
            "return call job 4".into()
        )]))
        .is_err()
    );
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 5);
}
