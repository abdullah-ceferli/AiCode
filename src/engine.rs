//! Shared argument validation, arithmetic and resource limits for both backends.
#[path = "tasks.rs"]
mod tasks;
use crate::{Error, MAX_ITEMS, MAX_STEPS, MAX_TEXT_BYTES, Result, escape};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
pub(crate) use tasks::Task;

pub(crate) use crate::data::Ty;
use crate::data::{Atom, Collection, float};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Min,
    Max,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

impl Binary {
    pub fn output(self) -> Ty {
        match self {
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Mod | Self::Min | Self::Max => {
                Ty::Int
            }
            _ => Ty::Bool,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Text {
    Cat,
    Lower,
    Upper,
    Trim,
    Contains,
    Starts,
    Ends,
    Len,
    Eq,
    Ne,
}

impl Text {
    pub fn output(self) -> Ty {
        match self {
            Self::Cat | Self::Lower | Self::Upper | Self::Trim => Ty::Str,
            Self::Len => Ty::Int,
            _ => Ty::Bool,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Slot {
    pub id: usize,
    pub ty: Ty,
}

pub(crate) struct Budget {
    pub access: crate::Access,
    pub io: crate::database::State,
    pub net_ops: usize,
    pub file_ops: usize,
    pub steps: usize,
    tasks_left: usize,
    items: usize,
    text_left: usize,
}

impl Budget {
    pub fn text(&mut self, pc: usize, bytes: usize) -> Result<()> {
        self.text_left = self
            .text_left
            .checked_sub(bytes)
            .ok_or_else(|| runtime(pc, "text_limit", "Text processing budget exceeded."))?;
        Ok(())
    }

    pub fn input_items(&mut self, count: usize, path: &impl Fn() -> String) -> Result<()> {
        if count > MAX_ITEMS - self.items {
            return Err(Error::new(
                "item_limit",
                path(),
                format!("At most {MAX_ITEMS} collection items per run."),
            ));
        }
        self.items += count;
        Ok(())
    }

    pub fn input_text(&mut self, count: usize, path: &impl Fn() -> String) -> Result<()> {
        self.text_left = self
            .text_left
            .checked_sub(count)
            .ok_or_else(|| Error::new("text_limit", path(), "Text input exceeds the budget."))?;
        Ok(())
    }

    pub fn items(&mut self, pc: usize, count: usize) -> Result<()> {
        if count > MAX_ITEMS - self.items {
            return Err(runtime(
                pc,
                "item_limit",
                "Collection item budget exceeded.",
            ));
        }
        self.items += count;
        Ok(())
    }

    pub fn copy_list(&mut self, pc: usize, list: &Collection) -> Result<Collection> {
        if let Collection::Json(value) = list {
            crate::document::charge(value, 0, self, &|| format!("/code/{pc}"))?;
        } else {
            self.items(pc, list.len())?;
        }
        Ok(list.clone())
    }

    pub fn charge_call(&mut self, cost: usize, current: usize, depth: usize) -> Result<()> {
        if depth >= crate::common::MAX_DEPTH {
            return Err(runtime(
                current,
                "call_depth",
                "Maximum call depth exceeded.",
            ));
        }
        self.steps = self
            .steps
            .checked_sub(cost)
            .ok_or_else(|| runtime(current, "step_limit", "Call exceeds remaining steps."))?;
        Ok(())
    }
}

pub(crate) struct Registers {
    pub r: Vec<i64>,
    pub lists: Vec<Collection>,
    pub strings: Vec<Arc<str>>,
}

pub(crate) fn prepare(
    input: &Value,
    inputs: &BTreeMap<String, Slot>,
    mut state: Registers,
) -> Result<(Budget, Registers)> {
    let args = input
        .as_object()
        .ok_or_else(|| Error::new("arguments", "", "Expected an object with named inputs."))?;
    let mut budget = Budget {
        access: Default::default(),
        io: Default::default(),
        net_ops: 0,
        file_ops: 0,
        steps: MAX_STEPS,
        tasks_left: crate::common::MAX_TASKS,
        items: 0,
        text_left: MAX_TEXT_BYTES,
    };
    // A successful lookup in a single-entry object also rules out extra keys.
    if args.len() == 1
        && inputs.len() == 1
        && let Some((name, slot)) = inputs.first_key_value()
        && let Some(v) = args.get(name)
    {
        bind_input(&mut state, &mut budget, *slot, name, v)?;
        return Ok((budget, state));
    }
    for key in args.keys() {
        if !inputs.contains_key(key) {
            return Err(Error::new(
                "extra_input",
                format!("/{}", escape(key)),
                "Unexpected input.",
            ));
        }
    }
    for (name, slot) in inputs {
        let v = args.get(name).ok_or_else(|| {
            Error::new(
                "missing_input",
                format!("/{name}"),
                format!("Supply a value of type {}.", slot.ty.name()),
            )
        })?;
        bind_input(&mut state, &mut budget, *slot, name, v)?;
    }
    Ok((budget, state))
}

#[inline]
fn bind_input(
    state: &mut Registers,
    budget: &mut Budget,
    slot: Slot,
    name: &str,
    v: &Value,
) -> Result<()> {
    if slot.ty.collection() {
        state.lists[slot.id] = Collection::input(v, slot.ty, budget, name)?;
    } else if slot.ty == Ty::Int
        && let Some(n) = v.as_i64()
    {
        state.r[slot.id] = n;
    } else {
        state.assign(
            slot,
            Atom::input(v, Some(slot.ty), budget, || format!("/{name}"))?,
        );
    }
    Ok(())
}

pub(crate) fn format_text(
    strings: &mut [Arc<str>],
    r: &[i64],
    budget: &mut Budget,
    current: usize,
    dst: usize,
    src: Slot,
) -> Result<()> {
    strings[dst] = match src.ty {
        Ty::Int => Arc::from(r[src.id].to_string()),
        Ty::Bool => Arc::from(if r[src.id] == 0 { "false" } else { "true" }),
        Ty::Str => Arc::clone(&strings[src.id]),
        Ty::Float => Arc::from(float(r[src.id]).to_string()),
        _ => unreachable!("format accepts only scalars"),
    };
    budget.text(current, strings[dst].len())?;

    Ok(())
}
pub(crate) fn text(
    strings: &mut [Arc<str>],
    r: &mut [i64],
    budget: &mut Budget,
    current: usize,
    op: Text,
    dst: usize,
    args: (usize, Option<usize>),
) -> Result<()> {
    let (a, b) = args;
    let left = strings[a].as_ref();
    let right = b.map_or("", |id| strings[id].as_ref());
    budget.text(current, left.len() + right.len())?;
    match op {
        Text::Eq => r[dst] = i64::from(left == right),
        Text::Ne => r[dst] = i64::from(left != right),
        Text::Contains => r[dst] = i64::from(left.contains(right)),
        Text::Starts => r[dst] = i64::from(left.starts_with(right)),
        Text::Ends => r[dst] = i64::from(left.ends_with(right)),
        Text::Len => r[dst] = left.chars().count() as i64,
        Text::Cat | Text::Upper | Text::Lower | Text::Trim => {
            let output: Arc<str> = match op {
                Text::Cat => Arc::from(format!("{left}{right}")),
                Text::Upper => Arc::from(left.to_uppercase()),
                Text::Lower => Arc::from(left.to_lowercase()),
                Text::Trim => Arc::from(left.trim()),
                _ => unreachable!(),
            };
            budget.text(current, output.len())?;
            strings[dst] = output;
        }
    }

    Ok(())
}
pub(crate) fn runtime(pc: usize, code: &'static str, message: impl Into<String>) -> Error {
    Error::new(code, format!("/code/{pc}"), message)
}

pub(crate) fn eval(op: Binary, a: i64, b: i64, pc: usize) -> Result<i64> {
    use Binary::*;
    let value = match op {
        Add => a.checked_add(b),
        Sub => a.checked_sub(b),
        Mul => a.checked_mul(b),
        Div | Mod if b == 0 => return Err(runtime(pc, "zero_divisor", "Divisor must be nonzero.")),
        Div => a.checked_div(b),
        Mod => a.checked_rem(b),
        Min => Some(a.min(b)),
        Max => Some(a.max(b)),
        Lt => Some(i64::from(a < b)),
        Le => Some(i64::from(a <= b)),
        Gt => Some(i64::from(a > b)),
        Ge => Some(i64::from(a >= b)),
        Eq => Some(i64::from(a == b)),
        Ne => Some(i64::from(a != b)),
        And => Some(a & b),
        Or => Some(a | b),
    };
    value.ok_or_else(|| runtime(pc, "overflow", "Result exceeds signed 64-bit arithmetic."))
}
