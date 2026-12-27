//! Shared validation for the test command, file fixes and checked editing.
//! Validate the entire document before running any potentially effectful case.
use super::{result, source};
use aicode::{Access, Error, Program, Result, parse_json};
use serde_json::{Value, json};
use std::path::Path;

pub struct Suite(Vec<Value>);

pub fn discover(path: &str) -> Result<String> {
    let bad = || Error::new("cases", path, "Supply a cases file explicitly.");
    if path == "-" || path.is_empty() {
        return Err(bad());
    }
    let (base, name) = path
        .rsplit_once("::")
        .map_or((path, None), |(dir, name)| (dir, Some(name)));
    let base = Path::new(base);
    let file = match name {
        Some("main") if base.is_file() => return discover(base.to_str().ok_or_else(bad)?),
        Some("main") => base.join("cases.json"),
        Some(name)
            if !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')) =>
        {
            if base.is_file() {
                base.with_extension(format!("{name}.cases.json"))
            } else {
                base.join(format!("{name}.cases.json"))
            }
        }
        Some(_) => return Err(bad()),
        None if base.is_dir() => base.join("cases.json"),
        None if base.file_name().is_some_and(|n| n == "main.ai")
            && base.with_file_name("aicode.json").is_file() =>
        {
            base.with_file_name("cases.json")
        }
        None if base.file_name().is_some() => base.with_extension("cases.json"),
        None => return Err(bad()),
    };
    file.into_os_string().into_string().map_err(|_| bad())
}

impl Suite {
    pub fn load(file: &str) -> Result<Self> {
        Self::parse(&source(file)?)
    }

    fn parse(text: &str) -> Result<Self> {
        let invalid = || Error::new("cases", "", "Expected a nonempty array of cases.");
        let Value::Array(cases) = parse_json(text)? else {
            return Err(invalid());
        };
        if cases.is_empty() {
            return Err(invalid());
        }
        for (i, case) in cases.iter().enumerate() {
            let error = case.get("error");
            if !case["input"].is_object()
                || case.get("expect").is_some() == error.is_some()
                || error.is_some_and(|e| !e.is_string())
            {
                return Err(Error::new(
                    "case",
                    format!("/{i}"),
                    "Each case needs input and exactly one of expect or an error code.",
                ));
            }
        }
        Ok(Self(cases))
    }

    fn failure(&self, program: &Program, access: &Access) -> Option<(usize, Value, Value)> {
        for (i, case) in self.0.iter().enumerate() {
            let expected = case.get("expect");
            let error = case.get("error").and_then(Value::as_str);
            match program.run_with_access(&case["input"], access) {
                Ok(v) if Some(&v) == expected => {}
                Err(e) if error == Some(e.code) => {}
                actual => {
                    let want = expected.cloned().unwrap_or_else(|| json!({"error":error}));
                    return Some((i, want, result(actual)));
                }
            }
        }
        None
    }

    // Preserve the test command's existing structured mismatch response.
    pub fn verdict(&self, program: &Program, access: &Access) -> Value {
        match self.failure(program, access) {
            Some((i, expected, actual)) => {
                json!({"ok":false, "case":i, "expected":expected, "actual":actual})
            }
            None => json!({"ok":true, "passed":self.0.len()}),
        }
    }

    pub fn check(&self, program: &Program) -> Result<usize> {
        if let Some((i, want, actual)) = self.failure(program, &Access::default()) {
            let got = actual.get("result").unwrap_or(&actual);
            return Err(Error::new(
                "case_mismatch",
                format!("/cases/{i}"),
                format!("Expected {}, got {}.", short(&want), short(got)),
            ));
        }
        Ok(self.0.len())
    }
}

fn short(value: &Value) -> String {
    let mut text = value.to_string();
    if let Some((end, _)) = text.char_indices().nth(180) {
        text.truncate(end);
        text.push('…');
    }
    text
}

// These fixtures ship inside the compiler so a copied binary can check itself
// from an empty directory, with no grants, compiler toolchain or model access.
pub fn selftest() -> Result<Value> {
    macro_rules! fixture {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!("../examples/", $name, ".ai")),
                include_str!(concat!("../examples/", $name, ".cases.json")),
            )
        };
    }
    let fixtures = [
        fixture!("positive"),
        fixture!("rolling"),
        fixture!("checkout"),
        fixture!("summary"),
        fixture!("frequency"),
        fixture!("nested"),
    ];
    let mut passed = 0;
    for (name, code, cases) in fixtures {
        let program = Program::compile(code)?;
        passed += Suite::parse(cases)?.check(&program).map_err(|mut e| {
            e.path = format!("{name}.ai{}", e.path);
            e
        })?;
    }
    Ok(json!({"ok":true, "programs":fixtures.len(), "passed":passed}))
}
