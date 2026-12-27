use crate::data::{Collection, Math, eval_float, float, math};
use crate::document::Extra;
pub(crate) use crate::engine::Slot;
use crate::engine::{
    Binary, Budget, Registers, Text, Ty, eval, format_text, prepare, runtime, text,
};
use crate::{MAX_STEPS, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Source {
    Count(usize),
    Json(usize),
    List(usize),
    Fold(usize),
    FoldCount(usize),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Op {
    Set(Slot, usize),
    Check(Slot, usize),
    Verified,
    Extra(Extra, Slot, Slot, Option<Slot>),
    Text(Text, usize, usize, Option<usize>),
    Format(usize, Slot),
    Binary(Binary, usize, usize, usize),
    Not(usize, usize),
    Float(Binary, usize, Slot, Slot),
    Math(Math, usize, Slot),
    List(Slot),
    Push(usize, Slot),
    Put(usize, usize, Slot),
    Del(usize, usize),
    Has(usize, usize, usize),
    Entries(Slot, usize, bool),
    Len(usize, usize),
    Get(Slot, usize, Slot, Option<Slot>),
    If(usize, usize),
    Jump(usize),
    Nop,
    For(Slot, Source, usize),
    Next(usize),
    Break(usize),
    Try(usize),
    Catch(usize, usize),
    Throw(usize),
    Assert(usize),
    Call(usize),
    Spawn(usize),
    Await(usize),
    Return(Slot),
}

// Recursive edges use indexes inside a shared group. Only edges to other
// groups own a program, so mutually recursive calls never form Arc cycles.
#[derive(Clone)]
pub(crate) enum Target {
    Direct(Arc<Program>),
    Member(usize),
}

pub(crate) struct Call {
    pub target: Target,
    pub args: Vec<(Slot, Slot)>,
    pub dst: Slot,
}

enum Output {
    Scalar(i64),
    List(Collection),
    Str(Arc<str>),
}
impl Output {
    fn store(self, state: &mut Registers, dst: Slot) {
        match self {
            Self::Scalar(v) => state.r[dst.id] = v,
            Self::List(v) => state.lists[dst.id] = v,
            Self::Str(v) => state.strings[dst.id] = v,
        }
    }
}

/// Immutable checked instructions. Every call gets independent registers and lists.
#[derive(Clone)]
pub struct Program {
    pub(crate) group: Arc<[Code]>,
    pub(crate) index: usize,
}

pub(crate) struct Code {
    pub(crate) types: crate::document::contracts::Types,
    pub(crate) trait_info: Value,
    pub(crate) asynchronous: bool,
    pub(crate) needs_handlers_or_tasks: bool,
    pub(crate) checks: Vec<String>,
    pub(crate) named_inputs: BTreeMap<String, String>,
    pub(crate) named_output: Option<String>,
    pub(crate) inputs: BTreeMap<String, Slot>,
    pub(crate) initial: Vec<i64>,
    pub(crate) lists: usize,
    pub(crate) strings: Vec<Arc<str>>,
    pub(crate) ops: Vec<Op>,
    pub(crate) calls: Vec<Call>,
    pub(crate) depth: usize,
    pub(crate) locations: Vec<String>,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program")
            .field("instructions", &self.code().ops.len())
            .field("inputs", &self.code().inputs)
            .field("output", &self.output_type())
            .finish()
    }
}

// Only the compiler can produce a Program. A public Default would bypass checking.
impl Code {
    pub(crate) fn empty() -> Self {
        Self {
            types: BTreeMap::new(),
            trait_info: Value::Null,
            asynchronous: false,
            needs_handlers_or_tasks: false,
            checks: vec![],
            named_inputs: BTreeMap::new(),
            named_output: None,
            inputs: BTreeMap::new(),
            initial: vec![],
            lists: 0,
            strings: vec![],
            ops: vec![],
            calls: vec![],
            depth: 1,
            locations: vec![],
        }
    }

    pub(crate) fn ty(&self) -> Ty {
        match self.ops.last() {
            Some(Op::Return(slot)) => slot.ty,
            _ => unreachable!("checked final return"),
        }
    }
}

impl Program {
    pub(crate) fn single(code: Code) -> Self {
        Self {
            group: Arc::from([code]),
            index: 0,
        }
    }
    pub(crate) fn code(&self) -> &Code {
        &self.group[self.index]
    }

    pub(crate) fn resolve<'a>(&'a self, call: &'a Call) -> std::borrow::Cow<'a, Program> {
        use std::borrow::Cow;
        match &call.target {
            Target::Direct(child) => Cow::Borrowed(child),
            Target::Member(index) => Cow::Owned(Self {
                group: self.group.clone(),
                index: *index,
            }),
        }
    }

    // Iterative pre-order traversal shared by audit and native generation.
    pub(crate) fn reachable(&self) -> Vec<Program> {
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec![self.clone()];
        let mut found = Vec::new();
        while let Some(func) = pending.pop() {
            if seen.insert(std::ptr::from_ref(func.code())) {
                pending.extend(
                    func.code()
                        .calls
                        .iter()
                        .rev()
                        .map(|call| func.resolve(call).into_owned()),
                );
                found.push(func);
            }
        }
        found
    }

    /// The named input contract and static I/O report. Does not execute the program.
    pub fn describe(&self) -> Value {
        let inputs: BTreeMap<_, _> = self
            .code()
            .inputs
            .keys()
            .map(|name| (name, self.input_name(name)))
            .collect();
        let mut description =
            serde_json::json!({"inputs":inputs, "output":self.result_name(), "audit":self.audit()});
        if !self.code().types.is_empty() {
            description["types"] = serde_json::json!(&self.code().types);
        }
        if self.code().asynchronous {
            description["async"] = Value::Bool(true);
        }
        if !self.code().trait_info.is_null() {
            description["traits"] = self.code().trait_info.clone();
        }
        description
    }

    pub(crate) fn input_name(&self, name: &str) -> &str {
        self.code()
            .named_inputs
            .get(name)
            .map_or_else(|| self.code().inputs[name].ty.name(), String::as_str)
    }

    /// The declared return type, falling back to the inferred storage type.
    pub fn result_name(&self) -> &str {
        self.code()
            .named_output
            .as_deref()
            .unwrap_or_else(|| self.output_type())
    }

    /// Summarize potential I/O without evaluating conditions or reading inputs.
    /// A linked function is scanned once, even when used by multiple callers.
    pub fn audit(&self) -> Value {
        let functions = self.reachable();
        let mut effects = BTreeMap::<&str, (usize, String)>::new();
        for program in &functions {
            let func = program.code();
            for (pc, op) in func.ops.iter().enumerate() {
                let Op::Extra(extra, ..) = op else { continue };
                let op = match extra {
                    Extra::Read => "read",
                    Extra::Load => "load",
                    Extra::Exists => "exists",
                    Extra::Write => "write",
                    Extra::Append => "append",
                    Extra::Save => "save",
                    Extra::Tcp => "tcp",
                    Extra::Udp => "udp",
                    Extra::Fetch => "fetch",
                    Extra::Http => "http",
                    Extra::Post => "post",
                    Extra::Exec => "exec",
                    Extra::Query => "query",
                    Extra::Parse
                    | Extra::Absent
                    | Extra::Present
                    | Extra::Wrap
                    | Extra::Unwrap
                    | Extra::Dump
                    | Extra::Cast
                    | Extra::Object
                    | Extra::Array
                    | Extra::Len
                    | Extra::Get
                    | Extra::Has
                    | Extra::Keys
                    | Extra::Put
                    | Extra::Push
                    | Extra::Del => continue,
                };
                let entry = effects.entry(op).or_insert_with(|| {
                    (
                        0,
                        func.locations
                            .get(pc)
                            .cloned()
                            .unwrap_or_else(|| format!("/code/{pc}")),
                    )
                });
                entry.0 += 1;
            }
        }
        let ops = effects
            .into_iter()
            .map(|(name, (count, first))| {
                (
                    name.to_owned(),
                    serde_json::json!({"count":count,"first":first}),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        serde_json::json!({"functions":functions.len(),"operations":ops})
    }

    pub fn output_type(&self) -> &'static str {
        self.code().ty().name()
    }

    fn registers(&self) -> Registers {
        Registers {
            r: self.code().initial.clone(),
            lists: vec![Collection::default(); self.code().lists],
            strings: self.code().strings.clone(),
        }
    }
    pub fn run(&self, input: &Value) -> Result<Value> {
        self.evaluate(input, None)
    }

    /// Enable file operations only when the host passes a trusted data directory.
    pub fn run_with_files(&self, input: &Value, root: Option<&std::path::Path>) -> Result<Value> {
        self.run_with_access(
            input,
            &crate::Access {
                files: root.map(std::path::Path::to_owned),
                ..Default::default()
            },
        )
    }

    pub fn run_with_access(&self, input: &Value, access: &crate::Access) -> Result<Value> {
        self.evaluate(input, Some(access))
    }

    fn evaluate(&self, input: &Value, access: Option<&crate::Access>) -> Result<Value> {
        let mut io = crate::database::State::default();
        let answer = self.evaluate_in(input, access, &mut io)?;
        io.finish()?;
        Ok(answer)
    }

    // A web request can run several checked entry points in one SQL transaction.
    // An execution error drops the in-flight transaction without committing.
    pub(crate) fn evaluate_in(
        &self,
        input: &Value,
        access: Option<&crate::Access>,
        io: &mut crate::database::State,
    ) -> Result<Value> {
        let (mut budget, state) = prepare(input, &self.code().inputs, self.registers())?;
        budget.io = std::mem::take(io);
        if let Some(grant) = access {
            budget.access = grant.clone();
        }
        let answer = self.invoke(state, &mut budget, 1)?;
        *io = budget.io;
        Ok(match answer {
            Output::Scalar(v) if self.code().ty() == Ty::Bool => Value::from(v != 0),
            Output::Scalar(v) if self.code().ty() == Ty::Float => Value::from(float(v)),
            Output::Scalar(v) => Value::from(v),
            Output::List(v) => v.json(),
            Output::Str(v) => Value::from(v.as_ref()),
        })
    }

    fn invoke(&self, state: Registers, budget: &mut Budget, depth: usize) -> Result<Output> {
        // Let Rust remove task storage and recovery paths from ordinary functions.
        let answer = if self.code().needs_handlers_or_tasks {
            self.execute::<true>(state, budget, depth)
        } else {
            self.execute::<false>(state, budget, depth)
        };
        answer.map_err(|e| crate::locate(e, &self.code().locations))
    }
    fn execute<const EXTENDED: bool>(
        &self,
        mut s: Registers,
        budget: &mut Budget,
        depth: usize,
    ) -> Result<Output> {
        let mut frames: Vec<Frame> = vec![];
        let mut pc = 0;
        let mut handlers = Vec::new();
        let mut tasks = BTreeMap::<usize, crate::engine::Task<Output>>::new();
        // A handler remembers both its instruction and the loop depth to restore.
        loop {
            let outcome = (|| {
                while budget.steps > 0 {
                    budget.steps -= 1;
                    let current = pc;
                    pc += 1;
                    match self.code().ops[current] {
                        Op::Check(slot, i) => crate::document::contracts::check(
                            &self.code().types,
                            &self.code().checks[i],
                            &s,
                            slot,
                            budget,
                            current,
                        )?,
                        Op::Extra(op, x, a, o) => s.extra(op, x, a, o, budget, current)?,
                        Op::Set(dst, a) => match dst.ty {
                            Ty::Str => s.strings[dst.id] = Arc::clone(&s.strings[a]),
                            ty if ty.collection() => {
                                s.lists[dst.id] = budget.copy_list(current, &s.lists[a])?
                            }
                            _ => s.r[dst.id] = s.r[a],
                        },
                        Op::Format(dst, src) => {
                            format_text(&mut s.strings, &s.r, budget, current, dst, src)?
                        }
                        Op::Text(op, dst, a, b) => {
                            text(&mut s.strings, &mut s.r, budget, current, op, dst, (a, b))?
                        }
                        Op::Binary(bin, dst, a, b) => {
                            s.r[dst] = eval(bin, s.r[a], s.r[b], current)?
                        }
                        Op::Not(dst, a) => s.r[dst] = i64::from(s.r[a] == 0),
                        Op::Float(op, dst, a, b) => s.r[dst] = eval_float(op, &s.r, a, b, current)?,
                        Op::Math(op, dst, a) => s.r[dst] = math(op, &s.r, a, current)?,
                        Op::List(dst) => s.lists[dst.id].reset(dst.ty),
                        Op::Push(id, src) => s.push(id, src, budget, current)?,
                        Op::Put(id, k, src) => s.put(id, k, src, budget, current)?,
                        Op::Del(id, k) => s.remove(id, k, budget, current)?,
                        Op::Has(dst, id, k) => s.r[dst] = s.has(id, k, budget, current)?,
                        Op::Entries(dst, id, keys) => s.entries(dst, id, keys, budget, current)?,
                        Op::Len(dst, id) => s.r[dst] = s.lists[id].len() as i64,
                        Op::Get(dst, id, k, default) => {
                            s.get(dst, id, k, default, budget, current)?
                        }
                        Op::If(test, target) => {
                            if s.r[test] == 0 {
                                pc = target;
                            }
                        }
                        Op::Jump(target) => pc = target,
                        Op::Nop | Op::Verified => {}
                        Op::For(dst, source, target) => {
                            let limit = match source {
                                Source::Count(id) => s.r[id],
                                Source::FoldCount(id) => {
                                    let limit = s.r[id];
                                    if crate::reduce::dot(
                                        &self.code().ops[pc..target],
                                        pc,
                                        dst,
                                        limit,
                                        &mut s,
                                        budget,
                                    )? {
                                        pc = target;
                                        continue;
                                    }
                                    limit
                                }
                                Source::Json(id) => s.lists[id].array_len(current)?,
                                Source::Fold(id) => {
                                    if crate::reduce::run(
                                        &self.code().ops[pc..target],
                                        pc,
                                        dst,
                                        &s.lists[id],
                                        &mut s.r,
                                        budget,
                                    )? {
                                        pc = target;
                                        continue;
                                    }
                                    s.lists[id].len() as i64
                                }
                                Source::List(id) => s.lists[id].len() as i64,
                            };
                            if limit < 0 {
                                return Err(runtime(
                                    current,
                                    "negative_range",
                                    "Range count must be nonnegative.",
                                ));
                            }
                            if limit == 0 {
                                pc = target;
                            } else {
                                let frame = Frame {
                                    dst,
                                    source,
                                    pos: 0,
                                    limit,
                                };
                                frame.load(&mut s, budget, current)?;
                                frames.push(frame);
                            }
                        }
                        Op::Next(target) => {
                            let frame = frames.last_mut().expect("matched loop");
                            frame.pos += 1;
                            if frame.pos < frame.limit {
                                frame.load(&mut s, budget, target - 1)?;
                                pc = target;
                            } else {
                                frames.pop();
                            }
                        }
                        Op::Break(target) => {
                            frames.pop().expect("enclosing loop");
                            pc = target;
                        }
                        Op::Try(_) | Op::Catch(..) | Op::Spawn(_) | Op::Await(_) if !EXTENDED => {
                            unreachable!("compiler marked an extended instruction as ordinary")
                        }
                        Op::Try(handler) => handlers.push((handler, frames.len())),
                        Op::Catch(_, end) => {
                            handlers.pop().expect("checked try");
                            pc = end;
                        }
                        Op::Throw(src) => {
                            return Err(runtime(current, "thrown", s.strings[src].as_ref()));
                        }
                        Op::Assert(test) => {
                            if s.r[test] == 0 {
                                return Err(runtime(current, "assertion", "Assertion failed."));
                            }
                        }
                        Op::Await(index) => {
                            let mut task = tasks.remove(&index).expect("checked task");
                            task.wait(budget, current)?
                                .store(&mut s, self.code().calls[index].dst);
                        }
                        op @ (Op::Call(index) | Op::Spawn(index)) => {
                            let call = &self.code().calls[index];
                            let func = self.resolve(call);
                            let code = func.code();
                            // Account for setting up a new frame even on an untaken large branch.
                            let cost = code.initial.len() + code.lists + code.strings.len();
                            budget.charge_call(cost, current, depth)?;
                            let mut args = func.registers();
                            for &(src, dst) in &call.args {
                                match src.ty {
                                    Ty::Str => {
                                        args.strings[dst.id] = Arc::clone(&s.strings[src.id])
                                    }
                                    ty if ty.collection() => {
                                        args.lists[dst.id] =
                                            budget.copy_list(current, &s.lists[src.id])?
                                    }
                                    _ => args.r[dst.id] = s.r[src.id],
                                }
                            }
                            if EXTENDED && matches!(op, Op::Spawn(_)) {
                                let program = func.into_owned();
                                let task =
                                    crate::engine::Task::start(budget, current, move |child| {
                                        program.invoke(args, child, depth + 1)
                                    })?;
                                tasks.insert(index, task);
                            } else {
                                func.invoke(args, budget, depth + 1)?
                                    .store(&mut s, call.dst);
                            }
                        }
                        Op::Return(slot) => {
                            return Ok(match slot.ty {
                                ty if ty.collection() => {
                                    Output::List(std::mem::take(&mut s.lists[slot.id]))
                                }
                                Ty::Str => Output::Str(Arc::clone(&s.strings[slot.id])),
                                _ => Output::Scalar(s.r[slot.id]),
                            });
                        }
                    }
                }
                Err(runtime(
                    pc,
                    "step_limit",
                    format!("Execution exceeded {MAX_STEPS} steps."),
                ))
            })();
            if !EXTENDED {
                return outcome;
            }
            let Err(error) = outcome else { return outcome };
            let Some((handler, depth)) = handlers.pop() else {
                return Err(error);
            };
            frames.truncate(depth);
            let Op::Catch(dst, _) = self.code().ops[handler] else {
                unreachable!()
            };
            s.lists[dst] = crate::document::caught(error, &self.code().locations, budget, handler)?;
            pc = handler + 1;
        }
    }
}

struct Frame {
    dst: Slot,
    source: Source,
    pos: i64,
    limit: i64,
}

impl Frame {
    fn load(&self, s: &mut Registers, b: &mut Budget, pc: usize) -> Result<()> {
        match self.source {
            Source::Count(_) | Source::FoldCount(_) => s.r[self.dst.id] = self.pos,
            // Lists can only grow while in scope. Each visits the original length.
            Source::List(id) | Source::Fold(id) => s.load_item(self.dst, id, self.pos as usize),
            Source::Json(id) => s.json_item(self.dst, id, self.pos as usize, b, pc)?,
        }
        Ok(())
    }
}
