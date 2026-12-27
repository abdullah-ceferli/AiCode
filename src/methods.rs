//! Resolve member expressions while parsing prefix arguments. Methods lower
//! to ordinary checked calls. Instance calls insert the receiver in slot zero.
use super::*;

#[derive(Clone)]
pub(super) struct Signature {
    pub arity: usize,
    pub asynchronous: bool,
    pub typed_args: Vec<(usize, String)>,
    pub result: Option<(String, String)>,
    pub method_file: Option<String>,
    private_to: Option<(String, Option<String>)>,
}

impl Signature {
    pub fn new(arity: usize, result: Option<&str>, origin: Option<&units::Origin>) -> Self {
        let result =
            result.and_then(|ty| Some((ty.to_owned(), origin?.scope.owners.get(ty)?.clone())));
        let method_file = origin
            .filter(|o| o.method.is_some())
            .map(|o| o.file.clone());
        Self {
            arity,
            asynchronous: origin.is_some_and(|o| o.asynchronous),
            typed_args: vec![],
            result,
            method_file,
            private_to: origin
                .filter(|o| o.private)
                .map(|o| (o.file.clone(), o.method.as_ref().map(|(ty, _)| ty.clone()))),
        }
    }
}

impl Parser<'_> {
    pub(super) fn check_key(&self, at: usize, object: &Value, key: &Value) -> Result<()> {
        if let Some(ty) = self.known(object)
            && !self.inside(&ty)
            && let Some(private) = self.scope.hidden.get(&ty)
            && key
                .get("str")
                .and_then(Value::as_str)
                .is_none_or(|k| private.contains(k))
        {
            return Err(self.error(
                at,
                "private",
                format!("Use a public field or method of {ty}."),
            ));
        }
        Ok(())
    }
    pub(super) fn inside(&self, ty: &str) -> bool {
        self.method.as_ref().is_some_and(|(owner, _)| owner == ty)
            && self.scope.owners.get(ty) == Some(&self.file)
    }
    pub(super) fn known(&self, value: &Value) -> Option<String> {
        let name = value.as_str()?;
        self.known_name(name).map(str::to_owned)
    }
    fn known_name(&self, name: &str) -> Option<&str> {
        self.bindings
            .get(name)
            .or_else(|| self.named_inputs.get(name))
            .map(String::as_str)
    }
    pub(super) fn remember(&mut self, value: &Value, ty: &str) {
        if self.types.contains_key(ty)
            && let Some(name) = value.as_str()
        {
            self.bindings.insert(name.to_owned(), ty.to_owned());
        }
    }

    pub(super) fn bind_local(&mut self, name: &str, value: &Value, start: usize) {
        if self.types.is_empty() {
            return;
        }
        let ty = if self.words[start].text == "as" {
            self.types
                .get_key_value(self.words[start + 1].text)
                .map(|(k, _)| k.clone())
        } else {
            self.known(value)
        };
        if let Some(ty) = ty {
            self.bindings.insert(name.to_owned(), ty);
            if let Some(block) = self.blocks.last_mut() {
                block.push(name.to_owned());
            }
        }
    }

    pub(super) fn invoke(
        &mut self,
        at: usize,
        name: String,
        receiver: Option<Value>,
        signatures: &Signatures<'_>,
        depth: usize,
    ) -> Result<Value> {
        let signature = signatures(&name).ok_or_else(|| {
            self.error(
                at + usize::from(self.words[at].text == "call"),
                "function",
                format!("Missing {name}.ai. Compile the project directory to use call."),
            )
        })?;
        if let Some((file, owner)) = &signature.private_to
            && (file != &self.file || owner.as_ref().is_some_and(|ty| !self.inside(ty)))
        {
            return Err(self.error(at, "private", format!("{name} is private.")));
        }
        let mut remaining = signature.arity;
        let dst = self.temp();
        let mut row = vec![json!("call"), dst.clone()];
        if let Some(value) = receiver {
            remaining = remaining
                .checked_sub(1)
                .ok_or_else(|| self.error(at, "method", "Expected an instance method."))?;
            row.push(value);
        }
        for _ in 0..remaining {
            row.push(self.expr(signatures, depth + 1)?);
        }
        for (i, expected) in &signature.typed_args {
            if let Some(actual) = self.known(&row[*i + 2])
                && actual != *expected
            {
                return Err(self.error(
                    at,
                    "generic",
                    format!("Expected {expected}, got {actual}."),
                ));
            }
        }
        self.calls.insert(self.rows.len(), name);
        self.emit(at, Value::Array(row))?;
        if let Some((ty, file)) = signature.result
            && self.scope.owners.get(&ty) == Some(&file)
        {
            self.remember(&dst, &ty);
        }
        Ok(dst)
    }

    pub(super) fn method_target(
        &self,
        ty: &str,
        key: &str,
        signatures: &Signatures<'_>,
    ) -> Option<String> {
        let target = match &self.namespace {
            Some(prefix) => format!("{prefix}.{ty}.{key}"),
            None => format!("{ty}.{key}"),
        };
        let file = signatures(&target)?.method_file?;
        (self.scope.owners.get(ty) == Some(&file)).then_some(target)
    }

    pub(super) fn dotted(
        &mut self,
        word: &str,
        at: usize,
        signatures: &Signatures<'_>,
        depth: usize,
    ) -> Result<Value> {
        let (base, key) = word.split_once('.').unwrap();
        let (ty, receiver) = if self.types.contains_key(base) {
            (base.to_owned(), None)
        } else {
            if self.aliases.iter().any(|(alias, _)| *alias == base) {
                return Err(self.error(at, "method", "Use an explicit type for stream elements."));
            }
            let ty = self.known_name(base).ok_or_else(|| {
                self.error(
                    at,
                    "method",
                    format!("Unknown receiver {base}. Use a typed parameter or constructor."),
                )
            })?;
            (ty.to_owned(), Some(json!(base)))
        };
        if let Some(target) = self.method_target(&ty, key, signatures) {
            if key == "new" && receiver.is_some() {
                return Err(self.error(at, "constructor", "Call new on the type."));
            }
            return self.invoke(at, target, receiver, signatures, depth);
        }
        if key == "new" && receiver.is_none() && matches!(self.types[&ty], Definition::Class(_)) {
            return self.construct(&ty, at, signatures, depth);
        }
        self.member(&ty, key, receiver, at, signatures, depth)
    }
}
