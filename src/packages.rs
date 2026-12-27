//! Project dependencies are loaded offline. Explicit package commands may read
//! local sources. An explicit registry can supply missing pinned releases.
use super::{collect_files, io_error, read};
use aicode::{Error, MAX_BYTES, MAX_MODULES, MAX_NAME, Project, Result, parse_json};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "aicode.json";
const CACHE: &str = "aicode-packages";
const LOCK: &str = "aicode.lock";
#[path = "environments.rs"]
mod environments;
#[path = "registry.rs"]
pub mod registry;
use environments::{check_lock, clone_env, commit, environment, lock_for};

#[derive(Default)]
pub struct Options {
    pub extra: Sources,
    pub registry: Option<PathBuf>,
    pub environment: Option<String>,
    pub locked: bool,
}
const MAX_DIRECT: usize = 64;
pub type Sources = BTreeMap<String, String>;
type Libraries = BTreeMap<String, Sources>;

macro_rules! standard {
    ($($group:literal => [$($name:literal),+ $(,)?]),+ $(,)?) => {
        const STANDARD: &[(&str, &[(&str, &str)])] = &[
            $(($group, &[$(($name, include_str!(concat!("../libraries/", $group, "/", $name, ".ai")))),+])) ,+
        ];
    };
}
standard! {
    "math" => ["clamp", "clamp_int", "gcd", "hypot", "lerp"],
    "stats" => ["center", "deviation", "dot", "maximum", "mean", "minimum", "span", "variance", "weighted_mean"],
    "lists" => ["drop", "frequencies", "index_of", "prefix_sums", "reverse", "take", "unique"],
    "strings" => ["frequencies", "is_blank", "join", "nonblank", "repeat", "unique"],
    "records" => ["index", "matching", "numbers", "strings"],
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    source: String,
    version: String,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: String,
    dependencies: BTreeMap<String, Pin>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: "0.1.0".into(),
            dependencies: BTreeMap::new(),
        }
    }
}

// Dependencies use the same flat namespaces as "call alias.function".
// Bundling them once makes even nested imports independent of upstream paths.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: String,
    functions: Sources,
    libraries: Libraries,
}

fn err(path: &Path, msg: impl Into<String>) -> Error {
    Error::new("package", path.display().to_string(), msg)
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME
        && !s.as_bytes()[0].is_ascii_digit()
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn valid_version(s: &str) -> bool {
    let mut parts = s.split('.');
    parts.clone().count() == 3 && parts.all(|v| v.parse::<u32>().is_ok_and(|n| n.to_string() == v))
}

fn check_source(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 4096
        || s.chars().any(char::is_control)
        || s.contains("://")
        || s.replace('\\', "/").starts_with("//")
    {
        return Err(Error::new(
            "package_source",
            s,
            "Use std:NAME, reg:NAME or a local directory.",
        ));
    }
    Ok(())
}

fn present(path: &Path, dir: bool) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        other => other.map_err(io_error)?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(err(path, "Package metadata cannot be a reparse point."));
        }
    }
    if (dir && !meta.is_dir()) || (!dir && !meta.is_file()) {
        return Err(err(path, "Expected a regular package file or directory."));
    }
    Ok(true)
}

fn decode<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let data = read(File::open(path).map_err(io_error)?)?;
    let value = parse_json(&data).map_err(|e| err(path, e.message))?;
    serde_json::from_value(value).map_err(|e| err(path, e.to_string()))
}

fn manifest(root: &Path) -> Result<Option<Manifest>> {
    let path = root.join(MANIFEST);
    if !present(&path, false)? {
        return Ok(None);
    }
    let m: Manifest = decode(&path)?;
    if !valid_version(&m.version) || m.dependencies.len() > MAX_DIRECT {
        return Err(err(
            &path,
            "Use a version like 0.1.0 and at most 64 direct dependencies.",
        ));
    }
    for (alias, pin) in &m.dependencies {
        check_source(&pin.source)?;
        if let Some(spec) = pin.source.strip_prefix("reg:") {
            registry::validate(spec, &pin.version)?;
        }
        if !valid_name(alias)
            || !valid_version(&pin.version)
            || pin.sha256.len() != 64
            || !pin
                .sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(err(
                &path,
                format!("Invalid alias, version or SHA-256 for {alias}."),
            ));
        }
    }
    Ok(Some(m))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| err(path, e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        return Err(err(path, "Package metadata exceeds 1 MiB."));
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp).map_err(io_error)?;
    let write = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = write.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(io_error(e));
    }
    Ok(())
}

fn standard(name: &str) -> Result<Snapshot> {
    let (_, sources) = STANDARD.iter().find(|(n, _)| *n == name).ok_or_else(|| {
        Error::new(
            "package_source",
            name,
            "Unknown standard package. Run aicode std.",
        )
    })?;
    Ok(Snapshot {
        version: "0.7.0".into(),
        functions: sources
            .iter()
            .map(|(k, v)| (k.to_string(), v.replace("\r\n", "\n")))
            .collect(),
        libraries: Libraries::new(),
    })
}

fn merge(into: &mut Libraries, name: &str, files: Sources, shared: bool) -> Result<()> {
    if !valid_name(name) || files.is_empty() || !files.keys().all(|f| valid_name(f)) {
        return Err(Error::new(
            "library",
            name,
            "Use a valid alias and nonempty library of .ai functions.",
        ));
    }
    if let Some(previous) = into.get(name) {
        if shared && *previous == files {
            return Ok(());
        }
        return Err(Error::new(
            "package_conflict",
            name,
            "Two packages use this alias. Choose distinct aliases or align their versions.",
        ));
    }
    into.insert(name.to_string(), files);
    let all = into.values().flat_map(|group| group.values());
    if all.clone().count() > MAX_MODULES || all.map(String::len).sum::<usize>() > MAX_BYTES {
        return Err(Error::new(
            "package_limit",
            name,
            "Linked libraries exceed 1,024 functions or 1 MiB.",
        ));
    }
    Ok(())
}

fn flatten(mut root: Sources, libs: Libraries) -> Sources {
    for (alias, files) in libs {
        root.extend(
            files
                .into_iter()
                .map(|(name, text)| (format!("{alias}.{name}"), text)),
        );
    }
    root
}

pub fn index(prefix: &str) -> Result<String> {
    let mut libs = Libraries::new();
    for (name, _) in STANDARD {
        merge(&mut libs, name, standard(name)?.functions, false)?;
    }
    Ok(Project::compile(&flatten(Sources::new(), libs))?.api(prefix))
}

fn digest(snapshot: &Snapshot) -> String {
    // Ordered maps and normalized newlines ensure stable pins across platforms.
    let data = serde_json::to_vec(snapshot).expect("package keys and values are strings");
    format!("{:x}", Sha256::digest(data))
}

fn cache_path(root: &Path, hash: &str) -> PathBuf {
    root.join(CACHE).join(format!("{hash}.json"))
}

fn verify(alias: &str, pin: &Pin, data: &Snapshot) -> Result<()> {
    if data.version != pin.version || digest(data) != pin.sha256 {
        return Err(Error::new(
            "package_changed",
            alias,
            "Package differs from its pin. Restore the original source or explicitly update the dependency.",
        ));
    }
    Ok(())
}

fn installed(root: &Path, alias: &str, pin: &Pin) -> Result<Snapshot> {
    let data = if let Some(name) = pin.source.strip_prefix("std:") {
        standard(name)?
    } else {
        let path = cache_path(root, &pin.sha256);
        if !present(&root.join(CACHE), true)? || !present(&path, false)? {
            return Err(Error::new(
                "package_missing",
                alias,
                "Missing pinned package. Run aicode install DIR.",
            ));
        }
        decode(&path)?
    };
    verify(alias, pin, &data)?;
    Ok(data)
}

fn link(libs: &mut Libraries, alias: &str, data: Snapshot) -> Result<()> {
    if data.libraries.contains_key(alias) {
        return Err(Error::new(
            "package_conflict",
            alias,
            "An imported library already uses this alias.",
        ));
    }
    merge(libs, alias, data.functions, true)?;
    for (name, files) in data.libraries {
        merge(libs, &name, files, true)?;
    }
    Ok(())
}

// Automatic restore is opt-in and limited to missing registry snapshots.
// Damaged content always requires an explicit install. Never follow arbitrary
// paths in a manifest while checking or running a project.
fn load_pin(home: &Path, alias: &str, pin: &Pin, options: &Options) -> Result<Snapshot> {
    match installed(home, alias, pin) {
        Err(e)
            if e.code == "package_missing"
                && options.registry.is_some()
                && pin.source.starts_with("reg:") =>
        {
            restore(home, home, alias, pin, options)
        }
        answer => answer,
    }
}

fn restore(
    root: &Path,
    home: &Path,
    alias: &str,
    pin: &Pin,
    options: &Options,
) -> Result<Snapshot> {
    let data = if let Some(spec) = pin.source.strip_prefix("reg:") {
        registry::resolve(options, spec, Some(&pin.version))?
    } else {
        upstream(root, &pin.source, options)?
    };
    verify(alias, pin, &data)?;
    store(home, pin, &data)?;
    Ok(data)
}

fn dependencies(root: &Path, info: &Manifest, options: &Options) -> Result<Libraries> {
    let lock = environments::check_pins(root, info, options.locked)?;
    let mut libs = Libraries::new();
    for (alias, pin) in &info.dependencies {
        link(&mut libs, alias, load_pin(root, alias, pin, options)?)?;
    }
    check_lock(root, info, &libs, lock)?;
    Ok(libs)
}

pub fn with_libraries(root: Option<&Path>, files: Sources, flags: &Options) -> Result<Sources> {
    let mut libs = match root {
        Some(dir) => {
            let home = environment(dir, flags.environment.as_deref())?;
            let info = manifest(&home)?;
            if info.is_none() && (flags.environment.is_some() || flags.locked) {
                return Err(err(&home, "Expected a managed project."));
            }
            dependencies(&home, &info.unwrap_or_default(), flags)?
        }
        None if flags.environment.is_some() || flags.locked => {
            return Err(Error::new(
                "environment",
                "",
                "Select a managed project directory.",
            ));
        }
        None => Libraries::new(),
    };
    for (alias, dir) in &flags.extra {
        let sources = if let Some(name) = dir.strip_prefix("std:") {
            standard(name)?.functions
        } else {
            let mut sources = Sources::new();
            collect_files(dir, &mut sources)?;
            sources
        };
        merge(&mut libs, alias, sources, false)?;
    }
    Ok(flatten(files, libs))
}

fn upstream(root: &Path, source: &str, options: &Options) -> Result<Snapshot> {
    check_source(source)?;
    if let Some(name) = source.strip_prefix("std:") {
        return standard(name);
    }
    if let Some(spec) = source.strip_prefix("reg:") {
        return registry::resolve(options, spec, None);
    }
    let path = root
        .join(source)
        .canonicalize()
        .map_err(|e| Error::new("package_source", source, e.to_string()))?;
    if path == root.canonicalize().map_err(io_error)? {
        return Err(err(root, "A project cannot add itself."));
    }
    let info = manifest(&path)?.unwrap_or_default();
    let libraries = dependencies(&path, &info, &Options::default())?;
    snapshot(&path, &info, libraries)
}

fn snapshot(path: &Path, info: &Manifest, libraries: Libraries) -> Result<Snapshot> {
    let mut functions = Sources::new();
    collect_files(
        path.to_str()
            .ok_or_else(|| err(path, "Expected UTF-8 path."))?,
        &mut functions,
    )?;
    if functions.is_empty() || !functions.keys().all(|s| valid_name(s)) {
        return Err(err(path, "Expected .ai files named after functions."));
    }
    for body in functions.values_mut() {
        *body = body.replace("\r\n", "\n");
    }
    // Reject incomplete packages before changing the caller's pins. No source runs here.
    Project::compile(&flatten(functions.clone(), libraries.clone()))?;
    Ok(Snapshot {
        version: info.version.clone(),
        functions,
        libraries,
    })
}

fn store(root: &Path, pin: &Pin, data: &Snapshot) -> Result<()> {
    if pin.source.starts_with("std:") {
        return Ok(());
    }
    let dir = root.join(CACHE);
    if !present(&dir, true)? {
        fs::create_dir(&dir).map_err(io_error)?;
    }
    let path = cache_path(root, &pin.sha256);
    present(&path, false)?;
    write_json(&path, data)
}

fn pin(root: &Path, home: &Path, source: &str, options: &Options) -> Result<Pin> {
    let data = upstream(root, source, options)?;
    let pin = Pin {
        source: source.into(),
        version: data.version.clone(),
        sha256: digest(&data),
    };
    store(home, &pin, &data)?;
    Ok(pin)
}

fn add(
    root: &Path,
    home: &Path,
    info: &mut Manifest,
    args: &[String],
    options: &Options,
) -> Result<()> {
    if info.dependencies.len() + args.len() > MAX_DIRECT {
        return Err(err(root, "Use at most 64 direct dependencies."));
    }
    for spec in args {
        let (alias, source) = spec
            .split_once('=')
            .or_else(|| spec.strip_prefix("std:").map(|n| (n, spec.as_str())))
            .or_else(|| {
                spec.strip_prefix("reg:")
                    .map(|s| (s.split('@').next().unwrap(), spec.as_str()))
            })
            .ok_or_else(|| err(root, "Use std:NAME, ALIAS=DIR or reg:NAME[@VERSION]."))?;
        if !valid_name(alias) || info.dependencies.contains_key(alias) {
            return Err(Error::new(
                "package_alias",
                alias,
                "Expected a new, valid library alias.",
            ));
        }
        info.dependencies
            .insert(alias.into(), pin(root, home, source, options)?);
    }
    Ok(())
}

fn update(
    root: &Path,
    home: &Path,
    info: &mut Manifest,
    args: &[String],
    options: &Options,
) -> Result<()> {
    let selected: BTreeSet<_> = args.iter().collect();
    for alias in &selected {
        if !info.dependencies.contains_key(*alias) {
            return Err(Error::new(
                "package_alias",
                *alias,
                "Unknown package alias.",
            ));
        }
    }
    for (alias, current) in &mut info.dependencies {
        if selected.is_empty() || selected.contains(alias) {
            *current = pin(root, home, &current.source, options)?;
        }
    }
    Ok(())
}

pub fn command(cmd: &str, dir: &str, args: &[String], options: &Options) -> Result<Value> {
    let root = Path::new(dir);
    let home = environment(root, options.environment.as_deref())?;
    let path = home.join(MANIFEST);
    if (matches!(cmd, "init" | "list" | "install" | "lock") && !args.is_empty())
        || (cmd == "env" && args.len() > 1)
        || (matches!(cmd, "publish" | "version") && args.len() != 1)
        || (cmd == "init" && options.environment.is_some())
        || (matches!(cmd, "add" | "remove") && args.is_empty())
        || dir.is_empty()
    {
        return Err(Error::new(
            "usage",
            cmd,
            "See aicode help for package commands.",
        ));
    }
    if cmd == "init" {
        let new = !root.try_exists().map_err(io_error)?;
        if new {
            fs::create_dir_all(root).map_err(io_error)?;
        }
        if present(&path, false)? {
            return Err(err(&path, "Already initialized."));
        }
        if new {
            let mut entry = File::create_new(root.join("main.ai")).map_err(io_error)?;
            writeln!(entry, "return 0").map_err(io_error)?;
            let mut cases = File::create_new(root.join("cases.json")).map_err(io_error)?;
            writeln!(cases, "{}", json!([{"input":{},"expect":0}])).map_err(io_error)?;
        }
        if present(&home.join(LOCK), false)? {
            return Err(err(
                &path,
                "Existing aicode.lock. Restore the manifest first.",
            ));
        }
        commit(&home, &Manifest::default(), &Libraries::new())?;
        return Ok(json!({"ok":true,"manifest":path}));
    }
    let mut info = manifest(&home)?.ok_or_else(|| err(&path, "Run aicode init DIR first."))?;
    let lock = if matches!(cmd, "lock" | "publish" | "env") || (cmd == "list" && options.locked) {
        None
    } else {
        environments::check_pins(&home, &info, options.locked)?
    };
    match cmd {
        "version" => {
            if !valid_version(&args[0]) {
                return Err(err(root, "Use a numeric package version X.Y.Z."));
            }
            info.version = args[0].clone();
            write_json(&path, &info)?;
            return Ok(json!({"ok":true,"version":info.version}));
        }
        "publish" => {
            let libs = dependencies(&home, &info, options)?;
            return registry::publish(options, &args[0], snapshot(root, &info, libs)?);
        }
        "env" => {
            let libs = dependencies(&home, &info, options)?;
            if let Some(name) = args.first() {
                let new_home = clone_env(root, &home, name, &info, &libs)?;
                return Ok(
                    json!({"ok":true,"environment":name,"directory":new_home,"dependencies":info.dependencies}),
                );
            }
            return Ok(
                json!({"ok":true,"directory":home,"environment":options.environment,"locked":present(&home.join(LOCK),false)?,"dependencies":info.dependencies,"libraries":libs.keys().collect::<Vec<_>>()}),
            );
        }
        "lock" => {}
        "add" => add(root, &home, &mut info, args, options)?,
        "update" => update(root, &home, &mut info, args, options)?,
        "remove" => {
            for alias in args {
                if info.dependencies.remove(alias).is_none() {
                    return Err(Error::new("package_alias", alias, "Unknown package alias."));
                }
            }
        }
        "install" => {
            for (alias, pin) in &info.dependencies {
                if installed(&home, alias, pin).is_err() {
                    restore(root, &home, alias, pin, options)?;
                }
            }
        }
        "list" => {
            if options.locked {
                dependencies(&home, &info, options)?;
            }
            return Ok(
                json!({"ok":true, "version":info.version, "dependencies":info.dependencies}),
            );
        }
        _ => unreachable!(),
    }
    let mut libs = Libraries::new();
    for (alias, pin) in &info.dependencies {
        link(&mut libs, alias, load_pin(&home, alias, pin, options)?)?;
    }
    match cmd {
        "install" => check_lock(&home, &info, &libs, lock)?,
        "lock" => {
            present(&home.join(LOCK), false)?;
            write_json(&home.join(LOCK), &lock_for(&info, &libs))?;
        }
        _ => commit(&home, &info, &libs)?,
    }
    Ok(json!({"ok":true,"dependencies":info.dependencies.keys().collect::<Vec<_>>()}))
}
