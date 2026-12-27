#![forbid(unsafe_code)]

mod packages;
mod server;
mod suite;
use suite::Suite;

use aicode::{
    Access, Error, GUIDE, JSON_GUIDE, MAX_BYTES, MAX_MODULES, Program, Project, Result, parse_json,
    schema,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const HELP: &str = "AICode | Rust compiler and runtime
  aicode info                     Show protocol version, types and runtime limits
  aicode selftest                 Check this binary with built-in examples offline
  aicode describe SOURCE          Show named inputs, output type and possible I/O
  aicode guide [data|files|net|sql|pkg|env|registry|web|project|types|classes|traits|errors|async|edit|all|json]   Print a short model prompt
  aicode std [PREFIX]             Show built-in library signatures
  aicode init DIR                 Create aicode.json and scaffold new directories
  aicode env DIR [NAME]           Inspect the project or copy its pins into a new environment
  aicode lock DIR                 Write aicode.lock from verified installed dependencies
  aicode add DIR SPEC...          Pin std:NAME, ALIAS=DIR or [ALIAS=]reg:NAME[@VERSION]
  aicode version DIR X.Y.Z        Set the project package version
  aicode publish DIR NAME         Publish a checked immutable release to --registry DIR
  aicode search [PREFIX]          List names and versions in --registry DIR
  aicode list DIR                 Inspect versions and SHA-256 pins
  aicode install DIR              Restore missing or damaged pinned snapshots
  aicode update DIR [ALIAS...]    Explicitly refresh selected pins or all of them
  aicode remove DIR ALIAS...      Unlink dependencies, keeping source files
  aicode routes DIR               Validate routes.json and list checked routes
  aicode request DIR METHOD TARGET [BODY]  Dispatch a JSON request without a socket
  aicode serve DIR [PORT]         Serve a JSON API on 127.0.0.1 (default 8080, 0 picks a port)
  aicode schema                   Print the JSON source schema
  aicode api DIR [PREFIX]         List matching function signatures
  aicode focus DIR NAME...        Pack selected bodies and shared signatures
  aicode brief DIR NAME...        Share repeated source words across functions
  aicode fix FILE [CASES] [--write]  Preview or apply a checked compact-source repair
  aicode session DIR [--test|CASES]  Check every in-memory edit against an optional suite
  aicode context DIR NAME         Pack one function with its direct dependencies
  aicode pack FILE                Strip comments and layout from compact source
  aicode check SOURCE             Compile and check types
  aicode audit SOURCE             List reachable I/O operations without executing code
  aicode export SOURCE NEW_DIR    Generate an independent Rust project
  aicode build SOURCE NEW_DIR     Export and compile a native executable offline
  aicode run SOURCE [INPUT]       Run once, default input {}
  aicode test SOURCE [CASES]      Use cases.json or FILE.cases.json if omitted
  aicode batch SOURCE             Process JSON lines on stdin
  aicode bench SOURCE [INPUT]     Measure repeated calls after compilation

Use --registry DIR before the command to select a local package registry.
Use --env NAME before the command to select a project environment.
Use --locked to require a matching aicode.lock and forbid package edits.
For a temporary library use --lib NAME=DIR or --lib NAME=std:math before the command.
For run, batch, test, request or serve, grant access before the command:
  --fs-read DIR      Read files only
  --fs DIR           Read and write data files
  --net ORIGIN       HTTP(S) origin or tcp://IP:PORT / udp://IP:PORT (repeatable)
  --https-ca FILE    Use a specific PEM root for private HTTPS services
  --db-read FILE     Query an existing SQLite file without allowing writes
  --db FILE          SQLite file or :memory:
  --mysql ENV_NAME   MySQL settings from a JSON environment variable (instead of --db)
SOURCE is a .ai file, a JSON program, a directory with main.ai, or - for stdin.
Use DIR::NAME or FILE.ai::NAME for a specific function. A grouped file runs fn main.
INPUT is a JSON object, @file, or - for stdin. CASES is a file or - for stdin.";

fn io_error(error: io::Error) -> Error {
    Error::new("io", "", error.to_string())
}

fn read(mut reader: impl Read) -> Result<String> {
    let mut text = String::new();
    reader
        .by_ref()
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(io_error)?;
    if text.len() > MAX_BYTES {
        return Err(Error::new(
            "size_limit",
            "",
            format!("File exceeds {MAX_BYTES} bytes."),
        ));
    }
    Ok(text)
}

fn source(path: &str) -> Result<String> {
    if path == "-" {
        read(io::stdin().lock())
    } else {
        read(File::open(path).map_err(|e| Error::new("io", path, e.to_string()))?)
    }
}

fn collect_files(path: &str, files: &mut BTreeMap<String, String>) -> Result<()> {
    let mut bytes = files.values().map(String::len).sum::<usize>();
    for entry in fs::read_dir(path).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let file = entry.path();
        if file.extension().is_none_or(|x| x != "ai")
            || !entry.file_type().map_err(io_error)?.is_file()
        {
            continue;
        }
        if files.len() == MAX_MODULES {
            return Err(Error::new("module_count", path, "Too many functions."));
        }
        let name = file
            .file_stem()
            .and_then(|x| x.to_str())
            .ok_or_else(|| Error::new("module_name", path, "Expected a valid function name."))?;
        let text = read(File::open(&file).map_err(io_error)?)?;
        bytes += text.len();
        if bytes > MAX_BYTES {
            return Err(Error::new("size_limit", path, "Project exceeds 1 MiB."));
        }
        let name = name.to_owned();
        if files.insert(name.clone(), text).is_some() {
            return Err(Error::new("duplicate", name, "Repeated function."));
        }
    }
    Ok(())
}

// A file inside a managed project selects that function, just like DIR::NAME.
fn entry(path: &str) -> Result<Option<(&str, &str)>> {
    if let Some(pair) = path.rsplit_once("::") {
        return Ok(Some(pair));
    }
    let file = Path::new(path);
    if path == "-"
        || file.is_dir()
        || file.extension().is_none_or(|ext| ext != "ai")
        || !file
            .with_file_name(packages::MANIFEST)
            .try_exists()
            .map_err(io_error)?
    {
        return Ok(None);
    }
    let dir = file
        .parent()
        .and_then(Path::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::new("module_name", path, "Expected a function name."))?;
    Ok(Some((dir, name)))
}

// A grouped file in a managed project may have a different entry point
// from its filename. Never silently run another file's function.
fn file_entry<'a>(project: &'a Project, stem: &'a str) -> Result<&'a Program> {
    let names = project.file_functions(&format!("{stem}.ai"));
    if names.is_empty() || names.contains(&stem) {
        return project.function(stem);
    }
    if names.contains(&"main") {
        return project.function("main");
    }
    if let [name] = names.as_slice() {
        return project.function(name);
    }
    Err(Error::new(
        "function",
        stem,
        "Select a function using DIR::NAME.",
    ))
}

fn project(path: &str, libs: &packages::Options) -> Result<Project> {
    Project::compile(&project_sources(path, libs)?)
}

// Standalone legacy functions implicitly use "main". Preserve the filename
// for grouped sources so call sites and diagnostics point into the real file.
fn grouped_stem<'a>(path: &'a str, text: &str) -> Option<&'a str> {
    let file = Path::new(path);
    if file.extension()? != "ai" || !aicode::has_function_blocks(text) {
        return None;
    }
    file.file_stem()?.to_str().filter(|s| !s.contains('.'))
}

fn project_sources(path: &str, libs: &packages::Options) -> Result<packages::Sources> {
    let mut files = BTreeMap::new();
    if Path::new(path).is_dir() {
        collect_files(path, &mut files)?;
        if files.keys().any(|k| k.contains('.')) {
            return Err(Error::new(
                "module_name",
                path,
                "Use --lib NAME=DIR for qualified names.",
            ));
        }
    } else {
        let text = source(path)?;
        let key = grouped_stem(path, &text).unwrap_or("main");
        files.insert(key.to_owned(), text);
    }
    let file = Path::new(path);
    let root = if file.is_dir() {
        Some(file)
    } else if file.extension().is_some_and(|v| v == "ai") {
        file.parent()
    } else {
        None
    };
    packages::with_libraries(root, files, libs)
}

fn input(arg: Option<&String>) -> Result<Value> {
    match arg.map(String::as_str) {
        None => Ok(json!({})),
        Some("-") => parse_json(&source("-")?),
        Some(s) if s.starts_with('@') => parse_json(&source(&s[1..])?),
        Some(s) => parse_json(s),
    }
}

fn report(out: &mut impl Write, value: Value) -> Result<()> {
    writeln!(out, "{value}").map_err(io_error)
}

fn result(value: Result<Value>) -> Value {
    match value {
        Ok(v) => json!({"ok":true, "result":v}),
        Err(e) => json!({"ok":false, "error":e.to_json()}),
    }
}

fn lines(out: &mut impl Write, mut handle: impl FnMut(&str) -> Result<Value>) -> Result<bool> {
    let mut stdin = io::stdin().lock();
    let mut buf = Vec::new();
    let mut success = true;
    loop {
        buf.clear();
        let n = stdin
            .by_ref()
            .take(MAX_BYTES as u64 + 2)
            .read_until(b'\n', &mut buf)
            .map_err(io_error)?;
        if n == 0 {
            break;
        }
        if buf.ends_with(b"\n") {
            buf.pop();
            if buf.ends_with(b"\r") {
                buf.pop();
            }
        } else if n > MAX_BYTES {
            stdin.skip_until(b'\n').map_err(io_error)?;
        }
        let answer = std::str::from_utf8(&buf)
            .map_err(|_| Error::new("encoding", "", "Expected UTF-8."))
            .and_then(&mut handle);
        success &= answer.is_ok();
        report(out, result(answer))?;
        out.flush().map_err(io_error)?;
    }
    Ok(success)
}

fn session_request(
    project: &mut Project,
    request: &str,
    target: &str,
    suite: Option<&Suite>,
) -> Result<Value> {
    let data = parse_json(request)?;
    let invalid = || {
        Error::new(
            "request",
            "",
            "Use api, focus, brief, source, audit, describe, test, run or one edit type (edit, body, patch, fix). Only run takes input or expect.",
        )
    };
    let fields = data.as_object().ok_or_else(invalid)?;
    if fields.len() == 1 {
        if data.get("test") == Some(&Value::Bool(true)) {
            let suite = suite.ok_or_else(|| {
                Error::new(
                    "cases",
                    "",
                    "Start session DIR with --test or a cases file.",
                )
            })?;
            return Ok(json!({"passed":suite.check(project.function(target)?)?}));
        }
        if let Some(name) = data.get("describe").and_then(Value::as_str) {
            return Ok(project.function(name)?.describe());
        }
        if let Some(name) = data.get("audit").and_then(Value::as_str) {
            return Ok(project.function(name)?.audit());
        }
        if let Some(prefix) = data.get("api").and_then(Value::as_str) {
            return Ok(Value::from(project.api(prefix)));
        }
        if let Some(name) = data.get("source").and_then(Value::as_str) {
            return Ok(Value::from(project.source(name)?));
        }
        for key in ["focus", "brief"] {
            if let Some(values) = data.get(key).and_then(Value::as_array) {
                let names = values
                    .iter()
                    .map(|v| v.as_str().map(String::from).ok_or_else(invalid))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(Value::from(if key == "focus" {
                    project.focus(&names)?
                } else {
                    project.brief(&names)?
                }));
            }
        }
    }
    let mut kinds = fields
        .keys()
        .filter(|k| matches!(k.as_str(), "edit" | "body" | "patch" | "fix"));
    let kind = kinds.next().map(String::as_str);
    let run = data
        .get("run")
        .map(|v| v.as_str().ok_or_else(invalid))
        .transpose()?;
    if kinds.next().is_some()
        || (run.is_none() && (kind.is_none() || fields.len() != 1))
        || fields
            .keys()
            .any(|k| Some(k.as_str()) != kind && !matches!(k.as_str(), "run" | "expect" | "input"))
    {
        return Err(invalid());
    }
    let mut response = json!({});
    let mut edits = BTreeMap::new();
    if let Some(kind) = kind {
        let requests = data[kind]
            .as_object()
            .filter(|o| !o.is_empty())
            .ok_or_else(invalid)?;
        for (name, v) in requests {
            let source = if kind == "patch" {
                let pair = v.as_array().filter(|a| a.len() == 2).ok_or_else(invalid)?;
                project.patch(
                    name,
                    pair[0].as_str().ok_or_else(invalid)?,
                    pair[1].as_str().ok_or_else(invalid)?,
                )?
            } else {
                v.as_str().ok_or_else(invalid)?.to_owned()
            };
            edits.insert(name.clone(), source);
        }
        match kind {
            "body" => edits = project.expand_bodies(&edits)?,
            "fix" => {
                if requests.len() != 1 {
                    return Err(invalid());
                }
                let name = requests.keys().next().unwrap();
                let repaired = project.repair(name, &edits)?;
                response["changes"] = Value::Array(repaired.changes);
                edits.insert(name.clone(), repaired.source);
            }
            _ => {}
        }
    }
    let (rebuilt, ()) = project.apply(&edits, |view| {
        if let Some(name) = run {
            let value = view
                .function(name)?
                .run(data.get("input").unwrap_or(&json!({})))?;
            if let Some(want) = data.get("expect")
                && *want != value
            {
                return Err(Error::new(
                    "mismatch",
                    name,
                    format!("Expected {want}, got {value}."),
                ));
            }
            response["value"] = value;
        }
        // Test the entire staged change (including rebuilt callers) before commit.
        if kind.is_some()
            && let Some(suite) = suite
        {
            response["passed"] = json!(suite.check(view.function(target)?)?);
        }
        Ok(())
    })?;
    if kind.is_some() {
        response["rebuilt"] = json!(rebuilt);
    }
    Ok(response)
}

// A fix is a preview unless --write names an existing regular .ai file.
// Checks always run with default (no external access) permissions.
fn fix(out: &mut impl Write, args: &[String], libs: &packages::Options) -> Result<bool> {
    let write = args.last().is_some_and(|arg| arg == "--write");
    let args = &args[..args.len() - usize::from(write)];
    let usage = || {
        Error::new(
            "usage",
            "",
            "Use fix FILE [CASES] [--write] or fix - for stdin.",
        )
    };
    if !(1..=2).contains(&args.len()) {
        return Err(usage());
    }
    let path = &args[0];
    if path.contains("::")
        || Path::new(path).is_dir()
        || (path == "-" && (write || args.get(1).is_some_and(|a| a == "-")))
        || (path != "-" && Path::new(path).extension().is_none_or(|e| e != "ai"))
    {
        return Err(usage());
    }
    let (location, name) = entry(path)?.unwrap_or((path, "main"));
    let mut files = project_sources(location, libs)?;
    let name = if location == path && !files.contains_key(name) {
        Path::new(path)
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or_else(usage)?
    } else {
        name
    };
    let repaired = Project::default().repair(name, &files)?;
    let original = files
        .insert(name.to_owned(), repaired.source.clone())
        .ok_or_else(usage)?;
    let mut result =
        json!({"ok":true,"changes":repaired.changes,"source":repaired.source,"written":false});
    if let Some(cases) = args.get(1) {
        let project = Project::compile(&files)?;
        let verdict = Suite::load(cases)?.verdict(file_entry(&project, name)?, &Access::default());
        if verdict["ok"] != true {
            report(out, verdict)?;
            return Ok(false);
        }
        result["passed"] = verdict["passed"].clone();
    }
    if write && !repaired.changes.is_empty() {
        let file = Path::new(path);
        let meta = fs::symlink_metadata(file).map_err(io_error)?;
        if !meta.is_file() || meta.permissions().readonly() || source(path)? != original {
            return Err(Error::new(
                "fix_write",
                path,
                "Expected an unchanged writable regular file.",
            ));
        }
        let temp = file.with_extension(format!("ai.{}.tmp", std::process::id()));
        let mut tmp = File::create_new(&temp).map_err(io_error)?;
        let saved = tmp
            .set_permissions(meta.permissions())
            .and_then(|_| tmp.write_all(repaired.source.as_bytes()))
            .and_then(|_| tmp.sync_all());
        drop(tmp);
        if let Err(e) = saved.and_then(|_| fs::rename(&temp, file)) {
            let _ = fs::remove_file(temp);
            return Err(io_error(e));
        }
        result["written"] = json!(true);
    }
    report(out, result)?;
    Ok(true)
}

fn bench(program: &Program, input: &Value, out: &mut impl Write) -> Result<()> {
    let value = program.run(input)?;
    let start = Instant::now();
    let mut runs = 0u64;
    loop {
        for _ in 0..16 {
            std::hint::black_box(program.run(std::hint::black_box(input))?);
        }
        runs += 16;
        if start.elapsed() >= Duration::from_millis(300) {
            break;
        }
    }
    let ns = start.elapsed().as_nanos() as u64;
    report(
        out,
        json!({"ok":true,"runs":runs, "ns_per_run":ns/runs, "result":value}),
    )
}

fn cli(out: &mut impl Write) -> Result<bool> {
    let all = std::env::args().skip(1).collect::<Vec<_>>();
    let mut args = all.as_slice();
    let mut libs = packages::Options::default();
    let mut access = Access::default();
    while let Some(flag) = args.first() {
        if flag == "--locked" && !libs.locked {
            libs.locked = true;
            args = &args[1..];
            continue;
        }
        let [flag, arg, rest @ ..] = args else { break };
        match flag.as_str() {
            "--registry" if libs.registry.is_none() && !arg.is_empty() => {
                libs.registry = Some(arg.into())
            }
            "--env" if libs.environment.is_none() => libs.environment = Some(arg.clone()),
            "--lib" => {
                let invalid = || Error::new("library", flag, "Use a unique --lib NAME=DIR.");
                let (name, dir) = arg.split_once('=').ok_or_else(invalid)?;
                if name.is_empty()
                    || name.contains('.')
                    || dir.is_empty()
                    || libs.extra.insert(name.to_owned(), dir.to_owned()).is_some()
                {
                    return Err(invalid());
                }
            }
            _ if access.option(flag, arg)? => {}
            _ => break,
        }
        args = rest;
    }
    let cmd = args.first().map_or("help", String::as_str);
    let path = args.get(1).map_or("", String::as_str);
    let usage = || Error::new("usage", "", "Run aicode help for command syntax.");
    if libs.locked
        && (!libs.extra.is_empty()
            || matches!(
                cmd,
                "init" | "add" | "update" | "remove" | "lock" | "version"
            )
            || (cmd == "env" && args.len() > 2))
    {
        return Err(Error::new(
            "locked",
            cmd,
            "Locked mode disallows temporary libraries and dependency changes.",
        ));
    }
    if !access.is_empty() && !matches!(cmd, "run" | "batch" | "test" | "request" | "serve") {
        return Err(usage());
    }
    match (cmd, args.len()) {
        ("--help" | "help" | "-h", 0 | 1) => writeln!(out, "{HELP}").map_err(io_error)?,
        ("--version" | "-V", 1) => {
            writeln!(out, "AICode {}", env!("CARGO_PKG_VERSION")).map_err(io_error)?
        }
        ("guide", 1) => writeln!(out, "{GUIDE}").map_err(io_error)?,
        ("guide", 2)
            if matches!(
                path,
                "data"
                    | "files"
                    | "net"
                    | "sql"
                    | "pkg"
                    | "env"
                    | "registry"
                    | "web"
                    | "project"
                    | "types"
                    | "classes"
                    | "traits"
                    | "errors"
                    | "async"
                    | "edit"
                    | "all"
            ) =>
        {
            for (topic, guide) in [
                ("core", GUIDE),
                ("data", include_str!("../prompts/data.md")),
                ("files", include_str!("../prompts/files.md")),
                ("net", include_str!("../prompts/net.md")),
                ("sql", include_str!("../prompts/sql.md")),
                ("pkg", include_str!("../prompts/pkg.md")),
                ("env", include_str!("../prompts/env.md")),
                ("registry", include_str!("../prompts/registry.md")),
                ("web", include_str!("../prompts/web.md")),
                ("edit", include_str!("../prompts/edit.md")),
                ("project", include_str!("../prompts/project.md")),
                ("types", include_str!("../prompts/types.md")),
                ("classes", include_str!("../prompts/classes.md")),
                ("traits", include_str!("../prompts/traits.md")),
                ("errors", include_str!("../prompts/errors.md")),
                ("async", include_str!("../prompts/async.md")),
            ] {
                if path == topic || path == "all" {
                    writeln!(out, "{}", guide.trim()).map_err(io_error)?;
                }
            }
        }
        ("guide", 2) if path == "json" => writeln!(out, "{JSON_GUIDE}").map_err(io_error)?,
        ("std", 1 | 2) => write!(out, "{}", packages::index(path)?).map_err(io_error)?,
        ("search", 1 | 2) if libs.extra.is_empty() && libs.environment.is_none() => {
            report(out, packages::registry::search(&libs, path)?)?;
        }
        (
            "init" | "add" | "list" | "install" | "update" | "remove" | "lock" | "env" | "publish"
            | "version",
            2..,
        ) if libs.extra.is_empty() => {
            report(out, packages::command(cmd, path, &args[2..], &libs)?)?;
        }
        ("routes", 2) | ("serve", 2 | 3) | ("request", 4 | 5) => {
            let config = read(File::open(Path::new(path).join("routes.json")).map_err(io_error)?)?;
            let app = aicode::web::App::compile(&project(path, &libs)?, &config)?;
            match cmd {
                "routes" => report(out, result(Ok(app.routes())))?,
                "request" => {
                    let body = args.get(4).map(|v| input(Some(v))).transpose()?;
                    let reply =
                        app.dispatch(&args[2], &args[3], &BTreeMap::new(), body, &access)?;
                    report(out, result(Ok(json!(reply))))?;
                }
                _ => {
                    let port = args
                        .get(2)
                        .map_or(Ok(8080), |s| s.parse::<u16>().map_err(|_| usage()))?;
                    server::serve(app, port, access, out)?;
                }
            }
        }
        ("info", 1) => report(out, result(Ok(aicode::info())))?,
        ("selftest", 1) => report(out, suite::selftest()?)?,
        ("schema", 1) => report(out, schema())?,
        ("api", 2 | 3) => write!(
            out,
            "{}",
            project(path, &libs)?.api(args.get(2).map_or("", String::as_str))
        )
        .map_err(io_error)?,
        ("fix", 2..=4) => return fix(out, &args[1..], &libs),
        ("brief", 3..) => {
            write!(out, "{}", project(path, &libs)?.brief(&args[2..])?).map_err(io_error)?
        }
        ("focus", 3..) => {
            write!(out, "{}", project(path, &libs)?.focus(&args[2..])?).map_err(io_error)?
        }
        ("session", 2 | 3) => {
            let (dir, target) = path.rsplit_once("::").unwrap_or((path, "main"));
            if dir == "-" || args.get(2).is_some_and(|s| s == "-") {
                return Err(Error::new(
                    "stdin",
                    "",
                    "Session requests need stdin. Use files for source and cases.",
                ));
            }
            let mut workspace = project(dir, &libs)?;
            let suite = match args.get(2).map(String::as_str) {
                None => None,
                Some("--test") => Some(Suite::load(&suite::discover(path)?)?),
                Some(file) => Some(Suite::load(file)?),
            };
            if suite.is_some() {
                workspace.function(target)?;
            }
            return lines(out, |line| {
                session_request(&mut workspace, line, target, suite.as_ref())
            });
        }
        ("context", 3) => {
            write!(out, "{}", project(path, &libs)?.context(&args[2])?).map_err(io_error)?
        }
        ("pack", 2) => {
            let text = source(path)?;
            if text
                .trim_start_matches('\u{feff}')
                .trim_start()
                .starts_with(['{', '['])
            {
                return Err(Error::new(
                    "format",
                    path,
                    "Pack accepts compact .ai source only.",
                ));
            }
            writeln!(out, "{}", aicode::pack(&text)).map_err(io_error)?;
        }
        ("run" | "bench" | "test", 2 | 3)
        | ("check" | "describe" | "audit" | "batch", 2)
        | ("export" | "build", 3) => {
            if path == "-"
                && (cmd == "batch" || args.get(2).is_some_and(|arg| arg == "-" || arg == "@-"))
            {
                return Err(Error::new("stdin", "", "Only one argument can use stdin."));
            }
            let functions;
            let single;
            let program = if let Some((dir, name)) = entry(path)? {
                functions = project(dir, &libs)?;
                if path.contains("::") {
                    functions.function(name)?
                } else {
                    file_entry(&functions, name)?
                }
            } else if !libs.extra.is_empty()
                || libs.environment.is_some()
                || libs.locked
                || Path::new(path).is_dir()
            {
                functions = project(path, &libs)?;
                functions.function("main")?
            } else {
                let text = source(path)?;
                if let Some(stem) = grouped_stem(path, &text) {
                    functions = Project::compile(&BTreeMap::from([(stem.to_string(), text)]))?;
                    functions.function("main")?
                } else {
                    single = Program::compile(&text)?;
                    &single
                }
            };
            match cmd {
                "export" => {
                    aicode::native::export(program, Path::new(&args[2]))?;
                    report(out, json!({"ok":true,"project":args[2]}))?;
                }
                "build" => {
                    let path = aicode::native::build(program, Path::new(&args[2]))?;
                    report(out, json!({"ok":true,"executable":path}))?;
                }
                "describe" => report(out, result(Ok(program.describe())))?,
                "audit" => report(out, json!({"ok":true,"result":program.audit()}))?,
                "check" => report(out, json!({"ok":true, "output":program.result_name()}))?,
                "run" => report(
                    out,
                    result(Ok(program.run_with_access(&input(args.get(2))?, &access)?)),
                )?,
                "batch" => {
                    return lines(out, |line| {
                        program.run_with_access(&parse_json(line)?, &access)
                    });
                }
                "test" => {
                    let default;
                    let cases = match args.get(2) {
                        Some(file) => file,
                        None => {
                            default = suite::discover(path)?;
                            &default
                        }
                    };
                    let verdict = Suite::load(cases)?.verdict(program, &access);
                    let passed = verdict["ok"] == true;
                    report(out, verdict)?;
                    return Ok(passed);
                }
                "bench" => bench(program, &input(args.get(2))?, out)?,
                _ => unreachable!(),
            }
        }
        _ => return Err(usage()),
    }
    Ok(true)
}

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    match cli(&mut out) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            let _ = report(&mut out, result(Err(err)));
            ExitCode::FAILURE
        }
    }
}
