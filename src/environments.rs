//! Every environment owns its manifest, lock and package directory. Local
//! sources are always resolved relative to the project, even for named copies.
use super::*;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Lockfile {
    format: u32,
    dependencies: BTreeMap<String, Pin>,
    // Include the flattened transitive graph, even for bundled libraries.
    libraries: BTreeMap<String, String>,
}

pub(super) fn lock_for(info: &Manifest, libs: &Libraries) -> Lockfile {
    let libraries = libs
        .iter()
        .map(|(alias, files)| {
            let bytes = serde_json::to_vec(files).expect("sources contain only strings");
            (alias.clone(), format!("{:x}", Sha256::digest(bytes)))
        })
        .collect();
    Lockfile {
        format: 1,
        dependencies: info.dependencies.clone(),
        libraries,
    }
}

fn invalid(path: &Path) -> Error {
    Error::new(
        "lock_mismatch",
        path.display().to_string(),
        "Dependencies differ from aicode.lock. Review aicode.json and use aicode lock DIR to accept verified installed pins.",
    )
}

pub(super) fn check_pins(home: &Path, info: &Manifest, required: bool) -> Result<Option<Lockfile>> {
    let path = home.join(LOCK);
    if !present(&path, false)? {
        if required {
            return Err(Error::new(
                "lock_missing",
                path.display().to_string(),
                "Run aicode lock DIR first.",
            ));
        }
        return Ok(None);
    }
    let lock: Lockfile = decode(&path)?;
    if lock.format != 1 || lock.dependencies != info.dependencies {
        return Err(invalid(&path));
    }
    Ok(Some(lock))
}

pub(super) fn check_lock(
    home: &Path,
    info: &Manifest,
    libs: &Libraries,
    expected: Option<Lockfile>,
) -> Result<()> {
    if let Some(lock) = expected
        && lock != lock_for(info, libs)
    {
        return Err(invalid(&home.join(LOCK)));
    }
    Ok(())
}

// Both updates use sibling temporary files. Restore the previous lock if
// replacing the manifest fails. A mismatched pair fails closed on the next run.
pub(super) fn commit(home: &Path, info: &Manifest, libs: &Libraries) -> Result<()> {
    let path = home.join(LOCK);
    let previous = if present(&path, false)? {
        Some(decode::<Lockfile>(&path)?)
    } else {
        None
    };
    write_json(&path, &lock_for(info, libs))?;
    if let Err(error) = write_json(&home.join(MANIFEST), info) {
        if let Some(lock) = previous {
            write_json(&path, &lock)?;
        } else {
            fs::remove_file(&path).map_err(io_error)?;
        }
        return Err(error);
    }
    Ok(())
}

pub(super) fn portable_name(name: &str) -> bool {
    valid_name(name)
        && !name.bytes().any(|c| c.is_ascii_uppercase())
        && !matches!(name, "con" | "prn" | "aux" | "nul")
        && !(name.len() == 4
            && (name.starts_with("com") || name.starts_with("lpt"))
            && name.as_bytes()[3].is_ascii_digit())
}

fn env_dir(root: &Path, name: &str, create: bool) -> Result<PathBuf> {
    let bad = || {
        Error::new(
            "environment",
            name,
            "Use an existing environment or create one with aicode env DIR name. Names use lowercase letters, digits and underscores.",
        )
    };
    if !portable_name(name) {
        return Err(bad());
    }
    let mut base = root.to_owned();
    for part in [".aicode", "envs"] {
        base.push(part);
        if !present(&base, true)? {
            if !create {
                return Err(bad());
            }
            fs::create_dir(&base).map_err(io_error)?;
        }
    }
    let dir = base.join(name);
    if present(&dir, true)? == create {
        return Err(if create {
            Error::new("environment", name, "That environment already exists.")
        } else {
            bad()
        });
    }
    Ok(dir)
}

pub(super) fn environment(root: &Path, name: Option<&str>) -> Result<PathBuf> {
    match name {
        Some(n) => env_dir(root, n, false),
        None => Ok(root.to_owned()),
    }
}

pub(super) fn clone_env(
    root: &Path,
    home: &Path,
    name: &str,
    info: &Manifest,
    libs: &Libraries,
) -> Result<PathBuf> {
    let dir = env_dir(root, name, true)?;
    let tmp = dir.with_file_name(format!(".create-{name}-{}", std::process::id()));
    fs::create_dir(&tmp).map_err(io_error)?;
    let result = (|| {
        for (alias, pin) in &info.dependencies {
            store(&tmp, pin, &installed(home, alias, pin)?)?;
        }
        commit(&tmp, info, libs)?;
        fs::rename(&tmp, &dir).map_err(io_error)?;
        Ok(dir)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(tmp);
    }
    result
}
