use aicode::{MAX_BYTES, MAX_ITEMS, MAX_MODULES, Program, Project};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

fn run(src: &str, args: Value) -> Value {
    Program::compile(src).unwrap().run(&args).unwrap()
}

#[test]
fn nested_snapshots_arrays_and_objects() {
    let code = r#"json doc set out doc set xs get doc "rows"
        set row get xs 0 put row "items" range 3 put xs 0 row
        put out "rows" xs put out "orig" doc
        put out "labels" keys row del out "remove" return out"#;
    let doc = json!({"rows":[{"name":"β"},null],"remove":false});
    assert_eq!(
        run(code, json!({"doc":doc})),
        json!({
        "rows":[{"name":"β","items":[0,1,2]},null],"orig":doc,"labels":["items","name"]})
    );
    assert_eq!(
        run(
            "new xs array push xs true push xs xs each v xs push xs v end return xs",
            json!({})
        ),
        json!([true, [true], true, [true]])
    );
    assert_eq!(
        run("new d json put d \"copy\" d return d", json!({})),
        json!({"copy":{}})
    );
}

#[test]
fn nested_pipelines_and_conversions() {
    let input = json!({"doc":[{"id":3,"sub":[1]},{"id":2,"sub":[1,2]}]});
    assert_eq!(
        run(
            r#"json doc return sum map doc x as int get x "id""#,
            input.clone()
        ),
        5
    );
    assert_eq!(
        run(
            r#"json doc return map filter doc x ge as int get x "id" 2 x get x "sub""#,
            input
        ),
        json!([[1], [1, 2]])
    );
    assert_eq!(
        run("json xs return map xs x x", json!({"xs":[]})),
        json!([])
    );
    assert_eq!(
        run("json xs return sum as floats xs", json!({"xs":[1,0.25]})),
        1.25
    );
    assert_eq!(
        run(
            r#"json d return get as dict:bool d "x""#,
            json!({"d":{"x":true}})
        ),
        true
    );
    assert_eq!(
        run("return as json map range 2 i real i", json!({})),
        json!([0.0, 1.0])
    );
    assert_eq!(
        run(
            "json x return parse dump x",
            json!({"x":[{"a":"a\nb","b":null}]})
        ),
        json!([{"a":"a\nb","b":null}])
    );
    assert_eq!(
        run(r#"json x return len get x "s""#, json!({"x":{"s":"🙂x"}})),
        2
    );
    let source = json!({"inputs":{"data":"json"},"code":[
        ["new","a","array"],["get","v","data",{"str":"n"}],["as","n","int","v"],
        ["push","a","n"],["new","d","object"],["put","d",{"str":"xs"},"a"],["return","d"]]});
    assert_eq!(
        run(&source.to_string(), json!({"data":{"n":5}})),
        json!({"xs":[5]})
    );
}

#[test]
fn json_failures_are_bounded_and_located() {
    for (src, err) in [
        ("new d object return get d 1", "type"),
        ("new d object return get d \"absent\"", "missing_key"),
        ("new a array put a 0 1 return a", "bounds"),
        ("new a array return get a -1", "bounds"),
        ("new a array return keys a", "type"),
        ("new d object return map d x x", "type"),
        ("return as int parse \"false\"", "input_type"),
        (r#"return parse "{\"x\":1,\"x\":2}""#, "invalid_json"),
        ("new a array range i 35 push a a end return a", "item_limit"),
        (
            "new d object range i 35 put d \"x\" d end return d",
            "json_depth",
        ),
    ] {
        let e = Program::compile(src).unwrap().run(&json!({})).unwrap_err();
        assert_eq!(e.code, err, "{src}");
        assert!(e.path.starts_with("source:"), "{e}");
    }
    for src in [
        "json x push x 1 return x",
        "new a array put a true 1 return a",
        "return as bool 1",
        "return as other parse \"true\"",
        "write \"name\" true return 1",
        "new d dict put d \"x\" range 4 return d",
    ] {
        assert!(Program::compile(src).is_err(), "{src}");
    }
    let program = Program::compile("json d return d").unwrap();
    let mut deep = Value::Null;
    for _ in 0..33 {
        deep = json!([deep]);
    }
    assert_eq!(
        program.run(&json!({"d":deep})).unwrap_err().code,
        "json_depth"
    );
    assert_eq!(
        program
            .run(&json!({"d":[vec![false;MAX_ITEMS]]}))
            .unwrap_err()
            .code,
        "item_limit"
    );
}

struct Temp(PathBuf);
impl Temp {
    fn new(test: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "v05-{test}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn text_and_json_files_are_explicit_and_round_trip() {
    let dir = Temp::new("files");
    let code = r#"assert not exists "data.txt"
        write "data.txt" "first"
        write "data.txt" "second"
        append "data.txt" " ☕"
        new d object put d "text" read "data.txt"
        put d "nums" range 2 save "out.json" d
        return load "out.json""#;
    let p = Program::compile(code).unwrap();
    assert_eq!(p.run(&json!({})).unwrap_err().code, "files_disabled");
    let result = p.run_with_files(&json!({}), Some(&dir.0)).unwrap();
    assert_eq!(result, json!({"text":"second ☕","nums":[0,1]}));
    assert_eq!(
        fs::read_to_string(dir.0.join("out.json")).unwrap(),
        result.to_string()
    );
    let p = Program::compile(r#"append "log" "x" return read "log""#).unwrap();
    for expected in ["x", "xx"] {
        assert_eq!(
            p.run_with_files(&json!({}), Some(&dir.0)).unwrap(),
            expected
        );
    }
}

#[test]
fn malformed_files_and_limits_leave_existing_bytes_intact() {
    let dir = Temp::new("guard");
    let p = Program::compile("str path return read path").unwrap();
    let error = |name: &str| {
        p.run_with_files(&json!({"path":name}), Some(&dir.0))
            .unwrap_err()
            .code
    };
    for name in [
        "../x", "x/y", r"x\y", "CON.txt", "C:other", ".", "..", "foo.", "NUL", "x:abc", "",
    ] {
        assert_eq!(error(name), "file_name", "{name}");
    }
    assert_eq!(error("missing"), "file_missing");
    fs::create_dir(dir.0.join("folder")).unwrap();
    assert_eq!(error("folder"), "file_type");
    fs::write(dir.0.join("bad"), [255]).unwrap();
    assert_eq!(error("bad"), "encoding");
    fs::write(dir.0.join("big"), vec![b'a'; MAX_BYTES]).unwrap();
    let append = Program::compile(r#"append "big" "x" return true"#).unwrap();
    assert_eq!(
        append
            .run_with_files(&json!({}), Some(&dir.0))
            .unwrap_err()
            .code,
        "size_limit"
    );
    assert_eq!(
        fs::metadata(dir.0.join("big")).unwrap().len(),
        MAX_BYTES as u64
    );
    let many = Program::compile(r#"range i 257 set x exists "big" end return 0"#).unwrap();
    assert_eq!(
        many.run_with_files(&json!({}), Some(&dir.0))
            .unwrap_err()
            .code,
        "file_limit"
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.0.join("big"), dir.0.join("link")).unwrap();
        assert_eq!(error("link"), "file_type");
    }
}

fn sources(values: &[(&str, &str)]) -> BTreeMap<String, String> {
    values
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn qualified_libraries_relink_callers_and_reuse_untouched_functions() {
    let p = Project::compile(&sources(&[
        ("main", "return add call a.run 1 call b.run 1"),
        ("a.run", "int x return call helper x"),
        ("b.run", "int x return call helper x"),
        ("a.helper", "int x return add x 1"),
        ("b.helper", "int x return add x 2"),
    ]))
    .unwrap();
    let (next, n) = p
        .revised_bodies(&sources(&[("a.helper", "return add x 10")]))
        .unwrap();
    assert_eq!(n, 3);
    assert!(std::ptr::eq(
        p.function("b.run").unwrap(),
        next.function("b.run").unwrap()
    ));
    assert_eq!(next.function("main").unwrap().run(&json!({})).unwrap(), 14);
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 5);
    assert_eq!(next.api("a.").lines().count(), 2);
    assert_eq!(
        p.revised(&sources(&[("a.helper", "int x return call run x")]))
            .unwrap_err()
            .code,
        "cycle"
    );
    assert_eq!(
        p.revised(&sources(&[("b.helper", "bool x return x")]))
            .unwrap_err()
            .code,
        "type"
    );
    assert_eq!(
        p.revised_bodies(&sources(&[("b.helper", "int y return y")]))
            .unwrap_err()
            .code,
        "signature"
    );
}

#[test]
fn focus_deduplicates_shared_signatures_and_large_projects_compile() {
    let mut files = sources(&[
        ("common", "int x return mul 2 x"),
        ("main", "return call f0"),
    ]);
    for i in 0..MAX_MODULES - 2 {
        files.insert(format!("f{i}"), format!("return call common {i}"));
    }
    let project = Project::compile(&files).unwrap();
    let selection = project
        .focus(&["f0".into(), "f1".into(), "f0".into()])
        .unwrap();
    assert_eq!(selection.matches("common int x -> int").count(), 1);
    assert_eq!(selection.matches("f0 -> int").count(), 1);
    assert!(!selection.contains("f2"));
    assert_eq!(
        project
            .revised_bodies(&sources(&[("f0", "return 1")]))
            .unwrap()
            .1,
        2
    );
    files.insert("extra".into(), "return 1".into());
    assert_eq!(Project::compile(&files).unwrap_err().code, "module_count");
}
