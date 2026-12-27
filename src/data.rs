//! Checked numeric conversions and flat collections shared by the VM and native programs.
use crate::engine::{Binary, Budget, Registers, Slot, runtime};
use crate::{Error, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Ints,
    Floats,
    Bools,
    Strs,
    Dict,
    IntDict,
    FloatDict,
    BoolDict,
    StrDict,
    Json,
}

impl Ty {
    pub const ALL: [Self; 14] = [
        Self::Int,
        Self::Float,
        Self::Bool,
        Self::Str,
        Self::Ints,
        Self::Floats,
        Self::Bools,
        Self::Strs,
        Self::Dict,
        Self::IntDict,
        Self::FloatDict,
        Self::BoolDict,
        Self::StrDict,
        Self::Json,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ty| ty.name() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Str => "str",
            Self::Ints => "ints",
            Self::Floats => "floats",
            Self::Bools => "bools",
            Self::Strs => "strs",
            Self::Dict => "dict",
            Self::IntDict => "dict:int",
            Self::FloatDict => "dict:float",
            Self::BoolDict => "dict:bool",
            Self::StrDict => "dict:str",
            Self::Json => "json",
        }
    }
    pub fn numeric(self) -> bool {
        matches!(self, Self::Int | Self::Float)
    }
    pub fn list(self) -> bool {
        matches!(self, Self::Ints | Self::Floats | Self::Strs | Self::Bools)
    }
    pub fn dict(self) -> bool {
        matches!(
            self,
            Self::Dict | Self::IntDict | Self::FloatDict | Self::BoolDict | Self::StrDict
        )
    }
    pub fn collection(self) -> bool {
        self.list() || self.dict() || self == Self::Json
    }
    pub fn element(self) -> Option<Self> {
        match self {
            Self::Ints | Self::IntDict => Some(Self::Int),
            Self::Floats | Self::FloatDict => Some(Self::Float),
            Self::Bools | Self::BoolDict => Some(Self::Bool),
            Self::Strs | Self::StrDict => Some(Self::Str),
            _ => None,
        }
    }
    pub fn list_of(self) -> Option<Self> {
        match self {
            Self::Int => Some(Self::Ints),
            Self::Float => Some(Self::Floats),
            Self::Bool => Some(Self::Bools),
            Self::Str => Some(Self::Strs),
            Self::Json => Some(Self::Json),
            _ => None,
        }
    }
}

// A numeric register holds either i64 or the exact bits of an f64. The compiler
// chooses the operation using the slot type. Integer arithmetic stays integral.
pub(crate) fn bits(x: f64) -> i64 {
    x.to_bits() as i64
}
pub(crate) fn float(x: i64) -> f64 {
    f64::from_bits(x as u64)
}
pub(crate) fn finite(n: f64, pc: usize) -> Result<i64> {
    if n.is_finite() {
        Ok(bits(n))
    } else {
        Err(runtime(
            pc,
            "non_finite",
            "Floating-point result must be finite.",
        ))
    }
}
fn exact(x: i64) -> bool {
    (x as f64) as i128 == x as i128
}
fn promote(r: &[i64], s: Slot, pc: usize) -> Result<f64> {
    let n = r[s.id];
    if s.ty == Ty::Float {
        Ok(float(n))
    } else if exact(n) {
        Ok(n as f64)
    } else {
        Err(runtime(
            pc,
            "precision",
            "Integer cannot be represented exactly as float. Use real to allow rounding.",
        ))
    }
}
pub(crate) fn eval_float(op: Binary, r: &[i64], left: Slot, right: Slot, pc: usize) -> Result<i64> {
    use Binary::*;
    let a = promote(r, left, pc)?;
    let b = promote(r, right, pc)?;
    let n = match op {
        Add => a + b,
        Sub => a - b,
        Mul => a * b,
        Div | Mod if b == 0.0 => {
            return Err(runtime(pc, "zero_divisor", "Divisor must be nonzero."));
        }
        Div => a / b,
        Mod => a % b,
        Min => a.min(b),
        Max => a.max(b),
        Lt => return Ok(i64::from(a < b)),
        Le => return Ok(i64::from(a <= b)),
        Gt => return Ok(i64::from(a > b)),
        Ge => return Ok(i64::from(a >= b)),
        Eq => return Ok(i64::from(a == b)),
        Ne => return Ok(i64::from(a != b)),
        And | Or => unreachable!("boolean operands required"),
    };
    finite(n, pc)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Math {
    Real,
    Round,
    Floor,
    Ceil,
    Trunc,
    Abs,
    Sqrt,
}
impl Math {
    pub fn output(self, input: Ty) -> Ty {
        match self {
            Self::Real | Self::Sqrt => Ty::Float,
            Self::Abs => input,
            _ => Ty::Int,
        }
    }
}
pub(crate) fn math(op: Math, r: &[i64], src: Slot, pc: usize) -> Result<i64> {
    use Math::*;
    let n = r[src.id];
    if src.ty == Ty::Int {
        match op {
            Real => return Ok(bits(n as f64)),
            Abs => {
                return n
                    .checked_abs()
                    .ok_or_else(|| runtime(pc, "overflow", "Integer absolute value overflow."));
            }
            Sqrt => {}
            _ => return Ok(n),
        }
    }
    let value = promote(r, src, pc)?;
    let out = match op {
        Real => return Ok(n),
        Abs => return finite(value.abs(), pc),
        Sqrt if value < 0.0 => {
            return Err(runtime(
                pc,
                "domain",
                "Square root requires a nonnegative number.",
            ));
        }
        Sqrt => return finite(value.sqrt(), pc),
        Round => value.round(),
        Floor => value.floor(),
        Ceil => value.ceil(),
        Trunc => value.trunc(),
    };
    if out < i64::MIN as f64 || out >= -(i64::MIN as f64) {
        return Err(runtime(
            pc,
            "overflow",
            "Rounded value does not fit in int.",
        ));
    }
    Ok(out as i64)
}

#[derive(Debug, Clone)]
pub(crate) enum Atom {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Arc<str>),
}
impl Atom {
    fn ty(&self) -> Ty {
        match self {
            Self::Int(_) => Ty::Int,
            Self::Float(_) => Ty::Float,
            Self::Bool(_) => Ty::Bool,
            Self::Str(_) => Ty::Str,
        }
    }
    pub(crate) fn json(self) -> Value {
        match self {
            Self::Int(n) => n.into(),
            Self::Float(n) => n.into(),
            Self::Bool(b) => b.into(),
            Self::Str(s) => s.as_ref().into(),
        }
    }
    fn size(&self) -> usize {
        if let Self::Str(s) = self { s.len() } else { 0 }
    }

    pub fn input(
        v: &Value,
        expected: Option<Ty>,
        budget: &mut Budget,
        path: impl Fn() -> String,
    ) -> Result<Self> {
        let val = match v {
            Value::Bool(v) => Self::Bool(*v),
            Value::String(v) => {
                budget.input_text(v.len(), &path)?;
                Self::Str(Arc::from(v.as_str()))
            }
            Value::Number(n) if n.is_f64() => Self::Float(n.as_f64().unwrap()),
            Value::Number(n) if n.is_i64() => {
                let x = n.as_i64().unwrap();
                if expected == Some(Ty::Float) {
                    if !exact(x) {
                        return Err(Error::new(
                            "precision",
                            path(),
                            "Integer input loses precision as float.",
                        ));
                    }
                    Self::Float(x as f64)
                } else {
                    Self::Int(x)
                }
            }
            _ => {
                return Err(Error::new(
                    "input_type",
                    path(),
                    "Expected a finite scalar or signed 64-bit integer.",
                ));
            }
        };
        if let Some(ty) = expected
            && val.ty() != ty
        {
            return Err(Error::new(
                "input_type",
                path(),
                format!("Expected {}.", ty.name()),
            ));
        }
        Ok(val)
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Collection {
    Json(Value),
    // The element type is fixed at compile time. Numeric lists use the same
    // dense representation as scalar registers, with one type per list.
    Numbers(Ty, Vec<i64>),
    Strings(Vec<Arc<str>>),
    Dict(BTreeMap<Arc<str>, Atom>),
}
impl Default for Collection {
    fn default() -> Self {
        Self::Numbers(Ty::Ints, vec![])
    }
}
impl Collection {
    pub fn len(&self) -> usize {
        match self {
            Self::Json(_) => unreachable!("JSON uses a checked length"),
            Self::Numbers(_, v) => v.len(),
            Self::Strings(v) => v.len(),
            Self::Dict(d) => d.len(),
        }
    }
    pub fn json(self) -> Value {
        match self {
            Self::Json(v) => v,
            Self::Numbers(Ty::Ints, xs) => Value::from(xs),
            Self::Numbers(Ty::Floats, xs) => {
                Value::Array(xs.into_iter().map(|n| float(n).into()).collect())
            }
            Self::Numbers(Ty::Bools, xs) => {
                Value::Array(xs.into_iter().map(|n| (n != 0).into()).collect())
            }
            Self::Numbers(..) => unreachable!("checked numeric list"),
            Self::Strings(xs) => Value::Array(xs.into_iter().map(|s| s.as_ref().into()).collect()),
            Self::Dict(d) => Value::Object(
                d.into_iter()
                    .map(|(k, v)| (k.to_string(), v.json()))
                    .collect(),
            ),
        }
    }
    fn empty(ty: Ty, capacity: usize) -> Self {
        match ty {
            Ty::Strs => Self::Strings(Vec::with_capacity(capacity)),
            Ty::Ints | Ty::Floats | Ty::Bools => Self::Numbers(ty, Vec::with_capacity(capacity)),
            _ => Self::Dict(BTreeMap::new()),
        }
    }
    fn append(&mut self, v: Atom) {
        match (self, v) {
            (Self::Numbers(Ty::Ints, xs), Atom::Int(n)) => xs.push(n),
            (Self::Numbers(Ty::Floats, xs), Atom::Float(x)) => xs.push(bits(x)),
            (Self::Numbers(Ty::Bools, xs), Atom::Bool(b)) => xs.push(i64::from(b)),
            (Self::Strings(xs), Atom::Str(s)) => xs.push(s),
            _ => unreachable!("checked element type"),
        }
    }
    pub fn reset(&mut self, ty: Ty) {
        match self {
            Self::Dict(d) if ty.dict() => d.clear(),
            Self::Strings(xs) if ty == Ty::Strs => xs.clear(),
            Self::Numbers(t, xs) if *t == ty => xs.clear(),
            _ => *self = Self::empty(ty, 0),
        }
    }
    fn dict(&self) -> &BTreeMap<Arc<str>, Atom> {
        let Self::Dict(d) = self else {
            unreachable!("checked dictionary")
        };
        d
    }
    fn dict_mut(&mut self) -> &mut BTreeMap<Arc<str>, Atom> {
        let Self::Dict(d) = self else {
            unreachable!("checked dictionary")
        };
        d
    }
    pub fn input(v: &Value, ty: Ty, budget: &mut Budget, name: &str) -> Result<Self> {
        let path = || format!("/{name}");
        if ty == Ty::Json {
            crate::document::charge(v, 0, budget, &path)?;
            return Ok(Self::Json(v.clone()));
        }
        let wrong = || Error::new("input_type", path(), format!("Expected {}.", ty.name()));
        if ty.dict() {
            let map = v.as_object().ok_or_else(wrong)?;
            budget.input_items(map.len(), &path)?;
            let mut result = BTreeMap::new();
            for (k, v) in map {
                let p = || format!("/{name}/{}", crate::escape(k));
                budget.input_text(k.len(), &p)?;
                result.insert(
                    Arc::from(k.as_str()),
                    Atom::input(v, ty.element(), budget, p)?,
                );
            }
            Ok(Self::Dict(result))
        } else {
            let xs = v.as_array().ok_or_else(wrong)?;
            budget.input_items(xs.len(), &path)?;
            // Keep the common integer input path free of per-item conversions.
            if ty == Ty::Ints {
                let mut result = Vec::with_capacity(xs.len());
                for (i, v) in xs.iter().enumerate() {
                    result.push(v.as_i64().ok_or_else(|| {
                        Error::new("input_type", format!("/{name}/{i}"), "Expected an int.")
                    })?);
                }
                return Ok(Self::Numbers(ty, result));
            }
            // Numeric vectors store values directly in register format. Keep
            // scalar validation as the diagnostic path for unexpected values.
            if matches!(ty, Ty::Floats | Ty::Bools) {
                let mut result = Vec::with_capacity(xs.len());
                for (i, value) in xs.iter().enumerate() {
                    let word = match (ty, value) {
                        (Ty::Bools, Value::Bool(b)) => i64::from(*b),
                        (Ty::Floats, Value::Number(n)) if n.is_f64() => bits(n.as_f64().unwrap()),
                        (Ty::Floats, Value::Number(n)) if n.is_i64() => {
                            let x = n.as_i64().unwrap();
                            if !exact(x) {
                                return Err(Error::new(
                                    "precision",
                                    format!("/{name}/{i}"),
                                    "Integer input loses precision as float.",
                                ));
                            }
                            bits(x as f64)
                        }
                        _ => {
                            Atom::input(value, ty.element(), budget, || format!("/{name}/{i}"))?;
                            unreachable!("all valid numeric inputs handled above")
                        }
                    };
                    result.push(word);
                }
                return Ok(Self::Numbers(ty, result));
            }
            let mut result = Self::empty(ty, xs.len());
            for (i, v) in xs.iter().enumerate() {
                result.append(Atom::input(v, ty.element(), budget, || {
                    format!("/{name}/{i}")
                })?);
            }
            Ok(result)
        }
    }
}

impl Registers {
    pub(crate) fn atom(&self, s: Slot) -> Atom {
        match s.ty {
            Ty::Int => Atom::Int(self.r[s.id]),
            Ty::Float => Atom::Float(float(self.r[s.id])),
            Ty::Bool => Atom::Bool(self.r[s.id] != 0),
            Ty::Str => Atom::Str(self.strings[s.id].clone()),
            _ => unreachable!("checked scalar"),
        }
    }
    pub fn assign(&mut self, s: Slot, v: Atom) {
        debug_assert_eq!(v.ty(), s.ty);
        match v {
            Atom::Int(n) => self.r[s.id] = n,
            Atom::Float(f) => self.r[s.id] = bits(f),
            Atom::Bool(b) => self.r[s.id] = i64::from(b),
            Atom::Str(t) => self.strings[s.id] = t,
        }
    }
    pub fn load_item(&mut self, dst: Slot, list: usize, index: usize) {
        match &self.lists[list] {
            Collection::Numbers(_, xs) => self.r[dst.id] = xs[index],
            Collection::Strings(xs) => self.strings[dst.id] = xs[index].clone(),
            _ => unreachable!("checked list"),
        }
    }
    pub fn push(&mut self, id: usize, src: Slot, b: &mut Budget, pc: usize) -> Result<()> {
        b.items(pc, 1)?;
        match &mut self.lists[id] {
            Collection::Numbers(_, xs) => xs.push(self.r[src.id]),
            Collection::Strings(xs) => {
                b.text(pc, self.strings[src.id].len())?;
                xs.push(self.strings[src.id].clone());
            }
            _ => unreachable!("checked list"),
        }
        Ok(())
    }
    pub fn get(
        &mut self,
        dst: Slot,
        id: usize,
        key: Slot,
        default: Option<Slot>,
        b: &mut Budget,
        pc: usize,
    ) -> Result<()> {
        let Collection::Dict(d) = &self.lists[id] else {
            let i = self.r[key.id];
            let len = self.lists[id].len();
            let index = usize::try_from(i)
                .ok()
                .filter(|&n| n < len)
                .ok_or_else(|| {
                    runtime(
                        pc,
                        "bounds",
                        format!("Index {i} is outside a list of length {len}."),
                    )
                })?;
            self.load_item(dst, id, index);
            return Ok(());
        };
        let k = &self.strings[key.id];
        b.text(pc, k.len())?;
        let value = match d.get(k) {
            Some(v) if v.ty() == dst.ty => v.clone(),
            Some(v) => {
                return Err(runtime(
                    pc,
                    "type",
                    format!(
                        "Expected {} at this key, found {}.",
                        dst.ty.name(),
                        v.ty().name()
                    ),
                ));
            }
            None => self.atom(
                default.ok_or_else(|| runtime(pc, "missing_key", "Dictionary key is absent."))?,
            ),
        };
        self.assign(dst, value);
        Ok(())
    }
    pub fn put(
        &mut self,
        id: usize,
        key: usize,
        src: Slot,
        b: &mut Budget,
        pc: usize,
    ) -> Result<()> {
        let k = Arc::clone(&self.strings[key]);
        let v = self.atom(src);
        b.text(pc, k.len() + v.size())?;
        let map = self.lists[id].dict_mut();
        match map.entry(k) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                b.items(pc, 1)?;
                entry.insert(v);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.insert(v);
            }
        }
        Ok(())
    }
    pub fn remove(&mut self, id: usize, key: usize, b: &mut Budget, pc: usize) -> Result<()> {
        let k = &self.strings[key];
        b.text(pc, k.len())?;
        self.lists[id].dict_mut().remove(k);
        Ok(())
    }
    pub fn has(&self, id: usize, key: usize, b: &mut Budget, pc: usize) -> Result<i64> {
        let k = &self.strings[key];
        b.text(pc, k.len())?;
        Ok(i64::from(self.lists[id].dict().contains_key(k)))
    }
    pub fn entries(
        &mut self,
        dst: Slot,
        id: usize,
        keys: bool,
        b: &mut Budget,
        pc: usize,
    ) -> Result<()> {
        let map = self.lists[id].dict();
        b.items(pc, map.len())?;
        let mut result = Collection::empty(dst.ty, map.len());
        for (k, v) in map {
            let x = if keys {
                Atom::Str(k.clone())
            } else {
                v.clone()
            };
            b.text(pc, x.size())?;
            result.append(x);
        }
        self.lists[dst.id] = result;
        Ok(())
    }
}
