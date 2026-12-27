//! File headers are resolved before function signatures. "use" shares type
//! definitions within a project or library, never file constants or paths.
use super::*;

#[derive(Debug, Default, Clone)]
pub(super) struct Scope {
    pub types: Types,
    pub contracts: BTreeMap<String, Arc<traits::Contract>>,
    pub hidden: BTreeMap<String, BTreeSet<String>>,
    pub owners: BTreeMap<String, String>,
    pub constants: Vec<(String, Value)>,
    pub cost: usize,
}

struct Header<'a> {
    parser: Parser<'a>,
    dependencies: Vec<(String, usize)>,
}

pub(super) fn resolve(
    prefixes: &BTreeMap<String, Arc<str>>,
) -> Result<BTreeMap<String, Arc<Scope>>> {
    let mut pending = BTreeMap::new();
    for (file, raw) in prefixes {
        let mut parser = Parser::tokens(file, raw, 1, 1)?;
        let mut dependencies = vec![];
        let mut seen = BTreeSet::new();
        while parser.peek() == Some("use") {
            parser.take()?;
            let at = parser.pos;
            let name = parser.take()?;
            if !compiler::valid_name(name) || !seen.insert(name) {
                return Err(parser.error(at, "import", "Expected a fresh file name without .ai."));
            }
            let stem = file.strip_suffix(".ai").unwrap();
            let target = match stem.split_once('.') {
                Some((prefix, _)) => format!("{prefix}.{name}.ai"),
                None => format!("{name}.ai"),
            };
            if !prefixes.contains_key(&target) {
                return Err(parser.error(
                    at,
                    "import",
                    format!(
                        "Missing type declarations in {target}. Compile the project directory."
                    ),
                ));
            }
            dependencies.push((target, at));
        }
        pending.insert(
            file.clone(),
            Header {
                parser,
                dependencies,
            },
        );
    }
    // Iterative traversal keeps even a long chain of imports off the Rust stack.
    let mut scopes = BTreeMap::<String, Arc<Scope>>::new();
    let mut total = 0;
    let mut waiting = BTreeMap::<String, Vec<String>>::new();
    let mut indegree = BTreeMap::new();
    let mut ready = vec![];
    for (name, header) in &pending {
        if header.dependencies.is_empty() {
            ready.push(name.clone());
        }
        indegree.insert(name.clone(), header.dependencies.len());
        for (dep, _) in &header.dependencies {
            waiting.entry(dep.clone()).or_default().push(name.clone());
        }
    }
    while let Some(file) = ready.pop() {
        let Header {
            mut parser,
            dependencies,
        } = pending.remove(&file).unwrap();
        let mut scope = Scope::default();
        for (dep, at) in dependencies {
            let imported = &scopes[&dep];
            if imported.types.is_empty() && imported.contracts.is_empty() {
                return Err(parser.error(at, "import", format!("{dep} exports no types.")));
            }
            for (name, definition) in &imported.contracts {
                if scope.owners.contains_key(name)
                    || scope
                        .contracts
                        .get(name)
                        .is_some_and(|old| old.file != definition.file)
                {
                    return Err(parser.error(at, "import", format!("Ambiguous contract {name}.")));
                }
                if scope.contracts.len() >= MAX_DEPTH && !scope.contracts.contains_key(name) {
                    return Err(parser.error(at, "declaration", "At most 32 visible traits."));
                }
                scope.contracts.insert(name.clone(), definition.clone());
            }
            for (name, owner) in &imported.owners {
                if scope.contracts.contains_key(name) {
                    return Err(parser.error(at, "import", format!("Ambiguous type {name}.")));
                }
                if let Some(previous) = scope.owners.get(name) {
                    if previous != owner {
                        return Err(parser.error(
                            at,
                            "import",
                            format!("Ambiguous type {name} from {previous} and {owner}."),
                        ));
                    }
                    continue;
                }
                if scope.owners.len() >= MAX_DEPTH {
                    return Err(parser.error(at, "declaration", "At most 32 visible types."));
                }
                scope.owners.insert(name.clone(), owner.clone());
                if let Some(hidden) = imported.hidden.get(name) {
                    scope.hidden.insert(name.clone(), hidden.clone());
                }
                parser
                    .types
                    .insert(name.clone(), imported.types[name].clone());
            }
        }
        parser.file_declarations(&mut scope)?;
        let mut sources = BTreeSet::from([file.as_str()]);
        sources.extend(scope.owners.values().map(String::as_str));
        sources.extend(scope.contracts.values().map(|c| c.file.as_str()));
        scope.cost = sources.iter().map(|file| prefixes[*file].len()).sum();
        total += scope.cost;
        if total > MAX_BYTES {
            return Err(Error::new(
                "size_limit",
                &file,
                "Expanded type declarations exceed the project size limit.",
            ));
        }
        scope.types = parser.types;
        scopes.insert(file.clone(), Arc::new(scope));
        for dependent in waiting.remove(&file).unwrap_or_default() {
            let count = indegree.get_mut(&dependent).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(dependent);
            }
        }
    }
    if !pending.is_empty() {
        let header = pending.values().next().unwrap();
        let (dep, at) = header
            .dependencies
            .iter()
            .find(|(name, _)| pending.contains_key(name))
            .unwrap();
        return Err(header.parser.error(
            *at,
            "import_cycle",
            format!("Circular type imports involving {dep}."),
        ));
    }
    Ok(scopes)
}

impl Parser<'_> {
    fn file_declarations(&mut self, scope: &mut Scope) -> Result<()> {
        while self.peek().is_some() {
            let at = self.pos;
            let op = self.take()?;
            if matches!(op, "trait" | "interface") {
                self.declare_contract(at, scope)?;
                continue;
            }
            if op != "const" {
                if self
                    .peek()
                    .is_some_and(|name| scope.contracts.contains_key(name))
                {
                    return Err(self.error(at, "declaration", "A trait already uses this name."));
                }
                self.declare(op, at, scope)?;
                scope
                    .owners
                    .insert(self.words[at + 1].text.to_owned(), self.file.clone());
                continue;
            }
            let name = self.name()?;
            let value = self.expr(&|_| None, 0)?;
            if self.pos != at + 3 || !self.rows.is_empty() || value.is_string() {
                return Err(self.error(at, "constant", "File constants need scalar literals."));
            }
            if scope.constants.len() >= MAX_ROWS {
                return Err(self.error(at, "row_limit", "Too many file constants."));
            }
            scope
                .constants
                .push((self.path(at), json!(["@const", name, value])));
        }
        Ok(())
    }

    pub(super) fn include_scope(&mut self, origin: &units::Origin) -> Result<()> {
        self.scope = origin.scope.clone();
        self.types = self.scope.types.clone();
        for (path, row) in &self.scope.constants {
            self.locations.push(path.clone());
            self.rows.push(row.clone());
        }
        self.method = origin.method.clone();
        if let Some((owner, method)) = &origin.method {
            if let Some(contract) = &origin.contract {
                let spec =
                    self.scope.contracts.get(contract).ok_or_else(|| {
                        self.error(0, "trait", format!("Unknown trait {contract}."))
                    })?;
                if !spec.methods.contains_key(method) || origin.private {
                    return Err(self.error(
                        0,
                        "trait",
                        format!("Expected a public method declared by {contract}, got {method}."),
                    ));
                }
            }
            let fields = self.types.get(owner).and_then(Definition::fields);
            if self.scope.owners.get(owner) != Some(&origin.file) || fields.is_none() {
                return Err(self.error(
                    0,
                    "impl",
                    format!("Declare class or struct {owner} in the same file as its impl."),
                ));
            }
            if fields.unwrap().iter().any(|(key, _)| key == method) {
                return Err(self.error(
                    0,
                    "method",
                    format!("{owner}.{method} is already a field."),
                ));
            }
            if method != "new" {
                self.inputs["self"] = json!("json");
                self.params.push("self".into());
                self.named_inputs.insert("self".into(), owner.clone());
                self.expect_type(0, owner, &json!("self"))?;
            }
        }
        Ok(())
    }
}
