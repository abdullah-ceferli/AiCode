use serde_json::Value;
use std::collections::HashMap;

use crate::data::bits;
use crate::document::Extra;
use crate::language::{Action, Arg, Binary, OPS, Text, Ty};
use crate::vm::{Call, Code, Op, Program, Slot, Source, Target};
use crate::{Error, MAX_DEPTH, MAX_INPUTS, MAX_NAME, MAX_ROWS, Result, escape};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Binding {
    slot: Slot,
    writable: bool,
}

struct Block {
    start: usize,
    locals: Vec<String>,
    breaks: Vec<usize>,
}

struct Compiler {
    program: Code,
    names: HashMap<String, Binding>,
    blocks: Vec<Block>,
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
}

fn bad_name() -> String {
    format!(
        "Use 1 to {MAX_NAME} ASCII letters, digits or underscores. Start with a letter or underscore."
    )
}

fn start(inputs: &serde_json::Map<String, Value>) -> Result<Compiler> {
    let mut c = Compiler {
        program: Code::empty(),
        names: HashMap::new(),
        blocks: Vec::new(),
    };
    for (name, kind) in inputs {
        if !valid_name(name) {
            return Err(Error::new(
                "name",
                format!("/inputs/{}", escape(name)),
                bad_name(),
            ));
        }
        let ty = kind.as_str().and_then(Ty::parse).ok_or_else(|| {
            Error::new(
                "input_type",
                format!("/inputs/{name}"),
                format!("Expected one of {}.", Ty::ALL.map(Ty::name).join(", ")),
            )
        })?;
        let slot = c.bind(name, ty, false);
        c.program.inputs.insert(name.clone(), slot);
    }
    Ok(c)
}

pub(crate) struct Link {
    target: Target,
    params: Vec<(String, Slot)>,
    ty: Ty,
    depth: usize,
}

impl Link {
    fn new(target: Target, names: &[String], code: &Code, ty: Ty, depth: usize) -> Self {
        Self {
            target,
            ty,
            depth,
            params: names.iter().map(|n| (n.clone(), code.inputs[n])).collect(),
        }
    }
    pub fn direct(program: &Arc<Program>, names: &[String]) -> Self {
        let code = program.code();
        Self::new(
            Target::Direct(program.clone()),
            names,
            code,
            code.ty(),
            code.depth,
        )
    }
    // Allocate inputs in the same order as compilation. A recursive edge can
    // then be type-checked without needing an already compiled callee.
    pub fn member(index: usize, inputs: &Value, names: &[String], ty: Ty) -> Result<Self> {
        let signature = start(inputs.as_object().expect("parser inputs"))?;
        Ok(Self::new(
            Target::Member(index),
            names,
            &signature.program,
            ty,
            0,
        ))
    }
}

pub(crate) type Links = HashMap<usize, Link>;

pub fn compile(doc: &Value, links: Option<&Links>) -> Result<Code> {
    let obj = doc
        .as_object()
        .ok_or_else(|| Error::new("program", "", "Expected an object with inputs and code."))?;
    for field in obj.keys() {
        if field != "inputs" && field != "code" {
            return Err(Error::new(
                "unknown_field",
                format!("/{}", escape(field)),
                "Only inputs and code are allowed.",
            ));
        }
    }
    let inputs = doc["inputs"].as_object().ok_or_else(|| {
        Error::new(
            "inputs",
            "/inputs",
            "Expected an object mapping names to types. Use {} for no inputs.",
        )
    })?;
    let code = doc["code"]
        .as_array()
        .ok_or_else(|| Error::new("code", "/code", "Expected an array of instructions."))?;
    if inputs.len() > MAX_INPUTS {
        return Err(Error::new(
            "input_limit",
            "/inputs",
            format!("At most {MAX_INPUTS} inputs."),
        ));
    }
    if code.len() > MAX_ROWS {
        return Err(Error::new(
            "row_limit",
            "/code",
            format!("At most {MAX_ROWS} instructions."),
        ));
    }
    let mut c = start(inputs)?;
    for (pc, row) in code.iter().enumerate() {
        let row = row
            .as_array()
            .ok_or_else(|| at(pc, "instruction", "Expected an instruction array."))?;
        if let Some(link) = links.and_then(|l| l.get(&pc)) {
            let op = c.call(pc, row, link)?;
            c.program.ops.push(op);
            continue;
        }
        let name = row.first().and_then(Value::as_str).ok_or_else(|| {
            arg_error(
                pc,
                0,
                "opcode",
                "Start each instruction with an operation name.",
            )
        })?;
        // Private rows can only be emitted by the compact parser.
        if links.is_some() {
            let op = match name {
                "@await" => {
                    let spawn = row[1].as_u64().expect("spawn instruction") as usize;
                    let Op::Spawn(index) = c.program.ops[spawn] else {
                        unreachable!("spawn handle")
                    };
                    // Each await is reached exactly once in normal execution.
                    // An immediate try can catch its result but must not skip it.
                    let mut previous = pc;
                    for block in c.blocks.iter().rev() {
                        if !matches!(c.program.ops[block.start], Op::Try(_))
                            || block.start + 1 != previous
                        {
                            return Err(at(
                                pc,
                                "await",
                                "Await a task outside branches and loops. Use try await HANDLE catch err FALLBACK.",
                            ));
                        }
                        previous = block.start;
                    }
                    Some(Op::Await(index))
                }
                "@expect" => {
                    let src = c.value(pc, 1, &row[1], Arg::Value)?;
                    let ty = row[2].as_str().expect("storage type");
                    let label = row[3].as_str().expect("declared type");
                    if src.ty.name() != ty {
                        return Err(at(
                            pc,
                            "type",
                            format!("Expected {label} ({ty}), got {}.", src.ty.name()),
                        ));
                    }
                    if row[4] == true {
                        let id = c.program.checks.len();
                        c.program.checks.push(label.to_owned());
                        Some(Op::Check(src, id))
                    } else {
                        Some(Op::Verified)
                    }
                }
                "@const" => {
                    let name = row[1].as_str().expect("constant name");
                    if c.names.contains_key(name) {
                        return Err(arg_error(
                            pc,
                            1,
                            "duplicate",
                            format!("'{name}' is already defined."),
                        ));
                    }
                    let src = c.value(pc, 2, &row[2], Arg::Value)?;
                    Some(Op::Set(c.bind(name, src.ty, false), src.id))
                }
                "@yield" => Some(c.branch_value(pc, row)?),
                "@init" => Some(Op::Nop), // patched by @collect before execution
                "@collect" => Some(c.collect(pc, row)?),
                "@scalar" => {
                    let src = c.value(pc, 2, &row[2], Arg::Item)?;
                    Some(Op::Set(
                        c.bind(row[1].as_str().unwrap(), src.ty, false),
                        src.id,
                    ))
                }
                _ => None,
            };
            if let Some(op) = op {
                c.program.ops.push(op);
                continue;
            }
        }
        let Some(&(_, action)) = OPS.iter().find(|(op, _)| *op == name) else {
            return Err(arg_error(
                pc,
                0,
                "opcode",
                format!("Unknown operation '{name}'. See aicode guide json."),
            ));
        };
        let args = &row[1..];
        if args.len() != action.args().len() {
            return Err(at(
                pc,
                "arity",
                format!(
                    "'{name}' takes {} arguments, got {}.",
                    action.args().len(),
                    args.len()
                ),
            ));
        }
        // Validate names before instruction-specific lowering indexes these operands.
        for (i, (value, arg)) in args.iter().zip(action.args()).enumerate() {
            if matches!(arg, Arg::Name) && !value.as_str().is_some_and(valid_name) {
                return Err(arg_error(pc, i + 1, "name", bad_name()));
            }
        }
        let op = c.lower(pc, action, args, pc + 1 == code.len())?;
        c.program.ops.push(op);
    }
    if let Some(block) = c.blocks.last() {
        return Err(at(
            block.start,
            "unclosed_block",
            "Close this block with ['end'] before returning.",
        ));
    }
    if !matches!(c.program.ops.last(), Some(Op::Return(_))) {
        return Err(Error::new(
            "missing_return",
            "/code",
            r#"Finish with ["return", value]."#,
        ));
    }
    c.program.needs_handlers_or_tasks = c
        .program
        .ops
        .iter()
        .any(|op| matches!(op, Op::Try(_) | Op::Spawn(_)));
    Ok(c.program)
}

fn at(pc: usize, code: &'static str, message: impl Into<String>) -> Error {
    Error::new(code, format!("/code/{pc}"), message)
}

fn arg_error(pc: usize, arg: usize, code: &'static str, message: impl Into<String>) -> Error {
    Error::new(code, format!("/code/{pc}/{arg}"), message)
}

impl Compiler {
    // A fused map/filter may change type or produce no items at runtime.
    // Resolve the initial value statically and bind the result outside its loops.
    fn collect(&mut self, pc: usize, row: &[Value]) -> Result<Op> {
        let name = row[1].as_str().unwrap();
        let init = row[3].as_u64().unwrap() as usize;
        let op = match row[4].as_str().unwrap() {
            "sum" => Some(Binary::Add),
            "prod" => Some(Binary::Mul),
            _ => None,
        };
        let blocks = row[5].as_u64().unwrap() as usize;
        let src = self.value(
            pc,
            2,
            &row[2],
            if op.is_some() { Arg::Number } else { Arg::Item },
        )?;
        let ty = if op.is_some() {
            src.ty
        } else {
            src.ty.list_of().unwrap()
        };
        let dst = self.allocate(ty, 0);
        self.names.insert(
            name.to_owned(),
            Binding {
                slot: dst,
                writable: false,
            },
        );
        if let Some(parent) = self.blocks.iter_mut().rev().nth(blocks) {
            parent.locals.push(name.to_owned());
        }
        if let Some(op) = op {
            // Mark only compiler-generated reductions. Keep every instruction
            // and location for native export and the VM's budget-aware fallback.
            if let Some(block) = self.blocks.iter().rev().nth(blocks - 1)
                && let Op::For(_, source, _) = &mut self.program.ops[block.start]
            {
                *source = match *source {
                    Source::List(id) => Source::Fold(id),
                    Source::Count(id) => Source::FoldCount(id),
                    other => other,
                };
            }
            let one = i64::from(matches!(op, Binary::Mul));
            let initial = self.allocate(
                ty,
                if ty == Ty::Float {
                    bits(one as f64)
                } else {
                    one
                },
            );
            self.program.ops[init] = Op::Set(dst, initial.id);
            if ty == Ty::Float {
                Ok(Op::Float(op, dst.id, dst, src))
            } else {
                Ok(Op::Binary(op, dst.id, dst.id, src.id))
            }
        } else {
            if ty == Ty::Json {
                self.program.ops[init] = Op::Extra(Extra::Array, dst, dst, None);
                return Ok(Op::Extra(Extra::Push, dst, src, None));
            }
            self.program.ops[init] = Op::List(dst);
            Ok(Op::Push(dst.id, src))
        }
    }

    fn branch_value(&mut self, pc: usize, row: &[Value]) -> Result<Op> {
        let name = row[1].as_str().expect("generated result name");
        let src = self.value(pc, 2, &row[2], Arg::Value)?;
        let dst = if let Some(binding) = self.names.get(name) {
            if binding.slot.ty != src.ty {
                return Err(at(
                    pc,
                    "type",
                    format!(
                        "Both branches must return the same type. Got {} and {}.",
                        binding.slot.ty.name(),
                        src.ty.name()
                    ),
                ));
            }
            binding.slot
        } else {
            // Both branches assign before use. Keep their shared result in the enclosing scope.
            let slot = self.allocate(src.ty, 0);
            self.names.insert(
                name.to_owned(),
                Binding {
                    slot,
                    writable: false,
                },
            );
            if let Some(parent) = self.blocks.iter_mut().rev().nth(1) {
                parent.locals.push(name.to_owned());
            }
            slot
        };
        Ok(Op::Set(dst, src.id))
    }

    fn call(&mut self, pc: usize, row: &[Value], link: &Link) -> Result<Op> {
        let mut args = Vec::with_capacity(link.params.len());
        for (i, (name, dst)) in link.params.iter().enumerate() {
            let src = self.value(pc, i + 2, &row[i + 2], Arg::Value)?;
            if src.ty != dst.ty {
                return Err(arg_error(
                    pc,
                    i + 2,
                    "type",
                    format!(
                        "Parameter '{name}' expects {}, got {}.",
                        dst.ty.name(),
                        src.ty.name()
                    ),
                ));
            }
            args.push((src, *dst));
        }
        self.program.depth = self.program.depth.max(link.depth + 1);
        if self.program.depth > MAX_DEPTH {
            return Err(at(pc, "call_depth", "Maximum call depth exceeded."));
        }
        let dst = self.bind(
            row[1].as_str().expect("generated temporary"),
            link.ty,
            false,
        );
        let index = self.program.calls.len();
        self.program.calls.push(Call {
            target: link.target.clone(),
            args,
            dst,
        });
        if row[0] == "@spawn" {
            if !self.blocks.is_empty() {
                return Err(at(
                    pc,
                    "async",
                    "Spawn tasks at the top level of a function.",
                ));
            }
            let handle = row.last().unwrap().as_str().expect("task name");
            if self.names.contains_key(handle) {
                return Err(at(pc, "duplicate", "Choose a fresh task name."));
            }
            Ok(Op::Spawn(index))
        } else {
            Ok(Op::Call(index))
        }
    }
    fn allocate(&mut self, ty: Ty, initial: i64) -> Slot {
        let id = if ty.collection() {
            self.program.lists += 1;
            self.program.lists - 1
        } else if ty == Ty::Str {
            self.program.strings.push(Arc::from(""));
            self.program.strings.len() - 1
        } else {
            self.program.initial.push(initial);
            self.program.initial.len() - 1
        };
        Slot { id, ty }
    }

    fn bind(&mut self, name: &str, ty: Ty, writable: bool) -> Slot {
        let slot = self.allocate(ty, 0);
        self.names
            .insert(name.to_owned(), Binding { slot, writable });
        if let Some(block) = self.blocks.last_mut() {
            block.locals.push(name.to_owned());
        }
        slot
    }

    fn dest(&mut self, pc: usize, name: &str, ty: Ty) -> Result<usize> {
        if let Some(binding) = self.names.get(name) {
            if binding.slot.ty.collection() && ty.collection() {
                return Err(arg_error(
                    pc,
                    1,
                    "duplicate",
                    "Use a fresh destination for a collection.",
                ));
            }
            if !binding.writable {
                return Err(arg_error(
                    pc,
                    1,
                    "read_only",
                    format!("'{name}' is read-only. Use a new destination."),
                ));
            }
            if binding.slot.ty != ty {
                return Err(arg_error(
                    pc,
                    1,
                    "type",
                    format!(
                        "'{name}' is {}, cannot store {}.",
                        binding.slot.ty.name(),
                        ty.name()
                    ),
                ));
            }
            return Ok(binding.slot.id);
        }
        Ok(self.bind(name, ty, true).id)
    }

    fn value(&mut self, pc: usize, arg: usize, v: &Value, kind: Arg) -> Result<Slot> {
        let slot = match v {
            Value::String(name) => self.names.get(name).ok_or_else(|| arg_error(pc, arg, "undefined", format!("'{name}' is undefined. Declare it before this use in the same or an outer block.")))?.slot,
            Value::Bool(b) => self.allocate(Ty::Bool, i64::from(*b)),
            Value::Number(n) if n.is_i64() => self.allocate(Ty::Int, n.as_i64().unwrap()),
            Value::Number(n) if n.is_f64()=>self.allocate(Ty::Float,bits(n.as_f64().unwrap())),
            Value::Object(map) if map.len() == 1 && v["str"].is_string() => {
                let id = self.program.strings.len();
                self.program.strings.push(Arc::from(v["str"].as_str().unwrap()));
                Slot { id, ty: Ty::Str }
            }
            _ => return Err(arg_error(pc, arg, "literal", r#"Expected a name, signed 64-bit integer, float, boolean or {"str":"literal"}."#)),
        };
        let expected = match kind {
            Arg::Int if slot.ty != Ty::Int => "int",
            Arg::Bool if slot.ty != Ty::Bool => "bool",
            Arg::Number if !slot.ty.numeric() => "int or float",
            Arg::Item if slot.ty.collection() && slot.ty != Ty::Json => "scalar or json",
            Arg::List | Arg::Dict if slot.ty == Ty::Json => return Ok(slot),
            Arg::Scalar if slot.ty.collection() => "int, float, bool or str",
            Arg::List if !slot.ty.list() => "list",
            Arg::Dict if !slot.ty.dict() => "dictionary",
            Arg::Collection if !slot.ty.collection() => "list or dictionary",
            Arg::Sequence if slot.ty != Ty::Str && !slot.ty.collection() => {
                "list, dictionary or str"
            }
            Arg::Str if slot.ty != Ty::Str => "str",
            _ => return Ok(slot),
        };
        Err(arg_error(
            pc,
            arg,
            "type",
            format!("Expected {expected}, got {}.", slot.ty.name()),
        ))
    }

    fn open(&mut self, pc: usize) {
        self.blocks.push(Block {
            start: pc,
            locals: vec![],
            breaks: vec![],
        });
    }

    fn close(&mut self, pc: usize) -> Result<usize> {
        let block = self
            .blocks
            .pop()
            .ok_or_else(|| at(pc, "unexpected_block", "No open block to close."))?;
        for name in block.locals {
            self.names.remove(&name);
        }
        for exit in block.breaks {
            self.program.ops[exit] = Op::Break(pc + 1);
        }
        Ok(block.start)
    }

    // Emit one instruction per source row so execution errors have exact source locations.
    fn lower(&mut self, pc: usize, action: Action, args: &[Value], last: bool) -> Result<Op> {
        let name = || args[0].as_str().expect("validated name operand");
        let can_return = last && self.blocks.is_empty();
        let mut read = |i: usize| self.value(pc, i + 1, &args[i], action.args()[i]);
        Ok(match action {
            Action::Extra(Extra::Absent) => {
                let dst = Slot {
                    id: self.dest(pc, name(), Ty::Json)?,
                    ty: Ty::Json,
                };
                Op::Extra(Extra::Absent, dst, dst, None)
            }
            Action::Extra(op) => {
                use Extra::*;
                if matches!(op, Exec | Write | Append | Save) {
                    return Ok(Op::Extra(op, read(0)?, read(1)?, None));
                }
                if matches!(op, Fetch | Http | Post | Tcp | Udp | Query) {
                    let arg = read(1)?;
                    let other = if args.len() == 3 {
                        Some(read(2)?)
                    } else {
                        None
                    };
                    let ty = if matches!(op, Tcp | Udp) {
                        Ty::Str
                    } else {
                        Ty::Json
                    };
                    let dst = Slot {
                        id: self.dest(pc, name(), ty)?,
                        ty,
                    };
                    return Ok(Op::Extra(op, dst, arg, other));
                }
                let src = read(args.len() - 1)?;
                if matches!(op, Present | Unwrap) && src.ty != Ty::Json {
                    return Err(at(
                        pc,
                        "type",
                        "Expected an optional JSON value. Use some VALUE or none.",
                    ));
                }
                let ty = match op {
                    Read | Dump => Ty::Str,
                    Exists | Present => Ty::Bool,
                    Parse | Load | Wrap => Ty::Json,
                    Cast | Unwrap => {
                        let ty = args[1]
                            .as_str()
                            .and_then(Ty::parse)
                            .ok_or_else(|| arg_error(pc, 2, "type", "Expected a valid type."))?;
                        if src.ty != Ty::Json && ty != Ty::Json {
                            return Err(arg_error(
                                pc,
                                3,
                                "type",
                                "Use as to convert to or from json.",
                            ));
                        }
                        ty
                    }
                    _ => unreachable!("checked extra"),
                };
                let dst = Slot {
                    id: self.dest(pc, name(), ty)?,
                    ty,
                };
                Op::Extra(op, dst, src, None)
            }
            Action::Set => {
                let src = read(1)?;
                let id = self.dest(pc, name(), src.ty)?;
                Op::Set(Slot { id, ty: src.ty }, src.id)
            }
            Action::Math(op) => {
                let src = read(1)?;
                Op::Math(op, self.dest(pc, name(), op.output(src.ty))?, src)
            }
            Action::Format => {
                let src = read(1)?;
                Op::Format(self.dest(pc, name(), Ty::Str)?, src)
            }
            Action::Text(op) => {
                let a = read(1)?;
                let b = if args.len() == 3 {
                    Some(read(2)?.id)
                } else {
                    None
                };
                Op::Text(op, self.dest(pc, name(), op.output())?, a.id, b)
            }
            Action::Binary(bin) => {
                let a = read(1)?;
                let b = read(2)?;
                if a.ty.numeric() && b.ty.numeric() && (a.ty == Ty::Float || b.ty == Ty::Float) {
                    let ty = if bin.output() == Ty::Int {
                        Ty::Float
                    } else {
                        Ty::Bool
                    };
                    return Ok(Op::Float(bin, self.dest(pc, name(), ty)?, a, b));
                }
                if a.ty != b.ty {
                    return Err(arg_error(
                        pc,
                        3,
                        "type",
                        "Both operands must have the same type.",
                    ));
                }
                let dst = self.dest(pc, name(), bin.output())?;
                if a.ty == Ty::Str {
                    let cmp = match bin {
                        Binary::Eq => Text::Eq,
                        Binary::Ne => Text::Ne,
                        _ => unreachable!("only equality accepts strings"),
                    };
                    Op::Text(cmp, dst, a.id, Some(b.id))
                } else {
                    Op::Binary(bin, dst, a.id, b.id)
                }
            }
            Action::Not => {
                let src = read(1)?;
                Op::Not(self.dest(pc, name(), Ty::Bool)?, src.id)
            }
            Action::List | Action::New => {
                if matches!(action, Action::New)
                    && matches!(args[1].as_str(), Some("object" | "array" | "json"))
                {
                    let dst = Slot {
                        id: self.dest(pc, name(), Ty::Json)?,
                        ty: Ty::Json,
                    };
                    let op = if args[1] == "array" {
                        Extra::Array
                    } else {
                        Extra::Object
                    };
                    return Ok(Op::Extra(op, dst, dst, None));
                }
                let ty = if matches!(action, Action::List) {
                    Ty::Ints
                } else {
                    args[1]
                        .as_str()
                        .and_then(Ty::parse)
                        .filter(|t| t.collection())
                        .ok_or_else(|| {
                            arg_error(pc, 2, "type", "Expected a list or dictionary type.")
                        })?
                };
                Op::List(Slot {
                    id: self.dest(pc, name(), ty)?,
                    ty,
                })
            }
            Action::Push | Action::Put | Action::Del => {
                let target = read(0)?;
                let arg = read(1)?;
                let value = if args.len() == 3 { read(2)? } else { arg };
                if !self.names[name()].writable {
                    return Err(arg_error(
                        pc,
                        1,
                        "read_only",
                        "Copy an input into a fresh local with set before editing it.",
                    ));
                }
                if target.ty == Ty::Json {
                    let op = match action {
                        Action::Push => Extra::Push,
                        Action::Del => Extra::Del,
                        _ if matches!(arg.ty, Ty::Str | Ty::Int) => Extra::Put,
                        _ => {
                            return Err(arg_error(
                                pc,
                                2,
                                "type",
                                "Use a string key or integer index.",
                            ));
                        }
                    };
                    return Ok(Op::Extra(op, target, arg, Some(value)));
                }
                if matches!(action, Action::Put) && arg.ty != Ty::Str {
                    return Err(arg_error(pc, 2, "type", "Expected a string key."));
                }
                if value.ty.collection() {
                    return Err(arg_error(
                        pc,
                        args.len(),
                        "type",
                        "Use a JSON object or array for nested values.",
                    ));
                }
                if matches!(action, Action::Del) {
                    return Ok(Op::Del(target.id, arg.id));
                }
                if let Some(ty) = target.ty.element()
                    && ty != value.ty
                {
                    return Err(arg_error(
                        pc,
                        args.len(),
                        "type",
                        format!("Expected {}, got {}.", ty.name(), value.ty.name()),
                    ));
                }
                if matches!(action, Action::Put) {
                    Op::Put(target.id, arg.id, value)
                } else {
                    Op::Push(target.id, value)
                }
            }
            Action::Has => {
                let dict = read(1)?;
                let key = read(2)?;
                let id = self.dest(pc, name(), Ty::Bool)?;
                if dict.ty == Ty::Json {
                    return Ok(Op::Extra(
                        Extra::Has,
                        Slot { id, ty: Ty::Bool },
                        dict,
                        Some(key),
                    ));
                }
                Op::Has(id, dict.id, key.id)
            }
            Action::Keys | Action::Values => {
                let dict = read(1)?;
                let keys = matches!(action, Action::Keys);
                if dict.ty == Ty::Json && keys {
                    let dst = Slot {
                        id: self.dest(pc, name(), Ty::Strs)?,
                        ty: Ty::Strs,
                    };
                    return Ok(Op::Extra(Extra::Keys, dst, dict, None));
                }
                let ty = if keys {
                    Ty::Strs
                } else {
                    dict.ty.element().and_then(Ty::list_of).ok_or_else(|| {
                        arg_error(pc, 2, "type", "values requires a typed dictionary.")
                    })?
                };
                Op::Entries(
                    Slot {
                        id: self.dest(pc, name(), ty)?,
                        ty,
                    },
                    dict.id,
                    keys,
                )
            }
            Action::Len => {
                let seq = read(1)?;
                let dst = self.dest(pc, name(), Ty::Int)?;
                if seq.ty == Ty::Json {
                    return Ok(Op::Extra(
                        Extra::Len,
                        Slot {
                            id: dst,
                            ty: Ty::Int,
                        },
                        seq,
                        None,
                    ));
                }
                if seq.ty == Ty::Str {
                    Op::Text(Text::Len, dst, seq.id, None)
                } else {
                    Op::Len(dst, seq.id)
                }
            }
            Action::Get | Action::Lookup => {
                let collection = read(1)?;
                let key = read(2)?;
                if collection.ty == Ty::Json {
                    if matches!(action, Action::Lookup) {
                        return Err(arg_error(
                            pc,
                            2,
                            "type",
                            "Use if has and get for JSON objects.",
                        ));
                    }
                    if !matches!(key.ty, Ty::Str | Ty::Int) {
                        return Err(arg_error(
                            pc,
                            3,
                            "type",
                            "Use a string key or integer index.",
                        ));
                    }
                    let dst = Slot {
                        id: self.dest(pc, name(), Ty::Json)?,
                        ty: Ty::Json,
                    };
                    return Ok(Op::Extra(Extra::Get, dst, collection, Some(key)));
                }
                let expected = if collection.ty.dict() {
                    Ty::Str
                } else {
                    Ty::Int
                };
                if key.ty != expected {
                    return Err(arg_error(
                        pc,
                        3,
                        "type",
                        format!("Expected a {} key.", expected.name()),
                    ));
                }
                let default = if args.len() == 4 {
                    Some(read(3)?)
                } else {
                    None
                };
                let ty = collection
                    .ty
                    .element()
                    .or_else(|| default.map(|s| s.ty))
                    .ok_or_else(|| {
                        arg_error(
                            pc,
                            2,
                            "type",
                            "Use lookup with a typed fallback for a mixed dictionary.",
                        )
                    })?;
                if default.is_some_and(|s| s.ty != ty) {
                    return Err(arg_error(
                        pc,
                        4,
                        "type",
                        format!("Expected a {} fallback.", ty.name()),
                    ));
                }
                Op::Get(
                    Slot {
                        id: self.dest(pc, name(), ty)?,
                        ty,
                    },
                    collection.id,
                    key,
                    default,
                )
            }
            Action::Try => {
                self.open(pc);
                Op::Try(0)
            }
            Action::Catch => {
                let start = self.close(pc)?;
                let Op::Try(handler) = &mut self.program.ops[start] else {
                    return Err(at(pc, "catch", "Only a try block can have one catch."));
                };
                *handler = pc;
                if self.names.contains_key(name()) {
                    return Err(at(
                        pc,
                        "duplicate",
                        "Use a fresh name for the caught error.",
                    ));
                }
                self.open(pc);
                let error = self.bind(name(), Ty::Json, false);
                Op::Catch(error.id, 0)
            }
            Action::Throw => Op::Throw(read(0)?.id),
            Action::If => {
                let test = read(0)?;
                self.open(pc);
                Op::If(test.id, 0)
            }
            Action::Else => {
                let start = self.close(pc)?;
                let Op::If(_, target) = &mut self.program.ops[start] else {
                    return Err(at(
                        pc,
                        "unexpected_else",
                        "Only an if block can have one else.",
                    ));
                };
                *target = pc + 1;
                self.open(pc);
                Op::Jump(0)
            }
            Action::Range | Action::Each => {
                let src = read(1)?;
                if self.names.contains_key(name()) {
                    return Err(arg_error(
                        pc,
                        1,
                        "duplicate",
                        "Use a fresh name for the loop variable.",
                    ));
                }
                self.open(pc);
                let ty = if src.ty == Ty::Json {
                    Ty::Json
                } else {
                    src.ty.element().unwrap_or(Ty::Int)
                };
                let item = self.bind(name(), ty, false);
                let source = match action {
                    Action::Range => Source::Count(src.id),
                    _ if src.ty == Ty::Json => Source::Json(src.id),
                    _ => Source::List(src.id),
                };
                Op::For(item, source, 0)
            }
            Action::Break => {
                let outer = self
                    .blocks
                    .iter_mut()
                    .rev()
                    .take_while(|b| !matches!(self.program.ops[b.start], Op::Try(_)))
                    .find(|b| matches!(self.program.ops[b.start], Op::For(..)))
                    .ok_or_else(|| at(pc, "break_position", "Use break inside a loop."))?;
                outer.breaks.push(pc);
                Op::Break(0)
            }
            Action::End => {
                let start = self.close(pc)?;
                match &mut self.program.ops[start] {
                    Op::Try(_) => {
                        return Err(at(
                            pc,
                            "catch",
                            "A try block requires catch NAME before end.",
                        ));
                    }
                    Op::If(_, target) | Op::Jump(target) | Op::Catch(_, target) => {
                        *target = pc + 1;
                        Op::Nop
                    }
                    Op::For(_, _, target) => {
                        *target = pc + 1;
                        Op::Next(start + 1)
                    }
                    _ => unreachable!("only control flow can open blocks"),
                }
            }
            Action::Assert => Op::Assert(read(0)?.id),
            Action::Return => {
                if !can_return {
                    return Err(at(
                        pc,
                        "return_position",
                        "Return once at the end, after closing every block.",
                    ));
                }
                Op::Return(read(0)?)
            }
        })
    }
}
