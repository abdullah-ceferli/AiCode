//! Specialize generic functions at compile time, once per concrete argument
//! list. Every instance passes through the same parser, checker and linker.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Template {
    pub origin: units::Origin,
    pub signature: String,
    variables: Vec<(String, Option<String>)>,
    source: Arc<str>,
}

fn parts(word: &str) -> Option<(&str, Vec<&str>)> {
    let (name, tail) = word.strip_suffix('>')?.split_once('<')?;
    if tail.contains(['<', '>']) || word.len() > 64 {
        return None;
    }
    let args = tail.split(',').collect::<Vec<_>>();
    if args.len() > 8 || args.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some((name, args))
}

impl Template {
    fn parse(key: &str, origin: units::Origin, source: String) -> Result<(String, Self)> {
        let error = |msg: &str| {
            Error::new(
                "generic",
                format!("{}:{}:{}", origin.file, origin.line, origin.column),
                msg,
            )
        };
        let (base, params) =
            parts(key).ok_or_else(|| error("Expected fn name<T> or fn name<T:Trait>."))?;
        if !base.split('.').all(compiler::valid_name) || base.matches('.').count() > 1 {
            return Err(error("Invalid generic function name."));
        }
        let mut variables = Vec::new();
        let mut seen = BTreeSet::new();
        for param in params {
            let (var, bound) = param
                .split_once(':')
                .map_or((param, None), |(v, b)| (v, Some(b)));
            if !compiler::valid_name(var)
                || !var.as_bytes()[0].is_ascii_uppercase()
                || !seen.insert(var)
                || origin.scope.types.contains_key(var)
                || origin.scope.contracts.contains_key(var)
            {
                return Err(error(
                    "Use unique capitalized type parameters, e.g. T or K,V.",
                ));
            }
            if let Some(bound) = bound
                && !origin.scope.contracts.contains_key(bound)
            {
                return Err(error(
                    "Unknown trait bound. Declare or import the trait first.",
                ));
            }
            variables.push((var.to_owned(), bound.map(str::to_owned)));
        }
        let words = source.lines().flat_map(line_words).collect::<Vec<_>>();
        let valid = |ty: &str| seen.contains(ty) || storage(&origin.scope.types, ty).is_some();
        let mut pos = 0;
        let mut names = BTreeSet::new();
        while pos < words.len() && valid(words[pos]) {
            let Some(&arg) = words.get(pos + 1) else {
                return Err(error("Missing generic parameter name."));
            };
            if !compiler::valid_name(arg)
                || reserved(arg)
                || seen.contains(arg)
                || !names.insert(arg)
                || names.len() > MAX_INPUTS
            {
                return Err(error("Invalid or repeated generic function parameter."));
            }
            pos += 2;
        }
        if words.get(pos) != Some(&"->")
            || !words.get(pos + 1).is_some_and(|ty| valid(ty))
            || !words[pos + 2..].contains(&"return")
        {
            return Err(error(
                "Generic functions require typed parameters, -> TYPE and a return expression.",
            ));
        }
        let mode = if origin.asynchronous { "async " } else { "" };
        let signature = format!("{mode}{key} {}\n", words[..pos + 2].join(" "));
        Ok((
            base.into(),
            Self {
                variables,
                signature,
                origin,
                source: source.into(),
            },
        ))
    }

    fn instantiate(&self, args: &[&str], limit: usize) -> Result<String> {
        let bindings = self
            .variables
            .iter()
            .zip(args)
            .map(|((v, _), arg)| (v.as_str(), *arg))
            .collect::<BTreeMap<_, _>>();
        // Rewrite complete tokens only. Quoted strings and comments are never
        // interpreted as type arguments. Keep line numbers and word positions.
        let mut text = String::new();
        for (i, line) in self.source.lines().enumerate() {
            if i != 0 {
                text.push('\n');
            }
            for (n, word) in line_words(line).enumerate() {
                if n != 0 {
                    text.push(' ');
                }
                let replace = |word: &str| {
                    bindings
                        .get(word)
                        .copied()
                        .map(str::to_owned)
                        .unwrap_or_else(|| word.to_owned())
                };
                if word.starts_with('"') {
                    text.push_str(word);
                } else if let Some((name, params)) = parts(word) {
                    let values = params
                        .iter()
                        .map(|arg| replace(arg))
                        .collect::<Vec<_>>()
                        .join(",");
                    text.push_str(&format!("{name}<{values}>"));
                } else if let Some((var, field)) = word.split_once('.')
                    && bindings.contains_key(var)
                {
                    text.push_str(&format!("{}.{field}", bindings[var]));
                } else {
                    text.push_str(&replace(word));
                }
                if text.len() > limit {
                    return Err(Error::new(
                        "size_limit",
                        &self.origin.file,
                        "Generic expansion exceeds 1 MiB.",
                    ));
                }
            }
        }
        Ok(text)
    }
}

// Make only the chosen type and its field types visible to the template.
// Never import the caller's constants or unrelated declarations.
fn import_argument(scope: &mut sharing::Scope, source: &sharing::Scope, ty: &str) -> Result<()> {
    let mut pending = vec![ty.to_owned()];
    while let Some(key) = pending.pop() {
        if Ty::parse(&key).is_some() {
            continue;
        }
        let owner = source
            .owners
            .get(&key)
            .ok_or_else(|| Error::new("generic", &key, "Unknown type argument."))?;
        if let Some(existing) = scope.owners.get(&key) {
            if owner != existing {
                return Err(Error::new("generic", &key, "Conflicting type definitions."));
            }
            continue;
        }
        if scope.types.len() >= MAX_DEPTH || scope.contracts.contains_key(&key) {
            return Err(Error::new(
                "generic",
                &key,
                "Type argument conflicts with the template scope or exceeds the type limit.",
            ));
        }
        let definition = &source.types[&key];
        if let Some(fields) = definition.fields() {
            pending.extend(fields.iter().map(|(_, field)| field.clone()));
        }
        if let Some(hidden) = source.hidden.get(&key) {
            scope.hidden.insert(key.clone(), hidden.clone());
        }
        scope.owners.insert(key.clone(), owner.clone());
        scope.types.insert(key, definition.clone());
    }
    Ok(())
}

impl Project {
    pub(super) fn take_templates(&mut self, files: &mut Sources) -> Result<()> {
        let names = files
            .keys()
            .filter(|k| k.contains('<') && self.origins.contains_key(*k))
            .cloned()
            .collect::<Vec<_>>();
        for key in names {
            let source = files.remove(&key).unwrap();
            self.bytes += source.len();
            let (name, template) =
                Template::parse(&key, self.origins.remove(&key).unwrap(), source)?;
            if files.contains_key(&name) || self.templates.insert(name.clone(), template).is_some()
            {
                return Err(Error::new(
                    "duplicate",
                    name,
                    "Repeated generic function name.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn specialize(&mut self, edits: &Sources) -> Result<Sources> {
        let mut expanded = edits.clone();
        let mut queue = edits.keys().cloned().collect::<Vec<_>>();
        let mut size = self.bytes;
        for (name, source) in edits {
            if name.contains('<') || self.templates.contains_key(name) {
                return Err(Error::new(
                    "generic",
                    name,
                    "Edit the generic definition in source and reload the project.",
                ));
            }
            size = size.saturating_sub(self.modules.get(name).map_or(0, |m| m.source.len()))
                + source.len();
        }
        while let Some(caller) = queue.pop() {
            let file = self
                .origins
                .get(&caller)
                .map_or_else(|| format!("{caller}.ai"), |o| o.file.clone());
            let prefix = file
                .strip_suffix(".ai")
                .unwrap()
                .split_once('.')
                .map(|pair| pair.0);
            let mut calls = vec![];
            let mut call = false;
            for (line, text) in expanded[&caller].lines().enumerate() {
                for (column, word) in line_words(text).enumerate() {
                    if call && word.contains('<') {
                        let name = match prefix {
                            Some(prefix) if !word.contains('.') => format!("{prefix}.{word}"),
                            _ => word.to_owned(),
                        };
                        calls.push((name, line, column));
                    }
                    call = word == "call";
                }
            }
            for (name, line, column) in calls {
                let origin = self.origins.get(&caller);
                let row = origin.map_or(1, |o| o.line) + line;
                let col = if line == 0 {
                    origin.map_or(1, |o| o.column)
                } else {
                    1
                } + column;
                let error = |msg: String| Error::new("generic", format!("{file}:{row}:{col}"), msg);
                let (base, args) = parts(&name)
                    .ok_or_else(|| error("Expected name<Type> without spaces.".into()))?;
                let template = self
                    .templates
                    .get(base)
                    .ok_or_else(|| error(format!("Unknown generic function {base}.")))?;
                if args.len() != template.variables.len() {
                    return Err(error(format!(
                        "Expected {} type arguments for {base}.",
                        template.variables.len()
                    )));
                }
                let mut instance = template.origin.clone();
                let mut imported = false;
                for (ty, (_, bound)) in args.iter().zip(&template.variables) {
                    if Ty::parse(ty).is_none() {
                        let Some(caller) = origin.filter(|o| o.scope.owners.contains_key(*ty))
                        else {
                            return Err(error(format!(
                                "Unknown type argument {ty}. Import it in the caller."
                            )));
                        };
                        let actual = &caller.scope.owners[*ty];
                        if self
                            .origins
                            .get(&name)
                            .and_then(|o| o.scope.owners.get(*ty))
                            .is_some_and(|old| old != actual)
                        {
                            return Err(error(format!("Ambiguous specialization of {name}.")));
                        }
                        if !instance.scope.owners.contains_key(*ty) {
                            let scope = Arc::make_mut(&mut instance.scope);
                            if !imported {
                                scope.cost += caller.scope.cost;
                                imported = true;
                            }
                            import_argument(scope, &caller.scope, ty)
                                .map_err(|e| error(format!("{ty}: {}", e.message)))?;
                        } else if instance.scope.owners[*ty] != *actual {
                            return Err(error(format!("Conflicting definitions of {ty}.")));
                        }
                    }
                    let scope = &instance.scope;
                    if let Some(bound) = bound
                        && !self.origins.values().any(|o| {
                            o.contract.as_ref() == Some(bound)
                                && o.method.as_ref().is_some_and(|(owner, _)| owner == ty)
                                && Some(&o.file) == scope.owners.get(*ty)
                                && o.scope
                                    .contracts
                                    .get(bound)
                                    .is_some_and(|c| c.file == scope.contracts[bound].file)
                        })
                    {
                        return Err(error(format!("{ty} does not implement {bound}.")));
                    }
                }
                if expanded.contains_key(&name) || self.modules.contains_key(&name) {
                    continue;
                }
                if expanded.len() + self.modules.len() + self.templates.len() >= MAX_MODULES {
                    return Err(error("Too many specialized functions.".into()));
                }
                let scope = &instance.scope;
                size += scope.cost;
                let body = template.instantiate(&args, MAX_BYTES.saturating_sub(size))?;
                size += body.len();
                self.bytes += scope.cost;
                self.origins.insert(name.clone(), instance);
                expanded.insert(name.clone(), body);
                queue.push(name);
            }
        }
        Ok(expanded)
    }
}
