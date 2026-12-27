//! Interfaces and traits use the same static method contracts.
use super::*;

#[derive(Debug)]
pub(super) struct Contract {
    pub file: String,
    pub methods: BTreeMap<String, Requirement>,
}
#[derive(Debug, serde::Serialize)]
pub(super) struct Requirement {
    args: Vec<String>,
    result: String,
}

impl Parser<'_> {
    // Reject incompatible edits at the declaration before checking dependents.
    pub(super) fn check_trait_header(&self, origin: &units::Origin) -> Result<()> {
        let (Some(contract), Some((owner, method))) = (&origin.contract, &origin.method) else {
            return Ok(());
        };
        let required = &self.scope.contracts[contract].methods[method];
        let args = self.params.iter().skip(1).map(|name| {
            self.named_inputs.get(name).map_or_else(
                || self.inputs[name].as_str().expect("typed parameter"),
                String::as_str,
            )
        });
        let result = self
            .named_output
            .as_deref()
            .or_else(|| self.declared.map(|ty| ty.name()));
        if !args.eq(required.args.iter().map(String::as_str))
            || result.is_some_and(|ty| ty != required.result)
        {
            return Err(self.error(
                0,
                "trait",
                format!(
                    "{owner}.{method} must match {contract}.{method} ({}) -> {}.",
                    required.args.join(", "),
                    required.result
                ),
            ));
        }
        Ok(())
    }

    pub(super) fn declare_contract(&mut self, at: usize, scope: &mut sharing::Scope) -> Result<()> {
        let name = self.name()?;
        if matches!(
            name,
            "fn" | "end" | "impl" | "trait" | "interface" | "class" | "use" | "private" | "public"
        ) || self.types.contains_key(name)
            || scope.contracts.contains_key(name)
            || scope.contracts.len() >= MAX_DEPTH
        {
            return Err(self.error(
                at,
                "trait",
                "Expected a fresh trait name. At most 32 visible traits.",
            ));
        }
        let mut methods = BTreeMap::new();
        while self.peek() == Some("fn") {
            self.take()?;
            let method = self.take()?;
            if !compiler::valid_name(method)
                || matches!(method, "fn" | "end" | "new")
                || methods.contains_key(method)
            {
                return Err(self.error(
                    self.pos - 1,
                    "trait",
                    "Expected a unique instance method name.",
                ));
            }
            let mut args = vec![];
            let mut params = BTreeSet::new();
            while let Some(ty) = self.peek().filter(|ty| storage(&self.types, ty).is_some()) {
                self.take()?;
                let param = self.name()?;
                if param == "self" || !params.insert(param) || params.len() >= MAX_INPUTS {
                    return Err(self.error(
                        self.pos - 1,
                        "trait",
                        "Invalid or repeated trait parameter. self is implicit.",
                    ));
                }
                args.push(ty.to_owned());
            }
            if self.take()? != "->" {
                return Err(self.error(
                    self.pos - 1,
                    "trait",
                    "End each method signature with -> TYPE.",
                ));
            }
            let result = self.take()?;
            if storage(&self.types, result).is_none() {
                return Err(self.error(
                    self.pos - 1,
                    "trait",
                    format!("Unknown result type {result}."),
                ));
            }
            methods.insert(
                method.to_owned(),
                Requirement {
                    args,
                    result: result.to_owned(),
                },
            );
        }
        if methods.is_empty() || self.take()? != "end" {
            return Err(self.error(
                at,
                "trait",
                "Declare at least one fn signature and close the trait with end.",
            ));
        }
        scope.contracts.insert(
            name.into(),
            Arc::new(Contract {
                file: self.file.clone(),
                methods,
            }),
        );
        Ok(())
    }
}

impl Project {
    pub(super) fn check_entry(&self, name: &str) -> Result<()> {
        if self.origins.get(name).is_some_and(|o| o.private) {
            return Err(Error::new("private", name, format!("{name} is private.")));
        }
        Ok(())
    }

    // Check complete implementations against the candidate program. A failed
    // body or signature edit never replaces a previously valid implementation.
    pub(super) fn check_contracts(&self, staged: &BTreeMap<String, Module>) -> Result<()> {
        let mut checked = BTreeSet::new();
        for name in staged.keys() {
            let Some(origin) = self.origins.get(name) else {
                continue;
            };
            let (Some(contract), Some((owner, _))) = (&origin.contract, &origin.method) else {
                continue;
            };
            let prefix = name.rsplit_once('.').unwrap().0;
            if !checked.insert((prefix, contract)) {
                continue;
            }
            let spec = &origin.scope.contracts[contract];
            for (method, required) in &spec.methods {
                let key = format!("{prefix}.{method}");
                let error = |o: &units::Origin, msg: String| {
                    Error::new("trait", format!("{}:{}:{}", o.file, o.line, o.column), msg)
                };
                let Some(decl) = self
                    .origins
                    .get(&key)
                    .filter(|o| o.file == origin.file && o.contract.as_ref() == Some(contract))
                else {
                    return Err(error(
                        origin,
                        format!("Missing {owner}.{method} in impl {contract} for {owner}."),
                    ));
                };
                let implementation = staged
                    .get(&key)
                    .or_else(|| self.modules.get(&key))
                    .expect("linked method");
                // Methods without a return annotation now have an inferred result.
                if implementation.function.result_name() != required.result {
                    return Err(error(
                        decl,
                        format!(
                            "{key} must match {contract}.{method} ({}) -> {}.",
                            required.args.join(", "),
                            required.result
                        ),
                    ));
                }
            }
        }
        Ok(())
    }
}
