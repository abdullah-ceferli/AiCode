use aicode::{Program, Project, native};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::{fs, process::Command};

#[test]
fn reject_overdeep_rust_blocks_without_affecting_the_vm() {
    let src = format!("{}{}return 1", "if true ".repeat(65), "end ".repeat(65));
    let prog = Program::compile(&src).unwrap();
    assert_eq!(prog.run(&json!({})).unwrap(), 1);
    assert_eq!(native::generate(&prog).unwrap_err().code, "native_depth");
}

#[test]
fn emitted_rust_matches_vm_results_errors_and_source_locations() {
    // A single isolated Cargo workspace builds all generated cases without network access.
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&target).unwrap();
    let target = target.canonicalize().unwrap();
    let name = format!(
        "native-parity-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let folder = target.join(&name);
    let root = Program::compile(include_str!("../examples/rolling.ai")).unwrap();
    native::export(&root, &folder).unwrap();
    assert_eq!(
        native::export(&root, &folder).unwrap_err().code,
        "destination_exists"
    );
    let src = folder.join("src");
    let mut main = fs::read_to_string(src.join("main.rs")).unwrap();
    let mut index = 0;
    let mut add = |program: &Program, inputs: Vec<Value>| {
        let module = format!("sample{index}");
        let mut code = native::generate(program).unwrap();
        writeln!(main, "#[cfg(test)] mod {module};").unwrap();
        writeln!(code, "#[test] fn parity() {{").unwrap();
        for input in inputs {
            let expected = match program.run(&input) {
                Ok(v) => json!({"ok":v}),
                Err(e) => json!({"err":e.to_json()}),
            };
            writeln!(
                code,
                "let input = parse_json({:?}).unwrap();",
                input.to_string()
            )
            .unwrap();
            code.push_str(
                r#"let result = match run(&input) {
                Ok(v) => serde_json::json!({"ok":v}),
                Err(e) => serde_json::json!({"err":e.to_json()}),
            };
            "#,
            );
            writeln!(
                code,
                "assert_eq!(result,parse_json({:?}).unwrap());",
                expected.to_string()
            )
            .unwrap();
        }
        writeln!(code, "}}").unwrap();
        fs::write(src.join(format!("{module}.rs")), code).unwrap();
        index += 1;
    };
    let cases =
        serde_json::from_str::<Vec<Value>>(include_str!("../examples/rolling.cases.json")).unwrap();
    add(
        &root,
        cases.into_iter().map(|v| v["input"].clone()).collect(),
    );
    let parallel = Program::compile(include_str!("../examples/parallel.ai")).unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/parallel.cases.json")).unwrap();
    add(
        &parallel,
        cases.into_iter().map(|c| c["input"].clone()).collect(),
    );
    for source in [
        include_str!("../prompts/async.md"),
        "async fn copy ints xs -> ints return xs end fn main list xs push xs 1 spawn t call copy xs push xs 2 return await t end",
        "async fn f -> int range i 120000 end return 0 end fn main spawn t call f return try await t catch e 3 end",
        "async fn id<T> T n -> T return n end fn main spawn a call id<int> 5 return add await a await call id<int> 7 end",
        r#"async fn bad -> int throw "oops" return 1 end fn main spawn t call bad return await t end"#,
        r#"async fn tag str s -> str return cat s "!" end fn main spawn a call tag "a" spawn b call tag "b" return cat await b await a end"#,
    ] {
        add(&Program::compile(source).unwrap(), vec![json!({})]);
    }
    let recovery = Program::compile(include_str!("../examples/recovery.ai")).unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/recovery.cases.json")).unwrap();
    add(
        &recovery,
        cases.into_iter().map(|c| c["input"].clone()).collect(),
    );
    for source in [
        "return try try div 1 0 catch e unwrap int none catch outer 5",
        "return try unwrap bool some false catch e true",
        "set hits 0 range x 4 try range y 3 assert ne y 1 end catch err set hits add hits x end end return hits",
        r#"new obj object try throw "bad" catch e put obj "reason" e end return obj"#,
        r#"return try read "private" catch e "ok""#,
        r#"{"inputs":{},"code":[["set","n",0],["try"],["assert",false],["catch","err"],["set","n",1],["end"],["return","n"]]}"#,
    ] {
        add(&Program::compile(source).unwrap(), vec![json!({})]);
    }
    let shipment = Program::compile(include_str!("../examples/shipment.ai")).unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/shipment.cases.json")).unwrap();
    add(
        &shipment,
        cases.into_iter().map(|v| v["input"].clone()).collect(),
    );
    let cart = Project::compile(&std::collections::BTreeMap::from([
        (
            "main".into(),
            include_str!("../examples/cart/main.ai").into(),
        ),
        (
            "models".into(),
            include_str!("../examples/cart/models.ai").into(),
        ),
    ]))
    .unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/cart/cases.json")).unwrap();
    add(
        cart.function("main").unwrap(),
        cases.into_iter().map(|v| v["input"].clone()).collect(),
    );
    let pricing = Project::compile(&std::collections::BTreeMap::from([
        (
            "contracts".into(),
            include_str!("../examples/pricing/contracts.ai").into(),
        ),
        (
            "items".into(),
            include_str!("../examples/pricing/items.ai").into(),
        ),
        (
            "main".into(),
            include_str!("../examples/pricing/main.ai").into(),
        ),
    ]))
    .unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../examples/pricing/cases.json")).unwrap();
    add(
        pricing.function("main").unwrap(),
        cases.into_iter().map(|v| v["input"].clone()).collect(),
    );
    for (code, inputs) in [
        (
            "fn repeat<T> T x int n -> T return if le n 0 x call repeat<T> x sub n 1 end fn main int n return call repeat<str> \"ok\" n end",
            vec![json!({"n":4}), json!({"n":50})],
        ),
        (
            "class Step int size end impl Step fn times int n -> int return if le n 0 0 add self.size self.times sub n 1 end end fn main int n set s Step.new 3 return s.times n end",
            vec![json!({"n":4}), json!({"n":40})],
        ),
        (
            "class User str name end impl User fn greet return cat \"Hello \" self.name end end fn main User u return u.greet end",
            vec![
                json!({"u":{"name":"Sara"}}),
                json!({"u":{"name":1}}),
                json!({"u":{}}),
            ],
        ),
        (
            "enum Level Low High end fn main Level flag -> Level return flag end",
            vec![json!({"flag":"Low"}), json!({"flag":"x"})],
        ),
        (
            "struct Line ints nums end struct Box Line line end fn main Box b return sum Line.nums Box.line b end",
            vec![
                json!({"b":{"line":{"nums":[3,7]}}}),
                json!({"b":{"line":{"nums":[3,false]}}}),
            ],
        ),
        (
            "type Id int fn main Id x -> Id return add x 1 end",
            vec![json!({"x":5}), json!({"x":i64::MAX})],
        ),
        (
            include_str!("../examples/positive.ai"),
            vec![
                json!({"xs":[-1,4,8]}),
                json!({"xs":[]}),
                json!({"xs":[i64::MAX,1]}),
                json!({"xs":[i64::MAX,1,false]}),
                json!({"xs":[1],"z":0}),
                json!({}),
            ],
        ),
        (
            include_str!("../examples/squares.ai"),
            vec![
                json!({"xs":[-2,0,1,6],"low":1}),
                json!({"xs":[i64::MAX],"low":1}),
                json!({"xs":[-1,1.5],"low":0}),
            ],
        ),
        (
            include_str!("../examples/dot.ai"),
            vec![
                json!({"a":[2,-3],"b":[3,4]}),
                json!({"a":[1],"b":[]}),
                json!({"a":[0,1],"b":[2,"x"]}),
                json!({"a":[i64::MAX],"b":[2]}),
            ],
        ),
        (
            "int n set s 0 range i n set s add s i end return s",
            vec![json!({"n":10}), json!({"n":-1}), json!({"n":500000})],
        ),
        (
            "int a int b return div a b",
            vec![
                json!({"a":10,"b":2}),
                json!({"a":0,"b":0}),
                json!({"a":i64::MIN,"b":-1}),
            ],
        ),
        (
            "bool ok int v return if ok gt v 0 le v 1",
            vec![json!({"ok":true,"v":5}), json!({"ok":false,"v":5})],
        ),
        (
            include_str!("../examples/factorials.ai"),
            vec![
                json!({"n":0}),
                json!({"n":6}),
                json!({"n":-1}),
                json!({"n":21}),
                json!({"n":80}),
            ],
        ),
        (
            "fn main int n -> bool return if eq n 0 true call odd sub n 1 end fn odd int n -> bool return if eq n 0 false call main sub n 1 end",
            vec![
                json!({"n":1}),
                json!({"n":30}),
                json!({"n":31}),
                json!({"n":32}),
            ],
        ),
        (
            "int n str x -> str const next sub n 1 return if eq n 0 x call main next cat x \"!\"",
            vec![json!({"n":2,"x":"hello"}), json!({"n":33,"x":""})],
        ),
        (
            "ints xs int n -> ints const copy xs return if eq n 0 copy call main xs sub n 1",
            vec![json!({"xs":[1,2],"n":5}), json!({"xs":[],"n":0})],
        ),
        (
            include_str!("../examples/dot.ai"),
            vec![
                json!({"a":[-4,2],"b":[2,1]}),
                json!({"a":[0],"b":[]}),
                json!({"a":[i64::MAX],"b":[2]}),
                json!({"a":[i64::MAX,1],"b":[1,1]}),
            ],
        ),
        (
            "ints xs return sum xs",
            vec![
                json!({"xs":[i64::MAX,1]}),
                json!({"xs":[]}),
                json!({"xs":[1,-1,7]}),
            ],
        ),
        (
            "ints xs return prod xs",
            vec![json!({"xs":[i64::MIN,-1]}), json!({"xs":[2,3,5]})],
        ),
        (
            "floats xs return sum xs",
            vec![json!({"xs":[1e308,1e308]}), json!({"xs":[2,3.5,-1]})],
        ),
        (
            "ints xs return sum map filter xs x ge x 0 x mul x x",
            vec![
                json!({"xs":[-2,3,4]}),
                json!({"xs":[i64::MAX]}),
                json!({"xs":[3037000499i64,3037000499i64]}),
            ],
        ),
        (
            "ints xs int n range i n end return sum filter xs x gt x 0",
            vec![
                json!({"xs":[1,-1,2],"n":999983}),
                json!({"xs":[1,-1,2],"n":999984}),
            ],
        ),
        (
            include_str!("../examples/echo.ai"),
            vec![json!({"endpoint":"tcp://127.0.0.1:3333","message":"ping","datagram":false})],
        ),
        (
            include_str!("../examples/sync.ai"),
            vec![json!({"url":"http://127.0.0.1:8000"})],
        ),
        (
            include_str!("../examples/notes.ai"),
            vec![json!({"note":"test"})],
        ),
        (r#"return post "https://example.test" 1"#, vec![json!({})]),
        (
            include_str!("../examples/nested.ai"),
            vec![
                json!({"doc":{"rows":[{"name":"Sam"}]}}),
                json!({"doc":{"rows":[{}]}}),
                json!({"doc":{"rows":false}}),
            ],
        ),
        (
            r#"json d set c d put c "a" range 3 del c "z" assert has c "a" return parse dump c"#,
            vec![json!({"d":{"z":[1],"x":null}}), json!({"d":[]})],
        ),
        (
            r#"new a array push a range 3 push a a put a 0 true return get a 1"#,
            vec![json!({})],
        ),
        (
            r#"json d return map d x get x "child""#,
            vec![json!({"d":[{"child":{"a":[3]}},{"child":null}]})],
        ),
        (r#"return read "data.txt""#, vec![json!({})]),
        (
            r#"json d return as floats get d "items""#,
            vec![json!({"d":{"items":[1.2,2.3]}})],
        ),
        (
            include_str!("../examples/summary.ai"),
            vec![json!({"xs":[1.25,2,0.125]}), json!({"xs":[]})],
        ),
        (
            include_str!("../examples/frequency.ai"),
            vec![json!({"words":["sun","★","sun",""]})],
        ),
        (
            include_str!("../examples/checkout.ai"),
            vec![
                json!({"cart":["a","b"],"prices":{"a":1.5,"b":2}}),
                json!({"cart":["x"],"prices":{}}),
            ],
        ),
        (
            r#"dict:bool d set a d del a "x" put a "z" has d "x" return values a"#,
            vec![json!({"d":{"x":true,"y":false}})],
        ),
        (
            r#"dict d return lookup d "a" 2.5"#,
            vec![
                json!({"d":{}}),
                json!({"d":{"a":true}}),
                json!({"d":{"a":3.5}}),
            ],
        ),
        (
            r#"dict:str d return map keys d k upper get d k"#,
            vec![json!({"d":{"c":"a","a":"x"}})],
        ),
        (
            "float x return sqrt add 1.25 x",
            vec![json!({"x":1.25}), json!({"x":-9}), json!({"x":"2"})],
        ),
        (
            "return map map range 5 x div x 2.0 y ge y 1",
            vec![json!({})],
        ),
        ("return mul 1e308 2", vec![json!({})]),
        ("return add 9007199254740993 0.5", vec![json!({})]),
        (
            "new xs floats push xs -2.5 return text round get xs 0",
            vec![json!({})],
        ),
        (
            "int n return if eq n 0 -1 div 5 n",
            vec![json!({"n":0}), json!({"n":-2}), json!({}), json!({"n":"a"})],
        ),
        (
            "ints xs return any xs x gt x 0",
            vec![json!({"xs":[]}), json!({"xs":[-2,1,2]})],
        ),
        (
            "return map range 5 i if eq i 0 -1 div 10 i",
            vec![json!({})],
        ),
        ("return if true range 2 range 3", vec![json!({})]),
        (
            "list a push a 42 each x a push a add x 1 end return a",
            vec![json!({})],
        ),
        ("return not false", vec![json!({})]),
        ("return get range 0 0", vec![json!({})]),
        ("return mul 9223372036854775807 2", vec![json!({})]),
        ("return sum range -1", vec![json!({})]),
        ("return sum range 1000001", vec![json!({})]),
        ("return range 100001", vec![json!({})]),
        (
            r#"return cat "🙂 # \"quoted\" " "}; panic!(\"data\"); //""#,
            vec![json!({})],
        ),
        (
            include_str!("../examples/tag.json"),
            vec![json!({"label":" Zoe ", "id":17})],
        ),
        (
            r#"{"inputs":{},"code":[["div","a",1,0],["return","a"]]}"#,
            vec![json!({})],
        ),
    ] {
        add(&Program::compile(code).unwrap(), inputs);
    }
    let files = [
        (
            "main",
            "ints xs str s return cat s text add call total xs call total xs",
        ),
        ("total", "ints xs return div sum call times xs len xs"),
        ("times", "ints xs return map xs x mul x 2"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let project = Project::compile(&files).unwrap();
    add(
        project.function("main").unwrap(),
        vec![json!({"xs":[-1,5],"s":"sum "}), json!({"xs":[],"s":"fail"})],
    );
    let files = [
        (
            "main",
            "dict:float d float x return if gt x 0 call update d x d",
        ),
        (
            "update",
            r#"dict:float d float n set out d put out "x" n return out"#,
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let project = Project::compile(&files).unwrap();
    add(
        project.function("main").unwrap(),
        vec![json!({"d":{},"x":3.5}), json!({"d":{"a":1.1},"x":-1.0})],
    );
    let files = [
        ("main", include_str!("../examples/analytics/main.ai")),
        (
            "summarize",
            include_str!("../examples/analytics/summarize.ai"),
        ),
        ("stats.mean", include_str!("../libraries/stats/mean.ai")),
        (
            "stats.variance",
            include_str!("../libraries/stats/variance.ai"),
        ),
        (
            "stats.deviation",
            include_str!("../libraries/stats/deviation.ai"),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let project = Project::compile(&files).unwrap();
    let mut module = native::generate(project.function("main").unwrap()).unwrap();
    fs::write(
        folder.join("samples.json"),
        include_str!("../examples/analytics/samples.json"),
    )
    .unwrap();
    module.push_str(r#"
    #[test] fn native_files(){
        let root=std::path::Path::new(".");
        let result=run_with_files(&serde_json::json!({}),Some(root)).unwrap();
        assert_eq!(result,serde_json::json!({"name":"demo","scores":[2.0,6.0],"mean":4.0,"deviation":2.0}));
        assert_eq!(result,parse_json(&std::fs::read_to_string("report.json").unwrap()).unwrap());
    }
    "#);
    module.push_str(r#"
    #[test] fn native_read_only_files(){
        let mut access=Access::default();
        access.option("--fs-read",".").unwrap();
        assert_eq!(run_with_access(&serde_json::json!({}),&access).unwrap_err().code,"files_read_only");
    }
    "#);
    fs::write(src.join("analytics.rs"), module).unwrap();
    main.push_str("\n#[cfg(test)] mod analytics;\n");
    let mut sql =
        native::generate(&Program::compile(include_str!("../examples/notes.ai")).unwrap()).unwrap();
    sql.push_str(
        r#"
    #[test] fn sqlite(){
        let mut access=Access::default();
        access.option("--db",":memory:").unwrap();
        let result=run_with_access(&serde_json::json!({"note":"O'Brien"}),&access).unwrap();
        assert_eq!(result,serde_json::json!([{"message":"O'Brien"}]));
    }
    "#,
    );
    sql.push_str(r#"
    #[test] fn native_read_only_database(){
        let mut access=Access::default();
        access.option("--db-read","unused.sqlite").unwrap();
        assert_eq!(run_with_access(&serde_json::json!({"note":"demo"}),&access).unwrap_err().code,"database_read_only");
    }
    "#);
    fs::write(src.join("notes.rs"), sql).unwrap();
    main.push_str("\n#[cfg(test)] mod notes;\n");
    fs::write(src.join("main.rs"), main).unwrap();
    let result = Command::new(env!("CARGO"))
        .current_dir(&folder)
        .args(["test", "--locked", "--offline", "--target-dir"])
        // MinGW needs a conventional path, without a Windows verbatim prefix.
        .arg("../parity-deps")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    // This directory was freshly created for the test. Never follow a replacement.
    assert_eq!(folder.canonicalize().unwrap(), target.join(&name));
    assert!(name.starts_with("native-parity-"));
    fs::remove_dir_all(&folder).unwrap();
}
