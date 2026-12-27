//! Compact type declarations and compact constructor/member syntax.
use super::*;

impl Parser<'_> {
    pub(super) fn declare(
        &mut self,
        op: &str,
        at: usize,
        scope: &mut sharing::Scope,
    ) -> Result<()> {
        let name = self.name()?;
        if matches!(
            name,
            "fn" | "type" | "enum" | "struct" | "make" | "end" | "const"
        ) || self.types.contains_key(name)
            || (op == "class" && matches!(name, "use" | "impl" | "class" | "self"))
        {
            return Err(self.error(at + 1, "declaration", "Expected a fresh type name."));
        }
        // With definitions in dependency order this also bounds validation depth.
        if self.types.len() >= MAX_DEPTH {
            return Err(self.error(at, "declaration", "At most 32 named types per file."));
        }
        let def = match op {
            "type" => {
                let base = self.take()?;
                if Ty::parse(base).is_none() {
                    return Err(self.error(
                        at + 2,
                        "declaration",
                        "An alias needs a built-in type.",
                    ));
                }
                Definition::Alias(base.to_owned())
            }
            "struct" | "class" | "enum" => {
                let mut names = BTreeSet::new();
                let mut fields = vec![];
                while self.peek() != Some("end") {
                    let private =
                        self.peek() == Some("private") && !self.types.contains_key("private");
                    if op != "enum"
                        && (private
                            || (self.peek() == Some("public")
                                && !self.types.contains_key("public")))
                    {
                        self.take()?;
                    }
                    let ty = if op != "enum" {
                        let ty = self.take()?;
                        if storage(&self.types, ty).is_none() {
                            return Err(self.error(
                                self.pos - 1,
                                "declaration",
                                format!("Declare {ty} before using it in {name}."),
                            ));
                        }
                        Some(ty)
                    } else {
                        None
                    };
                    let member = self.take()?;
                    if !compiler::valid_name(member)
                        || matches!(member, "end" | "fn" | "enum" | "struct" | "const")
                        || (op == "class" && member == "new")
                        || !names.insert(member.to_owned())
                    {
                        return Err(self.error(
                            self.pos - 1,
                            "declaration",
                            format!("Invalid or repeated member of {name}."),
                        ));
                    }
                    if let Some(ty) = ty {
                        if private {
                            scope
                                .hidden
                                .entry(name.to_owned())
                                .or_default()
                                .insert(member.to_owned());
                        }
                        fields.push((member.to_owned(), ty.to_owned()));
                    }
                }
                self.take()?;
                if names.is_empty() {
                    return Err(self.error(
                        at,
                        "declaration",
                        "Declare at least one field or variant.",
                    ));
                }
                if op == "enum" {
                    Definition::Enum(names)
                } else if op == "class" {
                    Definition::Class(fields)
                } else {
                    Definition::Struct(fields)
                }
            }
            _ => {
                return Err(self.error(
                    at,
                    "declaration",
                    "Expected type, class, struct, enum or const.",
                ));
            }
        };
        self.types.insert(name.to_owned(), def);
        Ok(())
    }

    pub(super) fn expect_type(&mut self, at: usize, ty: &str, value: &Value) -> Result<()> {
        let base = storage(&self.types, ty).expect("resolved type");
        let check = matches!(
            self.types.get(ty),
            Some(Definition::Struct(_) | Definition::Class(_) | Definition::Enum(_))
        );
        self.emit(at, json!(["@expect", value, base.name(), ty, check]))
    }

    pub(super) fn make(
        &mut self,
        at: usize,
        signatures: &Signatures<'_>,
        depth: usize,
    ) -> Result<Value> {
        let ty = self.take()?;
        self.construct(ty, at, signatures, depth)
    }

    pub(super) fn construct(
        &mut self,
        ty: &str,
        at: usize,
        signatures: &Signatures<'_>,
        depth: usize,
    ) -> Result<Value> {
        if self.scope.hidden.contains_key(ty) && !self.inside(ty) {
            return Err(self.error(
                at,
                "private",
                format!("Private fields of {ty} require a public constructor."),
            ));
        }
        if matches!(self.types.get(ty), Some(Definition::Class(_)))
            && self.method_target(ty, "new", signatures).is_some()
            && !self.inside(ty)
        {
            return Err(self.error(
                at,
                "constructor",
                format!("Use {ty}.new to construct this class."),
            ));
        }
        let Some(fields) = self.types.get(ty).and_then(Definition::fields) else {
            return Err(self.error(
                at + 1,
                "struct",
                "Expected a declared class or struct after make.",
            ));
        };
        let count = fields.len();
        let dst = self.temp();
        self.emit(at, json!(["new", dst, "object"]))?;
        for i in 0..count {
            let fields = self.types[ty].fields().unwrap();
            let (name, field_ty) = fields[i].clone();
            let pos = self.pos;
            let arg = self.expr(signatures, depth + 1)?;
            self.expect_type(pos, &field_ty, &arg)?;
            self.emit(pos, json!(["put",dst,{"str":name},arg]))?;
        }
        self.remember(&dst, ty);
        Ok(dst)
    }

    pub(super) fn member(
        &mut self,
        ty: &str,
        key: &str,
        receiver: Option<Value>,
        at: usize,
        signatures: &Signatures<'_>,
        depth: usize,
    ) -> Result<Value> {
        if self
            .scope
            .hidden
            .get(ty)
            .is_some_and(|fields| fields.contains(key))
            && !self.inside(ty)
        {
            return Err(self.error(at, "private", format!("{ty}.{key} is private.")));
        }
        let field_ty = match &self.types[ty] {
            Definition::Enum(variants) => {
                if receiver.is_some() || !variants.contains(key) {
                    return Err(self.error(at, "variant", format!("Unknown variant {ty}.{key}.")));
                }
                return Ok(json!({"str":key}));
            }
            Definition::Struct(fields) | Definition::Class(fields) => {
                let Some((_, field_ty)) = fields.iter().find(|(name, _)| name == key) else {
                    return Err(self.error(
                        at,
                        "field",
                        format!("Unknown field or method {ty}.{key}."),
                    ));
                };
                field_ty.clone()
            }
            Definition::Alias(_) => {
                return Err(self.error(at, "field", "Aliases have no members."));
            }
        };
        let base = storage(&self.types, &field_ty).unwrap();
        let arg = match receiver {
            Some(v) => v,
            None => self.expr(signatures, depth + 1)?,
        };
        // Read-only parameters have already been validated at function entry.
        if !arg
            .as_str()
            .is_some_and(|name| self.named_inputs.get(name).is_some_and(|t| t == ty))
        {
            self.expect_type(at, ty, &arg)?;
        }
        let value = self.temp();
        self.emit(at, json!(["get",value,arg,{"str":key}]))?;
        if base == Ty::Json {
            self.remember(&value, &field_ty);
            return Ok(value);
        }
        let dst = self.temp();
        self.emit(at, json!(["as", dst, base.name(), value]))?;
        Ok(dst)
    }
}
