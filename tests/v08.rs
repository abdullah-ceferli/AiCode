use aicode::{Error, Project};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    process::{Command, Stdio},
};

type Files = BTreeMap<String, String>;
fn sources(files: &[(&str, &str)]) -> Files {
    files
        .iter()
        .map(|(n, s)| (n.to_string(), s.to_string()))
        .collect()
}
fn invoke(args: &[&str], input: &str, success: bool) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aicode"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let result = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), success, "{args:?} => {result}");
    result
}
fn cli(args: &[&str], input: &str, success: bool) -> Value {
    serde_json::from_str(&invoke(args, input, success)).unwrap()
}

#[test]
fn brief_shares_repeated_words_and_signatures_losslessly() {
    let mut files = sources(&[("wrap", "str label int x return cat label text x")]);
    let mut names = vec![];
    for i in 0..6 {
        let name = format!("rate{i}");
        files.insert(
            name.clone(),
            format!("int units return call wrap \"zone # {i}\" mul units {i}"),
        );
        names.push(name);
    }
    let p = Project::compile(&files).unwrap();
    let brief = p.brief(&names).unwrap();
    assert!(brief.len() < p.focus(&names).unwrap().len());
    assert_eq!(
        brief.lines().next().unwrap(),
        "@ int units return call wrap ? mul units ? -> str"
    );
    assert_eq!(brief.matches("wrap str label int x -> str").count(), 1);
    for i in 0..6 {
        assert!(brief.contains(&format!(": rate{i} \"zone # {i}\" {i}\n")));
    }
    names.reverse();
    names.push("rate1".into());
    assert_eq!(brief, p.brief(&names).unwrap());
    assert!(p.brief(&[]).is_err());
    assert!(p.brief(&["unknown".into()]).is_err());
    assert_eq!(
        p.brief(&["rate1".into()]).unwrap().lines().next().unwrap(),
        format!("rate1 {} -> str", files["rate1"])
    );
}

#[test]
fn exact_patch_respects_unicode_comments_literals_and_ambiguity() {
    let src = "\u{feff}str s\r\n# cat s stays\r\nreturn cat s \"cat s # 東京\"\r\n";
    let p = Project::compile(&sources(&[
        ("greet", src),
        ("twice", "int x return add x x"),
        ("gap", "int x return add # keep\n x 1"),
    ]))
    .unwrap();
    let changed = p.patch("greet", "cat s", "cat upper s").unwrap();
    assert_eq!(changed, src.replace("return cat s", "return cat upper s"));
    let changed = p.patch("greet", "\"cat s # 東京\"", "\"猫\"").unwrap();
    assert!(changed.ends_with("return cat s \"猫\"\r\n"));
    for (name, old, code) in [
        ("greet", "東京", "patch_missing"),
        ("greet", "cat s #", "patch"),
        ("twice", "x", "patch_ambiguous"),
        ("twice", "", "patch"),
        ("gap", "add x", "patch_comment"),
    ] {
        assert_eq!(p.patch(name, old, "n").unwrap_err().code, code);
    }
    assert_eq!(p.source("greet").unwrap(), src);
}

#[test]
fn updating_calls_refreshes_the_reverse_index_and_keeps_shared_modules() {
    let mut p = Project::compile(&sources(&[
        ("a", "return 1"),
        ("b", "return 2"),
        ("pick", "return call a"),
        ("main", "return call pick"),
    ]))
    .unwrap();
    let other = p.clone();
    let check = |p: &Project| p.function("main").unwrap().run(&json!({})).unwrap();
    let (count, ()) = p
        .apply(&sources(&[("pick", "return call b")]), |_| Ok(()))
        .unwrap();
    assert_eq!(count, 2);
    assert_eq!(check(&p), 2);
    assert_eq!(check(&other), 1);
    assert!(std::ptr::eq(
        p.function("a").unwrap(),
        other.function("a").unwrap()
    ));
    assert!(!p.context("a").unwrap().contains("called by"));
    assert!(p.context("b").unwrap().contains("called by pick"));
    assert_eq!(
        p.apply(&sources(&[("a", "return 3")]), |_| Ok(()))
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        p.apply(&sources(&[("b", "return 4")]), |_| Ok(()))
            .unwrap()
            .0,
        3
    );
    assert_eq!(check(&p), 4);
    assert_eq!(
        p.apply(&sources(&[("b", "return 4")]), |_| Ok(()))
            .unwrap()
            .0,
        0
    );
}

#[test]
fn candidate_rejection_preserves_arity_program_and_dependency_index() {
    let mut p = Project::compile(&sources(&[
        ("main", "return call twice 2"),
        ("twice", "int n return mul n 2"),
    ]))
    .unwrap();
    let before = p.context("main").unwrap();
    let staged = sources(&[
        ("twice", "int x int y return mul x y"),
        ("main", "return call twice 2 3"),
        ("new_fn", "return 4"),
    ]);
    let err = p
        .apply(&staged, |preview| {
            assert_eq!(preview.function("main")?.run(&json!({}))?, 6);
            Err::<(), _>(Error::new("rejected", "", "test"))
        })
        .unwrap_err();
    assert_eq!(err.code, "rejected");
    assert!(p.function("new_fn").is_err());
    assert_eq!(p.context("main").unwrap(), before);
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 4);
    assert_eq!(
        p.apply(&sources(&[("twice", "int n return call main")]), |_| Ok(()))
            .unwrap_err()
            .code,
        "cycle"
    );
    assert_eq!(p.apply(&staged, |_| Ok(())).unwrap().0, 3);
    assert_eq!(p.function("main").unwrap().run(&json!({})).unwrap(), 6);
}

#[test]
fn sequential_edits_match_clean_compilation() {
    let mut files = sources(&[
        ("main", "return call choose 4"),
        ("choose", "int x return call left x"),
        ("left", "int n return n"),
        ("right", "int n return mul n 2"),
    ]);
    let mut p = Project::compile(&files).unwrap();
    for index in 0..64 {
        let target = if index % 2 == 0 { "left" } else { "right" };
        let update = Files::from([
            ("choose".into(), format!("int x return call {target} x")),
            (target.into(), format!("int n return add n {index}")),
        ]);
        p.apply(&update, |_| Ok(())).unwrap();
        files.extend(update);
        let fresh = Project::compile(&files).unwrap();
        for key in files.keys() {
            assert_eq!(p.context(key).unwrap(), fresh.context(key).unwrap());
        }
        assert_eq!(
            p.function("main").unwrap().run(&json!({})).unwrap(),
            4 + index
        );
    }
}

#[test]
fn repairs_compile_and_preserve_literals_and_layout() {
    let project = Project::default();
    for (src, want) in [
        (
            "# retrun\r\nint price retrun add prcie 1\r\n",
            " # retrun\r\nint price return add price 1\r\n".trim_start(),
        ),
        ("int a int b return ad a b", "int a int b return add a b"),
        (
            "str name retrun cat name \"retrun\"",
            "str name return cat name \"retrun\"",
        ),
        (
            "int n if gt n 0 set x 2 return n",
            "int n if gt n 0 set x 2 end return n",
        ),
        ("int n return add n 2", "int n return add n 2"),
    ] {
        let r = project.repair("main", &sources(&[("main", src)])).unwrap();
        assert_eq!(r.source, want);
        assert_eq!(r.changes.is_empty(), src == want);
    }
    let p = Project::compile(&sources(&[("shipping", "int x return x")])).unwrap();
    let r = p
        .repair("main", &sources(&[("main", "return call shippng 5")]))
        .unwrap();
    assert_eq!(r.source, "return call shipping 5");
}

#[test]
fn repairs_decline_uncertain_and_external_operations() {
    let p = Project::default();
    for src in [
        "int price int pride return prize",
        "return add 2",
        "int x return add x true",
        "str path return raed path",
        "str url return fethc url",
        "str p wirte p \"hi\" return 1",
        "return 1 return 2",
    ] {
        let result = p.repair("main", &sources(&[("main", src)]));
        assert!(result.is_err(), "{src}");
    }
    let err = cli(&["fix", "-"], "int price int pride return prize", false);
    assert_eq!(err["error"]["code"], "repair_ambiguous");
}

#[test]
fn session_checks_patches_repairs_and_rollbacks() {
    let requests = [
        json!({"brief":["shipping"]}),
        json!({"patch":{"shipping":["499","123"]},"run":"shipping","input":{"due":5},"expect":123}),
        json!({"patch":{"shipping":["123","500"]},"run":"shipping","input":{"due":5},"expect":123}),
        json!({"patch":{"shipping":["499","0"]}}),
        json!({"source":"shipping"}),
        json!({"fix":{"shipping":"int due retrun mul due 2"},"run":"shipping","input":{"due":3},"expect":9}),
        json!({"run":"shipping","input":{"due":3}}),
        json!({"fix":{"shipping":"int due retrun mul due 2"},"run":"shipping","input":{"due":3},"expect":6}),
        json!({"source":"shipping"}),
        json!({"patch":{"shipping":["mul","div"]},"body":{"shipping":"return 1"}}),
    ];
    let input = requests
        .iter()
        .map(|v| format!("{v}\n"))
        .collect::<String>();
    let outputs = invoke(&["session", "examples/order"], &input, false);
    let rows = outputs
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        rows[0]["result"],
        invoke(&["brief", "examples/order", "shipping"], "", true)
    );
    assert_eq!(rows[1]["result"], json!({"rebuilt":2,"value":123}));
    assert_eq!(rows[2]["error"]["code"], "mismatch");
    assert_eq!(rows[3]["error"]["code"], "patch_missing");
    assert!(rows[4]["result"].as_str().unwrap().contains("123"));
    assert_eq!(rows[5]["error"]["code"], "mismatch");
    assert_eq!(rows[6]["result"]["value"], 123);
    assert_eq!(rows[7]["result"]["changes"][0]["to"], "return");
    assert_eq!(rows[8]["result"], "int due return mul due 2");
    assert_eq!(rows[9]["error"]["code"], "request");
}

#[test]
fn file_repair_is_a_preview_and_failed_tests_never_write() {
    let root = std::path::Path::new("target").join(format!("fix08-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = root.join("main.ai");
    let file = path.to_str().unwrap();
    let original = "int n retrun add n 1 # keep\r\n";
    fs::write(file, original).unwrap();
    let preview = cli(&["fix", file], "", true);
    assert_eq!(preview["written"], false);
    assert_eq!(preview["source"], original.replace("retrun", "return"));
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    let cases = r#"[{"input":{"n":2},"expect":3}]"#;
    cli(
        &["fix", file, "-", "--write"],
        &cases.replace(":3", ":4"),
        false,
    );
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    let saved = cli(&["fix", file, "-", "--write"], cases, true);
    assert_eq!(saved["written"], true);
    assert_eq!(saved["passed"], 1);
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        preview["source"].as_str().unwrap()
    );
    assert_eq!(cli(&["fix", file, "--write"], "", true)["written"], false);
    fs::remove_file(file).unwrap();
    fs::remove_dir(root).unwrap();
}
