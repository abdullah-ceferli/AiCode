//! A user-selected filesystem registry of immutable, self-contained releases.
//! Network access and package install hooks are never involved.
use super::*;

type Version = [u32; 3];
const MAX_ENTRIES: usize = 4096;

fn failure(path: &str, msg: impl Into<String>) -> Error {
    Error::new("registry", path, msg)
}

fn version(text: &str) -> Option<Version> {
    if !valid_version(text) {
        return None;
    }
    let mut parts = text.split('.');
    Some(std::array::from_fn(|_| {
        parts.next().unwrap().parse().unwrap()
    }))
}

struct Request<'a> {
    name: &'a str,
    minimum: Option<Version>,
    compatible: bool,
}

impl<'a> Request<'a> {
    fn parse(spec: &'a str) -> Result<Self> {
        let (name, want) = spec.split_once('@').unwrap_or((spec, "latest"));
        if !environments::portable_name(name) {
            return Err(failure(
                spec,
                "Use a lowercase package name with letters, digits or underscores.",
            ));
        }
        let compatible = want.starts_with('^');
        let minimum = if want == "latest" {
            None
        } else {
            Some(
                version(want.strip_prefix('^').unwrap_or(want))
                    .ok_or_else(|| failure(spec, "Select latest, x.y.z or ^x.y.z."))?,
            )
        };
        Ok(Self {
            name,
            minimum,
            compatible,
        })
    }
    fn accepts(&self, v: Version) -> bool {
        let Some(base) = self.minimum else {
            return true;
        };
        if !self.compatible {
            return v == base;
        }
        // The first nonzero component is fixed. ^0.0.z is exact.
        v >= base
            && v[0] == base[0]
            && (base[0] != 0 || (v[1] == base[1] && (base[1] != 0 || v[2] == base[2])))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    name: String,
    sha256: String,
    package: Snapshot,
}

pub(super) fn validate(spec: &str, pinned: &str) -> Result<()> {
    let request = Request::parse(spec)?;
    if !version(pinned).is_some_and(|v| request.accepts(v)) {
        return Err(failure(
            spec,
            "The pinned version does not satisfy its requested version.",
        ));
    }
    Ok(())
}

fn directory(options: &Options, create: bool) -> Result<&Path> {
    let root = options
        .registry
        .as_deref()
        .ok_or_else(|| failure("", "Supply --registry DIR before the command."))?;
    if !present(root, true)? {
        if !create {
            return Err(failure("", "Registry directory does not exist."));
        }
        fs::create_dir_all(root).map_err(io_error)?;
        present(root, true)?;
    }
    Ok(root)
}

fn versions(folder: &Path) -> Result<BTreeMap<Version, String>> {
    let mut result = BTreeMap::new();
    if !present(folder, true)? {
        return Ok(result);
    }
    for (i, entry) in fs::read_dir(folder).map_err(io_error)?.enumerate() {
        if i >= MAX_ENTRIES {
            return Err(err(folder, "Too many registry files."));
        }
        let path = entry.map_err(io_error)?.path();
        if path.extension().is_some_and(|s| s == "json")
            && let Some(name) = path.file_stem().and_then(|n| n.to_str())
            && let Some(v) = version(name)
            && present(&path, false)?
        {
            result.insert(v, name.to_owned());
        }
    }
    Ok(result)
}

pub(super) fn resolve(options: &Options, spec: &str, exact: Option<&str>) -> Result<Snapshot> {
    let request = Request::parse(spec)?;
    let folder = directory(options, false)?.join(request.name);
    let selected = if let Some(pinned) = exact {
        validate(spec, pinned)?;
        pinned.to_owned()
    } else {
        versions(&folder)?
            .into_iter()
            .rev()
            .find(|(v, _)| request.accepts(*v))
            .map(|(_, name)| name)
            .ok_or_else(|| {
                Error::new(
                    "version_missing",
                    spec,
                    "No matching release in this registry.",
                )
            })?
    };
    let path = folder.join(format!("{selected}.json"));
    if !present(&folder, true)? || !present(&path, false)? {
        return Err(Error::new(
            "version_missing",
            spec,
            format!("Release {selected} is unavailable."),
        ));
    }
    let release: Release = decode(&path)?;
    let data = release.package;
    if release.name != request.name || data.version != selected || release.sha256 != digest(&data) {
        return Err(Error::new(
            "package_changed",
            spec,
            "Registry release identity or content differs from its metadata.",
        ));
    }
    verify_sources(request.name, &data)?;
    Ok(data)
}

// Validate aliases and links before accepting externally supplied snapshots.
// Compiling a package here never invokes its functions.
fn verify_sources(name: &str, data: &Snapshot) -> Result<()> {
    let mut libs = Libraries::new();
    merge(&mut libs, name, data.functions.clone(), false)?;
    for (alias, files) in &data.libraries {
        merge(&mut libs, alias, files.clone(), false)?;
    }
    Project::compile(&flatten(Sources::new(), libs))?;
    Ok(())
}

pub(super) fn publish(options: &Options, name: &str, data: Snapshot) -> Result<Value> {
    if !environments::portable_name(name) {
        return Err(failure(
            name,
            "Use a lowercase package name with letters, digits or underscores.",
        ));
    }
    verify_sources(name, &data)?;
    let release = Release {
        name: name.to_owned(),
        sha256: digest(&data),
        package: data,
    };
    let revision = &release.package.version;
    let mut bytes =
        serde_json::to_vec_pretty(&release).map_err(|e| failure(name, e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        return Err(failure(name, "Published bundle exceeds 1 MiB."));
    }
    let folder = directory(options, true)?.join(name);
    if !present(&folder, true)? {
        fs::create_dir(&folder).map_err(io_error)?;
    }
    let path = folder.join(format!("{revision}.json"));
    let conflict = || {
        Error::new(
            "version_exists",
            name,
            "This version is already published. Choose a new version.",
        )
    };
    if present(&path, false)? {
        return Err(conflict());
    }
    // Link a fully flushed temporary file into place without replacing an
    // existing release, even if two processes publish at the same time.
    let tmp = folder.join(format!(".publish-{}-{revision}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp).map_err(io_error)?;
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::hard_link(&tmp, &path));
    let _ = fs::remove_file(&tmp);
    result.map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            conflict()
        } else {
            io_error(e)
        }
    })?;
    Ok(
        json!({"ok":true,"name":name,"version":revision,"sha256":release.sha256,"files":release.package.functions.keys().collect::<Vec<_>>(),"libraries":release.package.libraries.keys().collect::<Vec<_>>()}),
    )
}

pub fn search(options: &Options, prefix: &str) -> Result<Value> {
    let root = directory(options, false)?;
    let mut packages = BTreeMap::new();
    let mut count = 0;
    for (i, entry) in fs::read_dir(root).map_err(io_error)?.enumerate() {
        if i >= MAX_ENTRIES {
            return Err(err(root, "Too many registry entries."));
        }
        let entry = entry.map_err(io_error)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with(prefix)
            && environments::portable_name(&name)
            && entry.file_type().map_err(io_error)?.is_dir()
        {
            let found: Vec<_> = versions(&entry.path())?.into_values().rev().collect();
            count += found.len();
            if count > MAX_ENTRIES {
                return Err(err(root, "Too many versions. Narrow the search prefix."));
            }
            if !found.is_empty() {
                packages.insert(name, found);
            }
        }
    }
    Ok(json!({"ok":true,"packages":packages}))
}
