//! Structural types share their JSON representation with files, HTTP and SQL.
//! Definitions only refer to previously declared types, so validation is acyclic.
use crate::Result;
use crate::data::{Atom, Collection, Ty};
use crate::engine::{Budget, Registers, Slot, runtime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Definition {
    Alias(String),
    Enum(BTreeSet<String>),
    Struct(Vec<(String, String)>),
    Class(Vec<(String, String)>),
}

impl Definition {
    pub fn fields(&self) -> Option<&[(String, String)]> {
        match self {
            Self::Struct(fields) | Self::Class(fields) => Some(fields),
            _ => None,
        }
    }
}

pub(crate) type Types = BTreeMap<String, Definition>;

pub(crate) fn storage(types: &Types, name: &str) -> Option<Ty> {
    match types.get(name) {
        Some(Definition::Enum(_)) => Some(Ty::Str),
        Some(Definition::Struct(_) | Definition::Class(_)) => Some(Ty::Json),
        Some(Definition::Alias(ty)) => Ty::parse(ty),
        None => Ty::parse(name),
    }
}

fn variant(
    options: &BTreeSet<String>,
    value: &str,
    name: &str,
    b: &mut Budget,
    pc: usize,
) -> Result<()> {
    b.text(pc, value.len())?;
    if !options.contains(value) {
        return Err(runtime(
            pc,
            "variant",
            format!("Unknown variant of {name}."),
        ));
    }
    Ok(())
}

fn validate(types: &Types, name: &str, value: &Value, b: &mut Budget, pc: usize) -> Result<()> {
    match types.get(name) {
        Some(Definition::Struct(fields) | Definition::Class(fields)) => {
            let object = value
                .as_object()
                .ok_or_else(|| runtime(pc, "struct", format!("Expected an object for {name}.")))?;
            b.items(pc, fields.len())?;
            for (field, ty) in fields {
                let child = object
                    .get(field)
                    .ok_or_else(|| runtime(pc, "field", format!("Missing {name}.{field}.")))?;
                validate(types, ty, child, b, pc).map_err(|mut e| {
                    e.message = format!("{name}.{field} ({ty}) — {}", e.message);
                    e
                })?;
            }
            if object.len() != fields.len() {
                return Err(runtime(pc, "field", format!("Unexpected field in {name}.")));
            }
        }
        Some(Definition::Enum(options)) => {
            let text = value
                .as_str()
                .ok_or_else(|| runtime(pc, "variant", format!("Expected a string for {name}.")))?;
            variant(options, text, name, b, pc)?;
        }
        _ => {
            let ty = storage(types, name).expect("checked field type");
            // JSON subtrees were checked at input or construction. Other
            // fields use exactly the same conversion rules as a typed input.
            if ty != Ty::Json {
                if ty.collection() {
                    Collection::input(value, ty, b, &format!("code/{pc}"))?;
                } else {
                    Atom::input(value, Some(ty), b, || format!("/code/{pc}"))?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn check(
    types: &Types,
    name: &str,
    s: &Registers,
    slot: Slot,
    b: &mut Budget,
    pc: usize,
) -> Result<()> {
    match &types[name] {
        Definition::Enum(options) => variant(options, &s.strings[slot.id], name, b, pc),
        Definition::Struct(_) | Definition::Class(_) => {
            validate(types, name, s.lists[slot.id].doc(), b, pc)
        }
        Definition::Alias(_) => unreachable!("aliases are checked statically"),
    }
}
