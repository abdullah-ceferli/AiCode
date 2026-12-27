//! Source files may declare several named functions, while the editor and
//! incremental linker still operate on one logical function at a time.
use super::*;

#[derive(Debug, Clone)]
pub(super) struct Origin {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub constants: Arc<str>,
    pub method: Option<(String, String)>,
    pub private: bool,
    pub asynchronous: bool,
    pub contract: Option<String>,
    pub scope: Arc<sharing::Scope>,
}

/// Whether a compact source starts with named function blocks, possibly
/// preceded by file constants or type declarations. Compilation still validates the declarations.
pub fn grouped(text: &str) -> bool {
    let mut words = text
        .trim_start_matches('\u{feff}')
        .lines()
        .flat_map(line_words);
    loop {
        match words.next() {
            Some(
                "fn" | "struct" | "type" | "enum" | "use" | "class" | "impl" | "trait"
                | "interface" | "public" | "private" | "async",
            ) => return true,
            Some("const") => {
                words.next();
                words.next();
            }
            _ => return false,
        }
    }
}

fn split(
    stem: &str,
    source: &str,
    files: &mut Sources,
    origins: &mut BTreeMap<String, Origin>,
    prefixes: &mut BTreeMap<String, Arc<str>>,
) -> Result<()> {
    if !grouped(source) {
        if files.insert(stem.into(), source.into()).is_some() {
            return Err(Error::new("duplicate", stem, "Function already defined."));
        }
        return Ok(());
    }
    let file = format!("{stem}.ai");
    let mut words = source
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .flat_map(|(line, s)| {
            line_words(s).enumerate().map(move |(i, text)| Word {
                text,
                line: line + 1,
                position: i + 1,
            })
        })
        .peekable();
    let pos = |w: Word<'_>| w.text.as_ptr() as usize - source.as_ptr() as usize;
    let err = |w: Word<'_>, msg: &str| {
        Error::new(
            "function_block",
            format!("{file}:{}:{}", w.line, w.position),
            msg,
        )
    };
    while let Some(w) = words.peek().copied() {
        if matches!(w.text, "fn" | "impl" | "private" | "public" | "async") {
            break;
        }
        words.next();
        if w.text == "use" {
            words.next();
        } else if matches!(w.text, "const" | "type") {
            words.next();
            words.next();
        } else if matches!(w.text, "trait" | "interface") {
            for word in words.by_ref() {
                if word.text == "end" {
                    break;
                }
            }
        } else if matches!(w.text, "enum" | "struct" | "class") {
            while let Some(token) = words.next_if(|word| word.text != "fn") {
                if token.text == "end" {
                    break;
                }
            }
        }
    }
    let boundary = words.peek().copied().map_or(source.len(), pos);
    let constants: Arc<str> = Arc::from(&source[..boundary]);
    prefixes.insert(file.clone(), constants.clone());
    let mut owner = None;
    let mut contract = None;
    while let Some(mut start) = words.next() {
        if start.text == "impl" {
            if owner.is_some() {
                return Err(err(start, "Close the previous impl with end."));
            }
            let ty = words
                .next()
                .ok_or_else(|| err(start, "Expected impl TYPE."))?;
            if !compiler::valid_name(ty.text) {
                return Err(err(ty, "Invalid impl type."));
            }
            owner = Some(ty.text);
            if words.next_if(|w| w.text == "for").is_some() {
                let target = words
                    .next()
                    .ok_or_else(|| err(ty, "Expected impl TRAIT for TYPE."))?;
                if !compiler::valid_name(target.text) {
                    return Err(err(target, "Invalid implementing type."));
                }
                owner = Some(target.text);
                contract = Some(ty.text.to_owned());
            }
            start = words.next().ok_or_else(|| err(ty, "Missing method."))?;
        }
        let private = start.text == "private";
        if private || start.text == "public" {
            start = words
                .next()
                .ok_or_else(|| err(start, "Expected fn after visibility."))?;
        }
        let asynchronous = start.text == "async";
        if asynchronous {
            if owner.is_some() {
                return Err(err(start, "Declare async functions outside impl blocks."));
            }
            start = words
                .next()
                .ok_or_else(|| err(start, "Expected fn after async."))?;
        }
        if start.text != "fn" {
            return Err(err(start, "Expected fn NAME ... end."));
        }
        let name = words
            .next()
            .ok_or_else(|| err(start, "Expected fn NAME ... end."))?;
        let template = owner.is_none() && name.text.contains('<');
        if (!template && !compiler::valid_name(name.text)) || name.text == "fn" {
            return Err(err(name, "Expected a function identifier."));
        }
        let requirement = contract.clone();
        let method = owner.map(|ty| (ty.to_owned(), name.text.to_owned()));
        let local = owner.map_or_else(|| name.text.to_owned(), |ty| format!("{ty}.{}", name.text));
        let key = match stem.split_once('.') {
            Some((prefix, _)) => format!("{prefix}.{local}"),
            None => local,
        };
        let first = words
            .peek()
            .copied()
            .ok_or_else(|| err(name, "Missing function body."))?;
        let mut last = first;
        let mut previous = None;
        while let Some(token) = words.next_if(|w| {
            w.text != "fn"
                && !(matches!(w.text, "impl" | "private" | "public" | "async")
                    && last.text == "end")
        }) {
            previous = Some(last);
            last = token;
        }
        if owner.is_some() && last.text == "end" && previous.is_some_and(|w| w.text == "end") {
            owner = None;
            contract = None;
            last = previous.unwrap();
        }
        if last.text != "end" || pos(last) == pos(first) {
            return Err(err(name, "Close each fn NAME block with end."));
        }
        if files.len() >= MAX_MODULES {
            return Err(Error::new("module_count", &file, "Too many functions."));
        }
        let body = source[pos(first)..pos(last)].trim_end();
        if files.insert(key.clone(), body.to_owned()).is_some() {
            return Err(Error::new(
                "duplicate",
                format!("{file}:{}:{}", name.line, name.position),
                format!("Function '{key}' already defined."),
            ));
        }
        origins.insert(
            key,
            Origin {
                file: file.clone(),
                line: first.line,
                column: first.position,
                constants: constants.clone(),
                method,
                private,
                asynchronous,
                contract: requirement,
                scope: Arc::default(),
            },
        );
    }
    if owner.is_some() {
        return Err(Error::new(
            "function_block",
            file,
            "Close impl with an additional end.",
        ));
    }
    Ok(())
}

impl Project {
    pub(super) fn from_files(files: &Sources) -> Result<Self> {
        if files.len() > MAX_MODULES {
            return Err(Error::new("module_count", "", "Too many source files."));
        }
        if files.values().map(String::len).sum::<usize>() > MAX_BYTES {
            return Err(Error::new("size_limit", "", "Project exceeds 1 MiB."));
        }
        let mut project = Self::default();
        if files.values().any(|s| grouped(s)) {
            let mut expanded = Sources::new();
            let mut prefixes = BTreeMap::new();
            for (name, text) in files {
                split(
                    name,
                    text,
                    &mut expanded,
                    &mut project.origins,
                    &mut prefixes,
                )?;
            }
            let scopes = sharing::resolve(&prefixes)?;
            if expanded.is_empty() {
                return Err(Error::new(
                    "function_block",
                    "",
                    "Supply at least one fn NAME ... end.",
                ));
            }
            for origin in project.origins.values_mut() {
                origin.scope = scopes[&origin.file].clone();
                project.bytes += origin.scope.cost;
            }
            project.take_templates(&mut expanded)?;
            project.apply(&expanded, |_| Ok(()))?;
        } else {
            project.apply(files, |_| Ok(()))?;
        }
        Ok(project)
    }

    /// Names declared by a grouped source file, in sorted order.
    pub fn file_functions(&self, file: &str) -> Vec<&str> {
        self.origins
            .iter()
            .filter(|(_, o)| o.file == file)
            .map(|(k, _)| k.as_str())
            .collect()
    }

    pub(super) fn shared(&self, name: &str) -> &str {
        self.origins.get(name).map_or("", |o| o.constants.as_ref())
    }
}

// Iterative Kosaraju traversal. Dependencies are returned first. An explicit
// stack handles even a project-sized chain without recursing in the compiler.
pub(super) fn groups(pending: &BTreeMap<String, Parser<'_>>) -> Vec<Vec<String>> {
    let mut reverse = BTreeMap::<&str, Vec<&str>>::new();
    for (name, p) in pending {
        for dep in p.calls.values().filter(|k| pending.contains_key(*k)) {
            reverse.entry(dep).or_default().push(name);
        }
    }
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for name in pending.keys() {
        let mut stack = vec![(name.as_str(), false)];
        while let Some((key, done)) = stack.pop() {
            if done {
                order.push(key);
            } else if seen.insert(key) {
                stack.push((key, true));
                for dep in pending[key]
                    .calls
                    .values()
                    .filter(|k| pending.contains_key(*k))
                {
                    stack.push((dep.as_str(), false));
                }
            }
        }
    }
    let mut result = vec![];
    while let Some(key) = order.pop() {
        if !seen.remove(key) {
            continue;
        }
        let mut group = vec![];
        let mut stack = vec![key];
        while let Some(key) = stack.pop() {
            group.push(key.to_owned());
            if let Some(incoming) = reverse.get(key) {
                stack.extend(incoming.iter().copied().filter(|name| seen.remove(name)));
            }
        }
        result.push(group);
    }
    result.reverse();
    result
}
