#[path = "support/packages.rs"]
mod support;
use serde_json::{Value, json};
use std::fs;
use support::Sandbox;

fn start() -> Sandbox {
    let s = Sandbox::new();
    s.write("lib/cost.ai", "int n return mul n 2");
    s.ok(&["init", "lib"]);
    s.ok(&["init", "app"]);
    s.write("app/main.ai", "return call shop.cost 5");
    s
}
fn publish(s: &Sandbox, v: &str, factor: i64) -> Value {
    s.write("lib/cost.ai", &format!("int n return mul n {factor}"));
    s.ok(&["version", "lib", v]);
    s.ok(&["--registry", "store", "publish", "lib", "shop"])
}
#[test]
fn immutable_releases_and_numeric_selection() {
    let s = start();
    s.write("lib/private.txt", "not a package file");
    let record = publish(&s, "1.2.0", 2);
    assert_eq!(record["files"], json!(["cost"]));
    let original = s.read("store/shop/1.2.0.json");
    assert!(!original.contains("private.txt"));
    s.write("lib/cost.ai", "return 99");
    s.error(
        &["--registry", "store", "publish", "lib", "shop"],
        "version_exists",
    );
    assert_eq!(s.read("store/shop/1.2.0.json"), original);
    publish(&s, "1.10.0", 3);
    publish(&s, "2.0.0", 4);
    let result = s.ok(&["--registry", "store", "search", "sh"]);
    assert_eq!(
        result["packages"]["shop"],
        json!(["2.0.0", "1.10.0", "1.2.0"])
    );
    s.ok(&[
        "--registry",
        "store",
        "add",
        "app",
        "reg:shop@^1.1.0",
        "exact=reg:shop@1.2.0",
        "newest=reg:shop",
    ]);
    let lock = s.json("app/aicode.lock");
    assert_eq!(lock["dependencies"]["shop"]["version"], "1.10.0");
    assert_eq!(lock["dependencies"]["exact"]["version"], "1.2.0");
    assert_eq!(lock["dependencies"]["newest"]["version"], "2.0.0");
    assert_eq!(s.ok(&["--locked", "run", "app"])["result"], 15);
}
#[test]
fn auto_install_respects_lock_and_only_update_advances() {
    let s = start();
    publish(&s, "1.0.0", 2);
    s.ok(&["--registry", "store", "add", "app", "reg:shop@^1.0.0"]);
    let lock = s.read("app/aicode.lock");
    publish(&s, "1.1.0", 4);
    publish(&s, "2.0.0", 7);
    fs::rename(s.0.join("app/aicode-packages"), s.0.join("old")).unwrap();
    s.error(&["run", "app"], "package_missing");
    assert_eq!(
        s.ok(&["--registry", "store", "--locked", "run", "app/main.ai"])["result"],
        10
    );
    assert_eq!(lock, s.read("app/aicode.lock"));
    s.ok(&["env", "app", "dev"]);
    s.ok(&[
        "--registry",
        "store",
        "--env",
        "dev",
        "update",
        "app",
        "shop",
    ]);
    assert_eq!(
        s.ok(&["--env", "dev", "--locked", "run", "app"])["result"],
        20
    );
    assert_eq!(s.ok(&["--locked", "run", "app"])["result"], 10);
    assert_eq!(s.read("app/aicode.lock"), lock);
    fs::rename(s.0.join("store"), s.0.join("offline")).unwrap();
    assert_eq!(
        s.ok(&["--registry", "store", "--locked", "run", "app"])["result"],
        10
    );
}
#[test]
fn changed_registry_content_and_cache_fail_closed() {
    let s = start();
    let meta = publish(&s, "1.0.0", 2);
    s.ok(&["--registry", "store", "add", "app", "reg:shop"]);
    let file = format!(
        "app/aicode-packages/{}.json",
        meta["sha256"].as_str().unwrap()
    );
    let original = s.read(&file);
    s.write(&file, &original.replace("mul n 2", "mul n 9"));
    s.error(&["--registry", "store", "run", "app"], "package_changed");
    s.ok(&["--registry", "store", "install", "app"]);
    assert_eq!(s.read(&file), original);
    fs::remove_file(s.0.join(&file)).unwrap();
    let release = s.read("store/shop/1.0.0.json");
    s.write(
        "store/shop/1.0.0.json",
        &release.replace("mul n 2", "mul n 3"),
    );
    s.error(
        &["--registry", "store", "install", "app"],
        "package_changed",
    );
    assert!(!s.0.join(&file).exists());
    s.ok(&["--registry", "other", "publish", "lib", "shop"]);
    s.write("lib/cost.ai", "int n return mul n 5");
    s.ok(&["--registry", "third", "publish", "lib", "shop"]);
    s.error(
        &["--registry", "third", "--locked", "run", "app"],
        "package_changed",
    );
    assert!(!s.0.join(&file).exists());
    s.ok(&["--registry", "other", "--locked", "install", "app"]);
    assert_eq!(s.ok(&["run", "app"])["result"], 10);
}
#[test]
fn bundled_dependencies_work_without_original_project_or_registry() {
    let s = start();
    s.ok(&["add", "lib", "std:math"]);
    s.write("lib/cost.ai", "int n return call math.gcd 15 n");
    let published = s.ok(&["--registry", "store", "publish", "lib", "shop"]);
    assert_eq!(published["libraries"], json!(["math"]));
    fs::rename(s.0.join("lib"), s.0.join("gone")).unwrap();
    s.ok(&["--registry", "store", "add", "app", "reg:shop"]);
    fs::rename(s.0.join("store"), s.0.join("offline")).unwrap();
    assert_eq!(s.ok(&["--locked", "run", "app"])["result"], 5);
    s.ok(&["--locked", "export", "app", "native"]);
    assert!(s.read("native/src/generated.rs").contains("math.gcd"));
    assert_eq!(
        s.json("app/aicode.lock")["libraries"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn caret_zero_versions_are_conservative() {
    let s = start();
    for (v, factor) in [
        ("0.0.1", 1),
        ("0.0.2", 2),
        ("0.2.0", 3),
        ("0.2.5", 4),
        ("0.3.0", 5),
    ] {
        publish(&s, v, factor);
    }
    s.ok(&[
        "--registry",
        "store",
        "add",
        "app",
        "reg:shop@^0.2.0",
        "early=reg:shop@^0.0.1",
    ]);
    let m = s.json("app/aicode.lock");
    assert_eq!(m["dependencies"]["shop"]["version"], "0.2.5");
    assert_eq!(m["dependencies"]["early"]["version"], "0.0.1");
}
#[test]
fn invalid_sources_and_unavailable_versions_leave_pins_unchanged() {
    let s = start();
    s.error(&["publish", "lib", "shop"], "registry");
    s.error(&["version", "lib", "1.0"], "package");
    for bad in ["../evil", "con", "BadName", "temp/test", "pkg@2"] {
        s.error(&["--registry", "store", "publish", "lib", bad], "registry");
    }
    assert!(!s.0.join("store").exists());
    publish(&s, "1.0.0", 2);
    let before = s.read("app/aicode.lock");
    for bad in [
        "bad=reg:../escape",
        "bad=reg:shop@^1",
        "bad=reg:shop@latest@2",
        "bad=reg:shop@",
    ] {
        s.error(&["--registry", "store", "add", "app", bad], "registry");
    }
    s.error(
        &["--registry", "store", "add", "app", "reg:shop@9.0.0"],
        "version_missing",
    );
    assert_eq!(s.read("app/aicode.lock"), before);
    s.write("lib/cost.ai", "return missing");
    s.error(
        &["--registry", "store", "publish", "lib", "other"],
        "undefined",
    );
    assert!(!s.0.join("store/other").exists());
}
#[test]
fn published_async_generic_across_a_package_boundary() {
    let s = start();
    s.write("lib/cost.ai", "async fn identity<T> T x -> T return x end");
    s.write("lib/unit.ai", "return 1");
    s.ok(&["--registry", "store", "publish", "lib", "shop"]);
    s.ok(&["--registry", "store", "add", "app", "reg:shop"]);
    s.write(
        "app/main.ai",
        "fn main spawn a call shop.identity<int> 7 return await a end",
    );
    assert_eq!(s.ok(&["--locked", "run", "app"])["result"], 7);
}
