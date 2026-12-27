//! Generate ordinary Rust control flow from the checked program, never raw source fragments.
#[path = "optimize.rs"]
mod optimize;
use crate::engine::{Slot, Ty};
use crate::vm::{Op, Source};
use crate::{Error, Program, Result};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, process::Command};

const PRELUDE: &str = r#"// Generated from checked AICode. Block and register numbers are local to each function.
use crate::common::*;
use crate::document::Extra;
use crate::data::{Collection,Math,eval_float,float,math};
use crate::engine::*;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[inline]
fn step(b: &mut Budget, pc: usize) -> Result<()> {
    if b.steps == 0 {
        return Err(runtime(pc, "step_limit", format!("Execution exceeded {MAX_STEPS} steps.")));
    }
    b.steps -= 1;
    Ok(())
}

"#;

fn reg(slot: Slot) -> String {
    let bank = match slot.ty {
        Ty::Str => "strings",
        t if t.collection() => "lists",
        _ => "r",
    };
    format!("{bank}[{}]", slot.id)
}

fn slot_expr(slot: Slot) -> String {
    format!("Slot {{ id: {}, ty: Ty::{:?} }}", slot.id, slot.ty)
}

fn copy(slot: Slot, pc: usize) -> String {
    let value = format!("s.{}", reg(slot));
    match slot.ty {
        Ty::Str => format!("Arc::clone(&{value})"),
        t if t.collection() => format!("b.copy_list({pc}, &{value})?"),
        _ => value,
    }
}

fn emit_function(out: &mut String, id: usize, program: &Program, all: &[Program]) -> Result<()> {
    let p = program.code();
    if !p.checks.is_empty() {
        let types = serde_json::to_string(&p.types).expect("serializable type declarations");
        writeln!(out,r#"fn types{id}() -> &'static crate::document::contracts::Types {{
    static TYPES: std::sync::OnceLock<crate::document::contracts::Types> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| serde_json::from_str({types:?}).expect("generated type declarations"))
}}"#).unwrap();
    }
    let result_type = match p.ty() {
        Ty::Str => "Arc<str>",
        t if t.collection() => "Collection",
        _ => "i64",
    };
    let texts = p
        .strings
        .iter()
        .map(|s| format!("Arc::from({s:?})"))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(out,"fn init{id}() -> Registers {{\n    Registers {{ r: vec!{:?}, lists: vec![Collection::default(); {}], strings: vec![{texts}] }}\n}}",p.initial,p.lists).unwrap();
    writeln!(
        out,
        "fn f{id}(b: &mut Budget, state: Registers, depth: usize) -> Result<{result_type}> {{"
    )
    .unwrap();
    if !p.locations.is_empty() {
        writeln!(out,"    body{id}(b, state,depth).map_err(|e| locate(e, &{:?}))\n}}\nfn body{id}(b: &mut Budget, state: Registers, depth: usize) -> Result<{result_type}> {{",p.locations).unwrap();
    }
    writeln!(out, "    let mut s = state;").unwrap();
    if p.ops.iter().any(|op| matches!(op, Op::Try(_))) {
        writeln!(out, "    const LOCATIONS: &[&str] = &{:?};", p.locations).unwrap();
    }
    let mut level = 1;
    for (pc, &op) in p.ops.iter().enumerate() {
        if level > 65 {
            return Err(Error::new(
                "native_depth",
                format!("/code/{pc}"),
                "Split functions with more than 64 nested blocks before native export.",
            ));
        }
        let indent = "    ".repeat(level);
        writeln!(out, "{indent}step(b, {pc})?;").unwrap();
        let statement = match op {
            Op::Verified => continue,
            Op::Check(slot, i) => format!(
                "crate::document::contracts::check(types{id}(), {:?}, &s, {}, b, {pc})?;",
                p.checks[i],
                slot_expr(slot)
            ),
            Op::Extra(op, x, a, o) => {
                let arg = o.map_or_else(
                    || "None".to_owned(),
                    |slot| format!("Some({})", slot_expr(slot)),
                );
                format!(
                    "s.extra(Extra::{op:?}, {}, {}, {arg}, b, {pc})?;",
                    slot_expr(x),
                    slot_expr(a)
                )
            }
            Op::Set(dst, src) => format!(
                "s.{} = {};",
                reg(dst),
                copy(
                    Slot {
                        id: src,
                        ty: dst.ty
                    },
                    pc
                )
            ),
            Op::Format(dst, src) => format!(
                "format_text(&mut s.strings, &s.r, b, {pc}, {dst}, {})?;",
                slot_expr(src)
            ),
            Op::Text(op, dst, a, x) => {
                format!(
                    "text(&mut s.strings, &mut s.r, b, {pc}, Text::{op:?}, {dst}, ({a}, {x:?}))?;"
                )
            }
            Op::Binary(op, dst, a, x) => {
                format!("s.r[{dst}] = eval(Binary::{op:?}, s.r[{a}], s.r[{x}], {pc})?;")
            }
            Op::Not(dst, a) => format!("s.r[{dst}] = i64::from(s.r[{a}] == 0);"),
            Op::Float(op, dst, a, x) => format!(
                "s.r[{dst}] = eval_float(Binary::{op:?}, &s.r, {}, {}, {pc})?;",
                slot_expr(a),
                slot_expr(x)
            ),
            Op::Math(op, dst, a) => format!(
                "s.r[{dst}] = math(Math::{op:?}, &s.r, {}, {pc})?;",
                slot_expr(a)
            ),
            Op::List(dst) => format!("s.lists[{}].reset(Ty::{:?});", dst.id, dst.ty),
            Op::Push(i, a) => format!("s.push({i}, {}, b, {pc})?;", slot_expr(a)),
            Op::Put(i, k, a) => format!("s.put({i}, {k}, {}, b, {pc})?;", slot_expr(a)),
            Op::Del(i, k) => format!("s.remove({i}, {k}, b, {pc})?;"),
            Op::Has(dst, i, k) => format!("s.r[{dst}] = s.has({i}, {k}, b, {pc})?;"),
            Op::Entries(dst, i, keys) => {
                format!("s.entries({}, {i}, {keys}, b, {pc})?;", slot_expr(dst))
            }
            Op::Len(dst, i) => format!("s.r[{dst}] = s.lists[{i}].len() as i64;"),
            Op::Get(dst, i, key, default) => {
                let fallback = default
                    .map_or_else(|| "None".to_owned(), |x| format!("Some({})", slot_expr(x)));
                format!(
                    "s.get({}, {i}, {}, {fallback}, b, {pc})?;",
                    slot_expr(dst),
                    slot_expr(key)
                )
            }
            Op::Try(handler) => {
                level += 1;
                format!("let attempt{handler} = (|| -> Result<()> {{")
            }
            Op::Catch(dst, _) => {
                writeln!(out,"{indent}Ok(())\n{0}}})();\n{0}if let Err(error) = attempt{pc} {{\n{indent}s.lists[{dst}] = crate::document::caught(error, LOCATIONS, b, {pc})?;", "    ".repeat(level-1)).unwrap();
                continue;
            }
            Op::Throw(src) => {
                format!(r#"return Err(runtime({pc}, "thrown", s.strings[{src}].as_ref()));"#)
            }
            Op::If(test, _) => {
                level += 1;
                format!("if s.r[{test}] != 0 {{")
            }
            Op::Jump(_) => {
                writeln!(out, "{}}} else {{", "    ".repeat(level - 1)).unwrap();
                continue;
            }
            Op::Next(_) | Op::Nop => {
                level -= 1;
                writeln!(out, "{}}}", "    ".repeat(level)).unwrap();
                continue;
            }
            Op::For(dst, source, _) => {
                let (limit, item) = match source {
                    Source::Count(slot) | Source::FoldCount(slot) => {
                        writeln!(out,r#"{indent}if s.r[{slot}] < 0 {{ return Err(runtime({pc}, "negative_range", "Range count must be nonnegative.")); }}"#).unwrap();
                        (format!("s.r[{slot}]"), format!("s.r[{}] = i{pc}", dst.id))
                    }
                    Source::Json(slot) => (
                        format!("s.lists[{slot}].array_len({pc})?"),
                        format!(
                            "s.json_item({}, {slot}, i{pc} as usize,b,{pc})?",
                            slot_expr(dst)
                        ),
                    ),
                    Source::List(slot) | Source::Fold(slot) => (
                        format!("s.lists[{slot}].len() as i64"),
                        format!("s.load_item({}, {slot}, i{pc} as usize)", slot_expr(dst)),
                    ),
                };
                level += 1;
                format!("for i{pc} in 0..{limit} {{\n{indent}    {item};")
            }
            Op::Break(_) => "break;".to_owned(),
            Op::Assert(test) => format!(
                r#"if s.r[{test}] == 0 {{ return Err(runtime({pc}, "assertion", "Assertion failed.")); }}"#
            ),
            Op::Await(index) => format!(
                "s.{} = task{index}.wait(b, {pc})?;",
                reg(p.calls[index].dst)
            ),
            Op::Spawn(index) | Op::Call(index) => {
                let c = &p.calls[index];
                let target = program.resolve(c);
                let func = target.code();
                let child = all
                    .iter()
                    .position(|x| std::ptr::eq(x.code(), func))
                    .unwrap();
                let cost = func.initial.len() + func.lists + func.strings.len();
                writeln!(out,"{indent}b.charge_call({cost}, {pc}, depth)?;\n{indent}let mut args{pc} = init{child}();").unwrap();
                for &(src, dst) in &c.args {
                    writeln!(out, "{indent}args{pc}.{} = {};", reg(dst), copy(src, pc)).unwrap();
                }
                if matches!(op, Op::Spawn(_)) {
                    format!(
                        "let mut task{index} = Task::start(b, {pc}, move |child| f{child}(child, args{pc}, depth+1))?;"
                    )
                } else {
                    format!("s.{} = f{child}(b, args{pc},depth+1)?;", reg(c.dst))
                }
            }
            Op::Return(slot) => {
                let expr = match slot.ty {
                    Ty::Str => format!("Arc::clone(&s.{})", reg(slot)),
                    t if t.collection() => format!("std::mem::take(&mut s.{})", reg(slot)),
                    _ => format!("s.{}", reg(slot)),
                };
                format!("Ok({expr})")
            }
        };
        writeln!(out, "{indent}{statement}").unwrap();
    }
    debug_assert_eq!(level, 1);
    out.push_str("}\n\n");
    Ok(())
}

/// Emit the Rust module for the entry point and all reachable functions.
pub fn generate(program: &Program) -> Result<String> {
    let funcs = program.reachable();
    let mut source = String::from(PRELUDE);
    for (i, p) in funcs.iter().enumerate() {
        emit_function(&mut source, i, p, &funcs)?;
    }
    let entry = 0;
    let fast = optimize::entry(program.code());
    if let Some(code) = &fast {
        source.push_str(code);
    }
    source.push_str(
        "pub fn run(input: &Value) -> Result<Value> { run_with_files(input,None) }\npub fn run_with_files(input:&Value,root:Option<&std::path::Path>)->Result<Value>{ run_with_access(input,&Access{files:root.map(std::path::Path::to_owned),..Default::default()}) }\npub fn run_with_access(input:&Value,access:&Access)->Result<Value>{\n",
    );
    if fast.is_some() {
        source.push_str("    if let Some(answer) = fast_entry(input) { return Ok(answer); }\n");
    }
    source.push_str("    let mut inputs = BTreeMap::new();\n");
    for (name, slot) in &program.code().inputs {
        writeln!(
            source,
            "    inputs.insert({name:?}.to_owned(), {});",
            slot_expr(*slot)
        )
        .unwrap();
    }
    writeln!(source,"    let (mut budget, state) = prepare(input, &inputs, init{entry}())?;\n    budget.access=access.clone();\n    let answer = f{entry}(&mut budget, state,1)?;\n    budget.io.finish()?;").unwrap();
    let result = match program.code().ty() {
        Ty::Bool => "answer != 0",
        Ty::Float => "float(answer)",
        t if t.collection() => "answer.json()",
        Ty::Str => "answer.as_ref()",
        _ => "answer",
    };
    writeln!(source, "    Ok(Value::from({result}))\n}}").unwrap();
    Ok(source)
}

fn io_error(err: std::io::Error) -> Error {
    Error::new("native_io", "", err.to_string())
}

/// Create a self-contained Cargo project. Existing destinations are never overwritten.
pub fn export(program: &Program, folder: &Path) -> Result<()> {
    let generated = generate(program)?;
    // Keep dependencies and feature flags identical to the interpreter's.
    let manifest = include_str!("../Cargo.toml")
        .split("[profile.release]")
        .next()
        .unwrap()
        .replacen("name = \"aicode\"", "name = \"aicode-native\"", 1)
        + "\n[workspace]\n\n[profile.release]\nstrip = true\n";
    let lock =
        include_str!("../Cargo.lock").replacen("name = \"aicode\"", "name = \"aicode-native\"", 1);
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    fs::create_dir(folder).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            Error::new(
                "destination_exists",
                folder.display().to_string(),
                "Choose a new directory. No files were replaced.",
            )
        } else {
            io_error(err)
        }
    })?;
    let src = folder.join("src");
    fs::create_dir(&src).map_err(io_error)?;
    fs::write(folder.join("Cargo.toml"), manifest).map_err(io_error)?;
    fs::write(folder.join("Cargo.lock"), lock).map_err(io_error)?;
    for (name, text) in [
        ("main.rs", include_str!("native_main.rs.in")),
        ("json_input.rs", include_str!("json_input.rs")),
        ("database.rs", include_str!("database.rs")),
        ("network.rs", include_str!("network.rs")),
        ("document.rs", include_str!("document.rs")),
        ("contracts.rs", include_str!("contracts.rs")),
        ("files.rs", include_str!("files.rs")),
        ("data.rs", include_str!("data.rs")),
        ("engine.rs", include_str!("engine.rs")),
        ("tasks.rs", include_str!("tasks.rs")),
        ("common.rs", include_str!("common.rs")),
        ("generated.rs", generated.as_str()),
    ] {
        fs::write(src.join(name), text).map_err(io_error)?;
    }
    Ok(())
}

/// Build with the user's Cargo installation. Never run the generated program here.
pub fn build(program: &Program, folder: &Path) -> Result<PathBuf> {
    export(program, folder)?;
    let dir = folder.canonicalize().map_err(io_error)?;
    let mut command = Command::new("cargo");
    #[cfg(windows)]
    if let Some(home) = env::var_os("USERPROFILE").map(PathBuf::from) {
        let bin = env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cargo"))
            .join("bin");
        let rustup = env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".rustup"));
        if bin.join("cargo.exe").is_file() {
            command = Command::new(bin.join("cargo.exe"));
            let mut path = vec![bin];
            path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
            if let Ok(paths) = env::join_paths(path) {
                command.env("PATH", paths);
            }
            let gnu = "stable-x86_64-pc-windows-gnu";
            if env::var_os("RUSTUP_TOOLCHAIN").is_none()
                && rustup.join("toolchains").join(gnu).is_dir()
            {
                command.arg(format!("+{gnu}"));
            }
        }
    }
    let status = command
        .current_dir(&dir)
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "--target-dir",
            "target",
        ])
        .status()
        .map_err(|err| {
            Error::new(
                "cargo",
                folder.display().to_string(),
                format!("Could not start Cargo. {err}. Rust source was exported."),
            )
        })?;
    if !status.success() {
        return Err(Error::new(
            "native_build",
            folder.display().to_string(),
            "Cargo failed. See its diagnostics. The exported Rust project is available for rebuilding.",
        ));
    }
    let program_name = format!("program{}", env::consts::EXE_SUFFIX);
    let executable = dir
        .join("target/release")
        .join(format!("aicode-native{}", env::consts::EXE_SUFFIX));
    fs::copy(executable, dir.join(&program_name)).map_err(io_error)?;
    Ok(folder.join(program_name))
}
