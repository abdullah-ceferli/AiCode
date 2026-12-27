//! Checked JSON trees and I/O. Both backends use this implementation.
#[path = "contracts.rs"]
pub(crate) mod contracts;
use crate::data::{Atom, Collection, Ty};
use crate::engine::{Budget, Registers, Slot, runtime};
use crate::{Error, MAX_DEPTH, Result, parse_json};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Extra {
    Fetch,
    Post,
    Http,
    Tcp,
    Udp,
    Exec,
    Query,
    Read,
    Load,
    Exists,
    Write,
    Save,
    Append,
    Parse,
    Dump,
    Cast,
    Wrap,
    Absent,
    Present,
    Unwrap,
    Object,
    Array,
    Len,
    Get,
    Has,
    Keys,
    Put,
    Push,
    Del,
}

// Account for the complete subtree on every deep copy. Enforce depth before
// cloning so a user cannot grow a tree without bound by inserting it into itself.
pub(crate) fn charge(
    v: &Value,
    depth: usize,
    b: &mut Budget,
    path: &impl Fn() -> String,
) -> Result<()> {
    if depth >= MAX_DEPTH && (v.is_array() || v.is_object()) {
        return Err(Error::new(
            "json_depth",
            path(),
            "At most 32 nested JSON containers.",
        ));
    }
    match v {
        Value::Object(m) => {
            b.input_items(m.len(), path)?;
            for (key, value) in m {
                b.input_text(key.len(), path)?;
                charge(value, depth + 1, b, path)?;
            }
        }
        Value::Array(a) => {
            b.input_items(a.len(), path)?;
            for value in a {
                charge(value, depth + 1, b, path)?;
            }
        }
        Value::String(s) => b.input_text(s.len(), path)?,
        Value::Number(n) if !n.is_i64() && !n.is_f64() => {
            return Err(Error::new(
                "input_type",
                path(),
                "JSON integer exceeds signed 64-bit range.",
            ));
        }
        _ => {}
    }
    Ok(())
}

fn wrong(pc: usize, expected: &str) -> Error {
    runtime(pc, "type", format!("Expected a JSON {expected}."))
}
fn parse(text: &str, b: &mut Budget, pc: usize) -> Result<Collection> {
    let doc = parse_json(text).map_err(|e| runtime(pc, e.code, e.message))?;
    charge(&doc, 0, b, &|| format!("/code/{pc}"))?;
    Ok(Collection::Json(doc))
}

impl Collection {
    fn doc(&self) -> &Value {
        let Self::Json(v) = self else {
            unreachable!("checked json")
        };
        v
    }
    fn doc_mut(&mut self) -> &mut Value {
        let Self::Json(v) = self else {
            unreachable!("checked json")
        };
        v
    }
    pub fn array_len(&self, pc: usize) -> Result<i64> {
        self.doc()
            .as_array()
            .map(|v| v.len() as i64)
            .ok_or_else(|| wrong(pc, "array"))
    }
}

impl Registers {
    fn snapshot(&self, s: Slot, depth: usize, b: &mut Budget, pc: usize) -> Result<Value> {
        let path = || format!("/code/{pc}");
        if s.ty == Ty::Json {
            let v = self.lists[s.id].doc();
            charge(v, depth, b, &path)?;
            return Ok(v.clone());
        }
        let value = if s.ty.collection() {
            self.lists[s.id].clone().json()
        } else {
            self.atom(s).json()
        };
        charge(&value, depth, b, &path)?;
        Ok(value)
    }

    pub fn json_item(
        &mut self,
        dst: Slot,
        id: usize,
        i: usize,
        b: &mut Budget,
        pc: usize,
    ) -> Result<()> {
        let value = &self.lists[id].doc()[i];
        charge(value, 0, b, &|| format!("/code/{pc}"))?;
        self.lists[dst.id] = Collection::Json(value.clone());
        Ok(())
    }

    pub fn extra(
        &mut self,
        op: Extra,
        x: Slot,
        a: Slot,
        other: Option<Slot>,
        b: &mut Budget,
        pc: usize,
    ) -> Result<()> {
        use Extra::*;
        match op {
            Exec | Query => {
                let (sql, params) = if matches!(op, Exec) {
                    (x, a)
                } else {
                    (a, other.unwrap())
                };
                let params = self.snapshot(params, 0, b, pc)?;
                let text = &self.strings[sql.id];
                b.text(pc, text.len())?;
                let result = b.io.sql(&b.access, text, params, matches!(op, Query), pc)?;
                if matches!(op, Query) {
                    charge(&result, 0, b, &|| format!("/code/{pc}"))?;
                    self.lists[x.id] = Collection::Json(result);
                }
            }
            Fetch | Post | Http => {
                let opts = match op {
                    Fetch => json!({}),
                    Post => json!({"method":"POST","json":self.snapshot(other.unwrap(),0,b,pc)?}),
                    _ => self.snapshot(other.unwrap(), 0, b, pc)?,
                };
                let value = b.http(&self.strings[a.id], opts, pc)?;
                charge(&value, 0, b, &|| format!("/code/{pc}"))?;
                self.lists[x.id] = Collection::Json(value);
            }
            Tcp | Udp => {
                self.strings[x.id] = Arc::from(b.exchange(
                    &self.strings[a.id],
                    &self.strings[other.unwrap().id],
                    matches!(op, Udp),
                    pc,
                )?);
            }
            Object => self.lists[x.id] = Collection::Json(json!({})),
            Array => self.lists[x.id] = Collection::Json(json!([])),
            Read | Load | Exists => {
                let (path, present) = b.data_path(pc, &self.strings[a.id])?;
                if matches!(op, Exists) {
                    self.r[x.id] = i64::from(present);
                } else {
                    if !present {
                        return Err(runtime(pc, "file_missing", "File does not exist."));
                    }
                    let text = b.read_data(pc, &path)?;
                    if matches!(op, Read) {
                        self.strings[x.id] = Arc::from(text);
                    } else {
                        self.lists[x.id] = parse(&text, b, pc)?;
                    }
                }
            }
            Save | Write | Append => {
                b.allow_file_write(pc)?;
                let (path, present) = b.data_path(pc, &self.strings[x.id])?;
                if matches!(op, Save) {
                    let text = self.snapshot(a, 0, b, pc)?.to_string();
                    b.write_data(pc, &path, &text)?;
                } else if matches!(op, Append) && present {
                    let mut text = b.read_data(pc, &path)?;
                    text.push_str(&self.strings[a.id]);
                    b.write_data(pc, &path, &text)?;
                } else {
                    b.write_data(pc, &path, &self.strings[a.id])?;
                }
            }
            Parse => {
                b.text(pc, self.strings[a.id].len())?;
                self.lists[x.id] = parse(&self.strings[a.id], b, pc)?;
            }
            Dump => {
                let text = self.snapshot(a, 0, b, pc)?.to_string();
                b.text(pc, text.len())?;
                self.strings[x.id] = Arc::from(text);
            }
            Absent => self.lists[x.id] = Collection::Json(Value::Null),
            Present => self.r[x.id] = i64::from(!self.lists[a.id].doc().is_null()),
            Unwrap if self.lists[a.id].doc().is_null() => {
                return Err(runtime(pc, "none", "Cannot unwrap a missing value."));
            }
            Wrap | Cast | Unwrap => {
                if x.ty == Ty::Json {
                    self.lists[x.id] = Collection::Json(self.snapshot(a, 0, b, pc)?);
                    return Ok(());
                }
                let v = self.lists[a.id].doc();
                if x.ty.collection() {
                    self.lists[x.id] = Collection::input(v, x.ty, b, &format!("code/{pc}"))?;
                } else {
                    let atom = Atom::input(v, Some(x.ty), b, || format!("/code/{pc}"))?;
                    self.assign(x, atom);
                }
            }
            Len => {
                self.r[x.id] = match self.lists[a.id].doc() {
                    Value::Object(m) => m.len() as i64,
                    Value::Array(v) => v.len() as i64,
                    Value::String(s) => {
                        b.text(pc, s.len())?;
                        s.chars().count() as i64
                    }
                    _ => return Err(wrong(pc, "container or string")),
                };
            }
            Get => {
                let key = other.unwrap();
                let doc = self.lists[a.id].doc();
                let v = if key.ty == Ty::Str {
                    let k = &self.strings[key.id];
                    b.text(pc, k.len())?;
                    doc.as_object()
                        .ok_or_else(|| wrong(pc, "object"))?
                        .get(k.as_ref())
                        .ok_or_else(|| runtime(pc, "missing_key", "JSON key is absent."))?
                } else {
                    let xs = doc.as_array().ok_or_else(|| wrong(pc, "array"))?;
                    usize::try_from(self.r[key.id])
                        .ok()
                        .and_then(|i| xs.get(i))
                        .ok_or_else(|| runtime(pc, "bounds", "JSON index out of bounds."))?
                };
                charge(v, 0, b, &|| format!("/code/{pc}"))?;
                self.lists[x.id] = Collection::Json(v.clone());
            }
            Has => {
                let k = &self.strings[other.unwrap().id];
                b.text(pc, k.len())?;
                self.r[x.id] = i64::from(
                    self.lists[a.id]
                        .doc()
                        .as_object()
                        .ok_or_else(|| wrong(pc, "object"))?
                        .contains_key(k.as_ref()),
                );
            }
            Keys => {
                let map = self.lists[a.id]
                    .doc()
                    .as_object()
                    .ok_or_else(|| wrong(pc, "object"))?;
                b.items(pc, map.len())?;
                let mut keys = Vec::with_capacity(map.len());
                for k in map.keys() {
                    b.text(pc, k.len())?;
                    keys.push(Arc::from(k.as_str()));
                }
                self.lists[x.id] = Collection::Strings(keys);
            }
            Del => {
                let k = &self.strings[a.id];
                b.text(pc, k.len())?;
                self.lists[x.id]
                    .doc_mut()
                    .as_object_mut()
                    .ok_or_else(|| wrong(pc, "object"))?
                    .remove(k.as_ref());
            }
            Push => {
                b.items(pc, 1)?;
                let v = self.snapshot(a, 1, b, pc)?;
                self.lists[x.id]
                    .doc_mut()
                    .as_array_mut()
                    .ok_or_else(|| wrong(pc, "array"))?
                    .push(v);
            }
            Put => {
                let v = self.snapshot(other.unwrap(), 1, b, pc)?;
                let doc = self.lists[x.id].doc_mut();
                if a.ty == Ty::Str {
                    let k = &self.strings[a.id];
                    b.text(pc, k.len())?;
                    let m = doc.as_object_mut().ok_or_else(|| wrong(pc, "object"))?;
                    if !m.contains_key(k.as_ref()) {
                        b.items(pc, 1)?;
                    }
                    m.insert(k.to_string(), v);
                } else {
                    let xs = doc.as_array_mut().ok_or_else(|| wrong(pc, "array"))?;
                    let dst = usize::try_from(self.r[a.id])
                        .ok()
                        .and_then(|i| xs.get_mut(i))
                        .ok_or_else(|| runtime(pc, "bounds", "JSON index out of bounds."))?;
                    *dst = v;
                }
            }
        }
        Ok(())
    }
}

/// Only recoverable application errors cross a catch boundary. In particular,
/// host permissions, resource limits and SQL failures must abort the run.
pub(crate) fn caught(
    error: Error,
    locations: &[impl AsRef<str>],
    b: &mut Budget,
    pc: usize,
) -> Result<Collection> {
    if !matches!(
        error.code,
        "thrown"
            | "none"
            | "zero_divisor"
            | "overflow"
            | "assertion"
            | "negative_range"
            | "precision"
            | "domain"
            | "non_finite"
            | "bounds"
            | "missing_key"
            | "invalid_json"
            | "type"
            | "input_type"
            | "file_missing"
            | "file_io"
            | "encoding"
            | "network"
            | "url"
            | "http_options"
            | "address"
    ) {
        return Err(error);
    }
    let value = crate::locate(error, locations).to_json();
    charge(&value, 0, b, &|| format!("/code/{pc}"))?;
    Ok(Collection::Json(value))
}
