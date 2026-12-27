//! The compact front end lowers prefix expressions into the same typed instructions as JSON.
use crate::language::{Action, OPS, Ty};
use crate::{
    Error, MAX_BYTES, MAX_DEPTH, MAX_INPUTS, MAX_MODULES, MAX_ROWS, Program, Result, compiler,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[path = "declarations.rs"]
mod declarations;
#[path = "editing.rs"]
mod editing;
#[path = "generics.rs"]
mod generics;
#[path = "methods.rs"]
mod methods;
#[path = "sharing.rs"]
mod sharing;
#[path = "traits.rs"]
mod traits;
use crate::document::contracts::{Definition, Types, storage};
use methods::Signature;
#[path = "units.rs"]
mod units;
pub use editing::Repair;
pub use units::grouped as has_function_blocks;

type Signatures<'a> = dyn Fn(&str) -> Option<Signature> + 'a;
type Sources = BTreeMap<String, String>;

#[derive(Debug, Clone)]
struct Module {
    declared: Option<Ty>,
    function: Arc<Program>,
    params: Vec<String>,
    source: Arc<str>,
    dependencies: BTreeSet<String>,
}

/// A checked collection of compact functions. File names without .ai are function names.
#[derive(Debug, Clone, Default)]
pub struct Project {
    modules: BTreeMap<String, Module>,
    callers: BTreeMap<String, BTreeSet<String>>,
    bytes: usize,
    origins: BTreeMap<String, units::Origin>,
    templates: BTreeMap<String, generics::Template>,
}

/// Temporary, read-only view of an edit, before it is accepted.
pub struct Preview<'a> {
    base: &'a Project,
    edits: &'a BTreeMap<String, Module>,
}
impl Preview<'_> {
    pub fn function(&self, name: &str) -> Result<&Program> {
        self.base.check_entry(name)?;
        match self.edits.get(name) {
            Some(module) => Ok(&module.function),
            None => self.base.function(name),
        }
    }
}

impl Project {
    pub fn compile(files: &Sources) -> Result<Self> {
        Self::from_files(files)
    }

    pub fn revised(&self, edits: &Sources) -> Result<(Self, usize)> {
        let mut next = self.clone();
        let (count, ()) = next.apply(edits, |_| Ok(()))?;
        Ok((next, count))
    }

    /// Stage only changed modules and their transitive callers. An error in the
    /// parser, linker, or caller-supplied check leaves all live indexes untouched.
    pub fn apply<T>(
        &mut self,
        edits: &Sources,
        check: impl FnOnce(&Preview<'_>) -> Result<T>,
    ) -> Result<(usize, T)> {
        if self.templates.is_empty() {
            return self.compile_edits(edits, check);
        }
        // A failed specialization or preview must leave the live project intact.
        let mut next = self.clone();
        let expanded = next.specialize(edits)?;
        let answer = next.compile_edits(&expanded, check)?;
        *self = next;
        Ok(answer)
    }

    fn compile_edits<T>(
        &mut self,
        edits: &Sources,
        check: impl FnOnce(&Preview<'_>) -> Result<T>,
    ) -> Result<(usize, T)> {
        let mut count = self.modules.len();
        let mut bytes = self.bytes;
        let mut changed = BTreeSet::new();
        let mut queue = Vec::new();
        for (name, text) in edits {
            let valid = match name.split_once('.') {
                Some((prefix, stem)) => compiler::valid_name(prefix) && compiler::valid_name(stem),
                None => compiler::valid_name(name),
            };
            let registered_method = self.origins.get(name).is_some_and(|o| o.method.is_some())
                && name.split('.').all(compiler::valid_name);
            let specialized = name.contains('<') && self.origins.contains_key(name);
            if !valid && !registered_method && !specialized {
                return Err(Error::new(
                    "module_name",
                    name,
                    "Use an identifier or library.function.",
                ));
            }
            if let Some(old) = self.modules.get(name) {
                if old.source.as_ref() == text {
                    continue;
                }
                bytes -= old.source.len();
            } else {
                count += 1;
            }
            bytes += text.len();
            changed.insert(name.clone());
            queue.push(name.as_str());
        }
        if count == 0 || count > MAX_MODULES {
            return Err(Error::new(
                "module_count",
                "",
                format!("Supply 1 to {MAX_MODULES} functions."),
            ));
        }
        if bytes > MAX_BYTES {
            return Err(Error::new(
                "size_limit",
                "",
                format!("Project exceeds {MAX_BYTES} bytes."),
            ));
        }
        while let Some(name) = queue.pop() {
            if let Some(callers) = self.callers.get(name) {
                for caller in callers {
                    if changed.insert(caller.clone()) {
                        queue.push(caller);
                    }
                }
            }
        }
        let mut pending = BTreeMap::new();
        let mut headers = BTreeMap::new();
        for name in &changed {
            let text = edits
                .get(name)
                .map(String::as_str)
                .unwrap_or_else(|| &self.modules[name].source);
            let mut p = if let Some(origin) = self.origins.get(name) {
                let mut p = Parser::tokens(&origin.file, text, origin.line, origin.column)?;
                p.include_scope(origin)?;
                p.asynchronous = origin.asynchronous;
                p.parameters()?;
                p.check_trait_header(origin)?;
                p
            } else {
                Parser::header(&format!("{name}.ai"), text)?
            };
            let origin = self.origins.get(name);
            let file = origin.map_or(name.as_str(), |o| o.file.strip_suffix(".ai").unwrap());
            p.namespace = file.split_once('.').map(|(a, _)| a.to_owned());
            let mut signature = Signature::new(p.params.len(), p.named_output.as_deref(), origin);
            if name.contains('<') {
                signature.typed_args = p
                    .params
                    .iter()
                    .enumerate()
                    .filter_map(|(i, param)| p.named_inputs.get(param).map(|ty| (i, ty.clone())))
                    .collect();
            }
            headers.insert(name.as_str(), signature);
            pending.insert(name.clone(), p);
        }
        let signature = |name: &str| {
            headers.get(name).cloned().or_else(|| {
                self.modules.get(name).map(|m| {
                    let mut signature = Signature::new(
                        m.params.len(),
                        m.function.code().named_output.as_deref(),
                        self.origins.get(name),
                    );
                    if name.contains('<') {
                        signature.typed_args = m
                            .params
                            .iter()
                            .enumerate()
                            .filter_map(|(i, param)| {
                                m.function
                                    .code()
                                    .named_inputs
                                    .get(param)
                                    .map(|ty| (i, ty.clone()))
                            })
                            .collect();
                    }
                    signature
                })
            })
        };
        for parser in pending.values_mut() {
            parser.body(&signature)?;
        }
        let mut staged = BTreeMap::<String, Module>::new();
        for group in units::groups(&pending) {
            let ids: BTreeMap<_, _> = group
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), i))
                .collect();
            let mut compiled = Vec::with_capacity(group.len());
            let mut modules = Vec::with_capacity(group.len());
            let mut signatures = BTreeMap::new();
            for name in &group {
                let p = &pending[name];
                if group.len() > 1 || p.calls.values().any(|c| c == name) {
                    let ty = p.declared.ok_or_else(|| {
                        p.error(0, "cycle", format!("Declare the return type of recursive function '{name}' after its inputs, e.g. -> int."))
                    })?;
                    signatures.insert(name.clone(), (p.inputs.clone(), p.params.clone(), ty));
                }
            }

            for name in group {
                let p = pending.remove(&name).unwrap();
                let mut links = compiler::Links::new();
                for (pc, callee) in &p.calls {
                    let link = if let Some((inputs, names, ty)) = signatures.get(callee) {
                        compiler::Link::member(ids[callee], inputs, names, *ty)?
                    } else {
                        let target = staged.get(callee).unwrap_or_else(|| &self.modules[callee]);
                        compiler::Link::direct(&target.function, &target.params)
                    };
                    links.insert(*pc, link);
                }
                let source = edits
                    .get(&name)
                    .map(|s| Arc::from(s.as_str()))
                    .unwrap_or_else(|| self.modules[&name].source.clone());
                modules.push((
                    name,
                    source,
                    p.params.clone(),
                    p.declared,
                    p.calls.values().cloned().collect(),
                ));
                compiled.push(p.finish(&links)?);
            }
            // Every entry can reach the other members. Runtime depth checks
            // account for dynamic calls within a group.
            let depth = compiled.iter().map(|code| code.depth).max().unwrap();
            for code in &mut compiled {
                code.depth = depth;
            }
            let group: Arc<[_]> = compiled.into();
            for (index, (name, source, params, declared, dependencies)) in
                modules.into_iter().enumerate()
            {
                let function = Arc::new(Program {
                    group: group.clone(),
                    index,
                });
                staged.insert(
                    name,
                    Module {
                        function,
                        source,
                        params,
                        declared,
                        dependencies,
                    },
                );
            }
        }
        self.check_contracts(&staged)?;
        let answer = check(&Preview {
            base: self,
            edits: &staged,
        })?;
        for (name, module) in staged {
            if let Some(old) = self.modules.get(&name) {
                for dep in old.dependencies.difference(&module.dependencies) {
                    let callers = self.callers.get_mut(dep).unwrap();
                    callers.remove(&name);
                    if callers.is_empty() {
                        self.callers.remove(dep);
                    }
                }
            }
            for dep in &module.dependencies {
                self.callers
                    .entry(dep.clone())
                    .or_default()
                    .insert(name.clone());
            }
            self.modules.insert(name, module);
        }
        self.bytes = bytes;
        Ok((changed.len(), answer))
    }

    fn module(&self, name: &str) -> Result<&Module> {
        self.modules
            .get(name)
            .ok_or_else(|| Error::new("function", name, format!("Missing {name}.ai.")))
    }

    pub fn function(&self, name: &str) -> Result<&Program> {
        self.check_entry(name)?;
        Ok(&self.module(name)?.function)
    }
    pub fn source(&self, name: &str) -> Result<&str> {
        Ok(&self.module(name)?.source)
    }

    pub fn revised_bodies(&self, bodies: &Sources) -> Result<(Self, usize)> {
        self.revised(&self.expand_bodies(bodies)?)
    }
    /// Replace bodies while retaining parameter order and types.
    pub fn expand_bodies(&self, bodies: &Sources) -> Result<Sources> {
        let mut edits = BTreeMap::new();
        for (name, body) in bodies {
            self.module(name)?;
            let body = body.trim_start_matches('\u{feff}');
            if body
                .lines()
                .flat_map(line_words)
                .next()
                .and_then(|ty| storage(&self.modules[name].function.code().types, ty))
                .is_some()
            {
                return Err(Error::new(
                    "signature",
                    name,
                    "Body changes cannot add inputs. Use edit for a new header.",
                ));
            }
            let mut source = self.header(name, true);
            if self.modules[name].declared.is_some() {
                source.push_str(&format!(
                    "-> {} ",
                    self.modules[name].function.result_name()
                ));
            }
            source.push_str(body);
            edits.insert(name.clone(), source);
        }
        Ok(edits)
    }

    fn header(&self, name: &str, omit_receiver: bool) -> String {
        let func = &self.modules[name].function;
        let mut line = String::new();
        for param in &self.modules[name].params {
            if omit_receiver
                && param == "self"
                && self
                    .origins
                    .get(name)
                    .and_then(|o| o.method.as_ref())
                    .is_some_and(|(_, m)| m != "new")
            {
                continue;
            }
            line.push_str(&format!("{} {param} ", func.input_name(param)));
        }
        line
    }

    fn signature(&self, name: &str) -> String {
        format!(
            "{}{name} {}-> {}\n",
            if self.origins.get(name).is_some_and(|o| o.asynchronous) {
                "async "
            } else {
                ""
            },
            self.header(name, false),
            self.modules[name].function.result_name()
        )
    }

    /// A short index of every function in the project.
    pub fn signatures(&self) -> String {
        self.api("")
    }
    pub fn api(&self, prefix: &str) -> String {
        self.modules
            .keys()
            .filter(|name| {
                name.starts_with(prefix) && !name.contains('<') && self.check_entry(name).is_ok()
            })
            .map(|name| self.signature(name))
            .chain(
                self.templates
                    .iter()
                    .filter(|(name, t)| name.starts_with(prefix) && !t.origin.private)
                    .map(|(_, t)| t.signature.clone()),
            )
            .collect()
    }

    /// Share dependency signatures once across the requested bodies.
    pub fn focus(&self, names: &[String]) -> Result<String> {
        let selected = names.iter().collect::<BTreeSet<_>>();
        if selected.is_empty() {
            return Err(Error::new("function", "", "Select at least one function."));
        }
        let mut result = String::new();
        let mut deps = BTreeSet::new();
        for &name in &selected {
            let function = self.function(name)?;
            result.push_str(&format!(
                "{name} -> {}\n{}\n",
                function.result_name(),
                self.packed_function(name)
            ));
            deps.extend(self.modules[name].dependencies.iter());
        }
        for name in deps.difference(&selected) {
            result.push_str(&self.signature(name));
        }
        Ok(result)
    }

    fn packed_function(&self, name: &str) -> String {
        let constants = pack(self.shared(name));
        let body = pack(&self.modules[name].source);
        if let Some((owner, method)) = self.origins.get(name).and_then(|o| o.method.as_ref()) {
            let target = self.origins[name]
                .contract
                .as_ref()
                .map_or_else(|| owner.clone(), |c| format!("{c} for {owner}"));
            format!("{constants} impl {target} fn {method} {body} end end")
        } else if self.origins.get(name).is_some_and(|o| o.asynchronous) {
            format!("{constants} async fn {name} {body} end")
                .trim_start()
                .to_owned()
        } else if constants.is_empty() {
            body
        } else {
            format!("{constants} fn {name} {body} end")
        }
    }
    /// One packed body with only the signatures it uses and names of its direct callers.
    pub fn context(&self, name: &str) -> Result<String> {
        let func = self.function(name)?;
        let file = self
            .origins
            .get(name)
            .map_or_else(|| format!("{name}.ai"), |o| format!("{}::{name}", o.file));
        let mut result = format!(
            "{file} -> {}\n{}\n",
            func.result_name(),
            self.packed_function(name)
        );
        for dependency in &self.modules[name].dependencies {
            result.push_str(&self.signature(dependency));
        }
        let callers = self
            .callers
            .get(name)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>();
        if !callers.is_empty() {
            result.push_str(&format!("called by {}\n", callers.join(" ")));
        }
        Ok(result)
    }
}

pub(crate) fn single(text: &str) -> Result<Program> {
    if units::grouped(text) {
        let files = Sources::from([("main".into(), text.into())]);
        return Ok(Project::compile(&files)?.function("main")?.clone());
    }
    let mut parser = Parser::header("source", text)?;
    if parser.declared.is_some() {
        let count = parser.params.len();
        parser.body(&|n| (n == "main").then(|| Signature::new(count, None, None)))?;
        let mut links = compiler::Links::new();
        for pc in parser.calls.keys() {
            links.insert(
                *pc,
                compiler::Link::member(
                    0,
                    &parser.inputs,
                    &parser.params,
                    parser.declared.unwrap(),
                )?,
            );
        }
        return parser.finish(&links).map(Program::single);
    }
    parser.body(&|_| None)?;
    parser.finish(&Default::default()).map(Program::single)
}

/// Remove comments and layout without resolving any external functions.
pub fn pack(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .lines()
        .flat_map(line_words)
        .collect::<Vec<_>>()
        .join(" ")
}

// Share token boundaries with pack. A quoted JSON literal counts as one word.
fn line_words(mut rest: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        if rest.is_empty() || rest.starts_with('#') {
            return None;
        }
        let mut quoted = false;
        let mut escaped = false;
        let mut end = rest.len();
        for (i, ch) in rest.char_indices() {
            if escaped {
                escaped = false;
            } else if ch == '\\' && quoted {
                escaped = true;
            } else if ch == '"' {
                quoted = !quoted;
            } else if !quoted && (ch == '#' || ch.is_whitespace()) {
                end = i;
                break;
            }
        }
        let (word, tail) = rest.split_at(end);
        rest = tail;
        Some(word)
    })
}

#[derive(Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    line: usize,
    position: usize,
}

struct Parser<'a> {
    file: String,
    namespace: Option<String>,
    declared: Option<Ty>,
    asynchronous: bool,
    types: Types,
    scope: Arc<sharing::Scope>,
    method: Option<(String, String)>,
    bindings: BTreeMap<String, String>,
    blocks: Vec<Vec<String>>,
    named_inputs: BTreeMap<String, String>,
    named_output: Option<String>,
    words: Vec<Word<'a>>,
    pos: usize,
    inputs: Value,
    params: Vec<String>,
    rows: Vec<Value>,
    locations: Vec<String>,
    calls: BTreeMap<usize, String>,
    tasks: BTreeMap<String, (usize, Value)>,
    next_id: usize,
    aliases: Vec<(&'a str, Value)>,
}

fn reserved(name: &str) -> bool {
    name.starts_with("__")
        || Ty::parse(name).is_some()
        || matches!(
            name,
            "true"
                | "false"
                | "count"
                | "any"
                | "all"
                | "sum"
                | "prod"
                | "map"
                | "filter"
                | "zip"
                | "spawn"
                | "await"
                | "async"
                | "call"
        )
        || OPS.iter().any(|(op, _)| *op == name)
}

impl<'a> Parser<'a> {
    fn header(file: &str, source: &'a str) -> Result<Self> {
        Self::with_offset(file, source, 1, 1)
    }
    fn with_offset(file: &str, source: &'a str, first: usize, col: usize) -> Result<Self> {
        let mut parser = Self::tokens(file, source, first, col)?;
        parser.parameters()?;
        Ok(parser)
    }
    fn tokens(file: &str, source: &'a str, first: usize, col: usize) -> Result<Self> {
        let mut words = vec![];
        for (line, text) in source.trim_start_matches('\u{feff}').lines().enumerate() {
            for (i, text) in line_words(text).enumerate() {
                let position = if line == 0 { col + i } else { i + 1 };
                if words.len() >= MAX_ROWS * 8 || (text.len() > 64 && !text.starts_with('"')) {
                    return Err(Error::new(
                        "word_limit",
                        format!("{file}:{}:{}", line + first, position),
                        "Too many words or a non-string word exceeds 64 bytes.",
                    ));
                }
                words.push(Word {
                    text,
                    line: line + first,
                    position,
                });
            }
        }
        Ok(Parser {
            types: Types::new(),
            scope: Arc::default(),
            method: None,
            bindings: BTreeMap::new(),
            blocks: vec![],
            named_inputs: BTreeMap::new(),
            named_output: None,
            file: file.to_owned(),
            namespace: None,
            declared: None,
            asynchronous: false,
            words,
            pos: 0,
            inputs: json!({}),
            params: vec![],
            rows: vec![],
            locations: vec![],
            calls: BTreeMap::new(),
            tasks: BTreeMap::new(),
            next_id: 0,
            aliases: vec![],
        })
    }
    fn parameters(&mut self) -> Result<()> {
        let p = self;
        while let Some(base) = p.peek().and_then(|name| storage(&p.types, name)) {
            let ty = p.take()?;
            let name = p.name()?;
            if !p.inputs[name].is_null() {
                return Err(p.error(p.pos - 1, "duplicate", format!("Repeated input '{name}'.")));
            }
            if p.params.len() == MAX_INPUTS {
                return Err(p.error(p.pos - 1, "input_limit", "Too many inputs."));
            }
            p.inputs[name] = json!(base.name());
            if p.types.contains_key(ty) {
                p.named_inputs.insert(name.to_owned(), ty.to_owned());
                if !matches!(p.types.get(ty), Some(Definition::Alias(_))) {
                    p.expect_type(p.pos - 2, ty, &json!(name))?;
                }
            }
            p.params.push(name.to_owned());
        }
        if p.peek() == Some("->") {
            p.take()?;
            let ty = p.take()?;
            if p.types.contains_key(ty) {
                p.named_output = Some(ty.to_owned());
            }
            p.declared = Some(storage(&p.types, ty).ok_or_else(|| {
                p.error(p.pos - 1, "return_type", "Expected a return type after ->.")
            })?);
        }
        if let Some((ty, m)) = &p.method
            && m == "new"
        {
            if p.declared.is_some() && p.named_output.as_ref() != Some(ty) {
                return Err(p.error(
                    p.pos - 1,
                    "constructor",
                    format!("Constructor must return {ty}."),
                ));
            }
            p.named_output = Some(ty.clone());
            p.declared = Some(Ty::Json);
        }
        Ok(())
    }

    fn path(&self, at: usize) -> String {
        match self.words.get(at) {
            Some(w) => format!("{}:{}:{}", self.file, w.line, w.position),
            None => format!("{}:eof", self.file),
        }
    }

    fn error(&self, at: usize, code: &'static str, message: impl Into<String>) -> Error {
        Error::new(code, self.path(at), message)
    }

    fn peek(&self) -> Option<&'a str> {
        self.words.get(self.pos).map(|w| w.text)
    }

    fn take(&mut self) -> Result<&'a str> {
        let word = self
            .peek()
            .ok_or_else(|| self.error(self.pos, "incomplete", "Expected another word."))?;
        self.pos += 1;
        Ok(word)
    }

    fn name(&mut self) -> Result<&'a str> {
        let name = self.take()?;
        if !compiler::valid_name(name)
            || reserved(name)
            || self.tasks.contains_key(name)
            || (name == "make" && !self.types.is_empty())
        {
            return Err(self.error(
                self.pos - 1,
                "name",
                format!("'{name}' is not a valid free name. Avoid keywords and __ prefixes."),
            ));
        }
        Ok(name)
    }

    fn temp(&mut self) -> Value {
        self.next_id += 1;
        Value::String(format!("__{}", self.next_id))
    }

    fn emit(&mut self, at: usize, row: Value) -> Result<()> {
        if self.rows.len() == MAX_ROWS {
            return Err(self.error(
                at,
                "row_limit",
                format!("Exceeds {MAX_ROWS} lowered instructions."),
            ));
        }
        self.locations.push(self.path(at));
        self.rows.push(row);
        Ok(())
    }

    fn body(&mut self, signatures: &Signatures<'_>) -> Result<()> {
        while self.peek().is_some() {
            let at = self.pos;
            let op = self.take()?;
            let row = match op {
                "spawn" => {
                    let name = self.name()?;
                    if self.take()? != "call" {
                        return Err(self.error(at,"async","Use spawn HANDLE call FUNCTION ARGS."));
                    }
                    let dst = self.call_expr(at,signatures,0,true)?;
                    let index = self.rows.len()-1;
                    let row = self.rows[index].as_array_mut().expect("call instruction");
                    row[0]=json!("@spawn");
                    row.push(json!(name));
                    self.tasks.insert(name.to_owned(),(index,dst));
                    continue;
                }
                "exec"|"write"|"append"|"save"=>json!([op,self.expr(signatures,0)?,self.expr(signatures,0)?]),
                "const"|"set"=>{
                    let name=self.name()?;
                    let start=self.pos;
                    let value=self.expr(signatures,0)?;
                    self.bind_local(name,&value,start);
                    json!([if op=="const" {"@const"} else {"set"},name,value])
                },
                "new" => json!([op,self.name()?,self.take()?]),
                "put" => json!([op,self.name()?,self.expr(signatures,0)?,self.expr(signatures,0)?]),
                "push" | "del" | "each" | "range" => {
                    let name = self.name()?;
                    let value = self.expr(signatures, 0)?;
                    json!([op, name, value])
                }
                "list" => json!([op, self.name()?]),
                "catch" => json!([op,self.name()?]),
                "try" => json!([op]),
                "throw" | "if" | "assert" | "return" => {
                    let value=self.expr(signatures,0)?;
                    if op=="return" && let Some(name)=self.named_output.clone() {
                        self.expect_type(at,&name,&value)?;
                    }
                    json!([op,value])
                },
                "else" | "end" | "break" => json!([op]),
                _ => return Err(self.error(at, "statement", format!("Unexpected '{op}'. Use const, set, new, list, push, put, del, exec, write, append, save, if, else, end, range, each, break, assert or return."))),
            };
            if !self.types.is_empty() {
                if matches!(op, "put" | "del") {
                    self.check_key(at, &row[1], &row[2])?;
                }
                if matches!(op, "else" | "end" | "catch")
                    && let Some(names) = self.blocks.pop()
                {
                    for name in names {
                        self.bindings.remove(&name);
                    }
                }
                if matches!(op, "if" | "else" | "range" | "each" | "try" | "catch") {
                    self.blocks.push(vec![]);
                }
            }
            self.emit(at, row)?;
        }
        if let Some((name, (pc, _))) = self.tasks.first_key_value() {
            return Err(Error::new(
                "await",
                &self.locations[*pc],
                format!("Missing await {name}."),
            ));
        }
        Ok(())
    }

    fn call_expr(
        &mut self,
        at: usize,
        signatures: &Signatures<'_>,
        depth: usize,
        asynchronous: bool,
    ) -> Result<Value> {
        let raw = self.take()?;
        let name = match &self.namespace {
            Some(prefix) if !raw.contains('.') => format!("{prefix}.{raw}"),
            _ => raw.to_owned(),
        };
        if let Some(signature) = signatures(&name)
            && signature.asynchronous != asynchronous
        {
            return Err(self.error(
                at,
                "async",
                if asynchronous {
                    format!("Declare {name} with async fn before using spawn or await.")
                } else {
                    format!("Use await call {name} or spawn a task.")
                },
            ));
        }
        self.invoke(at, name, None, signatures, depth)
    }

    fn expr(&mut self, signatures: &Signatures<'_>, depth: usize) -> Result<Value> {
        let at = self.pos;
        if depth >= MAX_DEPTH {
            return Err(self.error(at, "expression_depth", "Split this expression using set."));
        }
        let word = self.take()?;
        if word.starts_with('"') {
            let literal = serde_json::from_str::<String>(word)
                .map_err(|e| self.error(at, "string", format!("Invalid quoted string. {e}")))?;
            return Ok(json!({"str": literal}));
        }
        match word {
            "make" if !self.types.is_empty() => return self.make(at, signatures, depth),
            _ if !self.types.is_empty()
                && word
                    .split_once('.')
                    .is_some_and(|(name, _)| compiler::valid_name(name)) =>
            {
                return self.dotted(word, at, signatures, depth);
            }
            "[]" => {
                let dst = self.temp();
                self.emit(at, json!(["new", dst, "array"]))?;
                return Ok(dst);
            }
            "none" | "some" | "present" => {
                let dst = self.temp();
                let row = if word == "none" {
                    json!([word, dst])
                } else {
                    json!([word, dst, self.expr(signatures, depth + 1)?])
                };
                self.emit(at, row)?;
                return Ok(dst);
            }
            "as" | "unwrap" => {
                let ty = self.take()?;
                let expr = self.expr(signatures, depth + 1)?;
                let dst = self.temp();
                if self.types.contains_key(ty) {
                    let base = storage(&self.types, ty).unwrap();
                    if word == "as" && base == Ty::Json {
                        self.expect_type(at, ty, &expr)?;
                        return Ok(expr);
                    }
                    self.emit(at, json!([word, dst, base.name(), expr]))?;
                    self.expect_type(at, ty, &dst)?;
                } else {
                    self.emit(at, json!([word, dst, ty, expr]))?;
                }
                return Ok(dst);
            }
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "if" | "try" => {
                let dst = self.temp();
                if word == "try" {
                    self.emit(at, json!(["try"]))?;
                } else {
                    let condition = self.expr(signatures, depth + 1)?;
                    self.emit(at, json!(["if", condition]))?;
                }
                let yes = self.expr(signatures, depth + 1)?;
                self.emit(at, json!(["@yield", dst, yes]))?;
                if word == "try" {
                    if self.take()? != "catch" {
                        return Err(self.error(
                            self.pos - 1,
                            "catch",
                            "Use try EXPR catch error FALLBACK.",
                        ));
                    }
                    let error = self.name()?;
                    self.emit(at, json!(["catch", error]))?;
                } else {
                    self.emit(at, json!(["else"]))?;
                }
                let no = self.expr(signatures, depth + 1)?;
                if let Some(ty) = self.known(&yes)
                    && self.known(&no).as_ref() == Some(&ty)
                {
                    self.remember(&dst, &ty);
                }
                self.emit(at, json!(["@yield", dst, no]))?;
                self.emit(at, json!(["end"]))?;
                return Ok(dst);
            }
            "count" | "any" | "all" => {
                let dst = self.temp();
                let initial = match word {
                    "count" => json!(0),
                    "any" => json!(false),
                    _ => json!(true),
                };
                self.emit(at, json!(["set", dst, initial]))?;
                let (item, blocks) = self.stream(signatures, depth + 1, true)?;
                let name = self.name()?;
                self.aliases.push((name, item));
                let test = self.expr(signatures, depth + 1)?;
                self.aliases.pop();
                if word == "count" {
                    self.emit(at, json!(["if", test]))?;
                    self.emit(at, json!(["add", dst, dst, 1]))?;
                } else {
                    // End the innermost stream as soon as the answer is known.
                    let done = self.temp();
                    self.emit(at, json!(["eq", done, test, word == "any"]))?;
                    self.emit(at, json!(["if", done]))?;
                    self.emit(at, json!(["set", dst, word == "any"]))?;
                    self.emit(at, json!(["break"]))?;
                }
                for _ in 0..=blocks {
                    self.emit(at, json!(["end"]))?;
                }
                return Ok(dst);
            }
            "sum" | "prod" | "filter" | "map" | "zip" | "range" => {
                let dst = self.temp();
                // The item type is known only after lowering the stream body.
                let init = self.rows.len();
                self.emit(at, json!(["@init"]))?;
                if !matches!(word, "sum" | "prod") {
                    self.pos -= 1;
                }
                let (item, blocks) = self.stream(signatures, depth + 1, false)?;
                self.emit(at, json!(["@collect", dst, item, init, word, blocks]))?;
                for _ in 0..blocks {
                    self.emit(at, json!(["end"]))?;
                }
                return Ok(dst);
            }
            "call" => return self.call_expr(at, signatures, depth, false),
            "await" if self.peek() == Some("call") => {
                self.take()?;
                return self.call_expr(at, signatures, depth, true);
            }
            "await" => {
                let handle = self.take()?;
                let (spawn, dst) = self.tasks.remove(handle).ok_or_else(|| {
                    self.error(
                        at,
                        "await",
                        format!("Unknown or already awaited task {handle}."),
                    )
                })?;
                self.emit(at, json!(["@await", spawn]))?;
                return Ok(dst);
            }
            _ => {}
        }
        if let Some((_, action)) = OPS.iter().find(|(op, _)| *op == word)
            && matches!(
                action,
                Action::Binary(_)
                    | Action::Not
                    | Action::Len
                    | Action::Get
                    | Action::Math(_)
                    | Action::Extra(
                        crate::document::Extra::Fetch
                            | crate::document::Extra::Post
                            | crate::document::Extra::Http
                            | crate::document::Extra::Tcp
                            | crate::document::Extra::Udp
                            | crate::document::Extra::Query
                            | crate::document::Extra::Read
                            | crate::document::Extra::Load
                            | crate::document::Extra::Exists
                            | crate::document::Extra::Parse
                            | crate::document::Extra::Dump
                    )
                    | Action::Keys
                    | Action::Values
                    | Action::Has
                    | Action::Lookup
                    | Action::Text(_)
                    | Action::Format
            )
        {
            let dst = self.temp();
            let mut row = vec![json!(word), dst.clone()];
            for _ in 1..action.args().len() {
                row.push(self.expr(signatures, depth + 1)?);
            }
            if matches!(word, "get" | "lookup" | "has") && !self.scope.hidden.is_empty() {
                self.check_key(at, &row[2], &row[3])?;
            }
            self.emit(at, Value::Array(row))?;
            return Ok(dst);
        }
        if let Ok(n) = word.parse::<i64>() {
            return Ok(Value::from(n));
        }
        if word.contains(['.', 'e', 'E'])
            && let Ok(x) = word.parse::<f64>()
        {
            if !x.is_finite() {
                return Err(self.error(at, "non_finite", "Float literal must be finite."));
            }
            return Ok(json!(x));
        }
        if !compiler::valid_name(word) || reserved(word) {
            return Err(self.error(
                at,
                "expression",
                format!("Expected an expression, found '{word}'."),
            ));
        }
        Ok(self
            .aliases
            .iter()
            .rev()
            .find(|(name, _)| *name == word)
            .map_or_else(|| Value::from(word), |(_, value)| value.clone()))
    }

    // Return the current element and number of open blocks. Map/filter chains
    // share a loop, so a reduction never allocates the intermediate vectors.
    fn stream(
        &mut self,
        signatures: &Signatures<'_>,
        depth: usize,
        nested: bool,
    ) -> Result<(Value, usize)> {
        let at = self.pos;
        if depth >= MAX_DEPTH {
            return Err(self.error(at, "expression_depth", "Split this list expression."));
        }
        match self.peek() {
            Some("map" | "filter") => {
                let op = self.take()?;
                let (item, blocks) = self.stream(signatures, depth + 1, true)?;
                let name = self.name()?;
                self.aliases.push((name, item.clone()));
                let expr = self.expr(signatures, depth + 1)?;
                self.aliases.pop();
                if op == "filter" {
                    self.emit(at, json!(["if", expr]))?;
                    Ok((item, blocks + 1))
                } else if nested {
                    // Validate the mapped element even if a later map ignores it.
                    let dst = self.temp();
                    self.emit(at, json!(["@scalar", dst, expr]))?;
                    Ok((dst, blocks))
                } else {
                    Ok((expr, blocks))
                }
            }
            Some("zip") => {
                self.take()?;
                let left = self.expr(signatures, depth + 1)?;
                let right = self.expr(signatures, depth + 1)?;
                let a = self.name()?;
                let b = self.name()?;
                if a == b {
                    return Err(self.error(
                        self.pos - 1,
                        "duplicate",
                        "Use two distinct zip variables.",
                    ));
                }
                let (n, m, same) = (self.temp(), self.temp(), self.temp());
                self.emit(at, json!(["len", n, left]))?;
                self.emit(at, json!(["len", m, right]))?;
                self.emit(at, json!(["eq", same, n, m]))?;
                self.emit(at, json!(["assert", same]))?;
                let (i, x, y) = (self.temp(), self.temp(), self.temp());
                self.emit(at, json!(["range", i, n]))?;
                self.emit(at, json!(["get", x, left, i]))?;
                self.emit(at, json!(["get", y, right, i]))?;
                self.aliases.extend([(a, x), (b, y)]);
                let expr = self.expr(signatures, depth + 1)?;
                self.aliases.truncate(self.aliases.len() - 2);
                if !nested {
                    return Ok((expr, 1));
                }
                let dst = self.temp();
                self.emit(at, json!(["@scalar", dst, expr]))?;
                Ok((dst, 1))
            }
            _ => {
                let op = if self.peek() == Some("range") {
                    self.take()?;
                    "range"
                } else {
                    "each"
                };
                let source = self.expr(signatures, depth + 1)?;
                let item = self.temp();
                self.emit(at, json!([op, item, source]))?;
                Ok((item, 1))
            }
        }
    }

    fn finish(self, links: &compiler::Links) -> Result<crate::vm::Code> {
        let mut doc = json!({});
        doc["inputs"] = self.inputs;
        doc["code"] = Value::Array(self.rows);
        let mut program = compiler::compile(&doc, Some(links)).map_err(|err| {
            let mut err = crate::locate(err, &self.locations);
            if err.path == "/code" {
                err.path = format!("{}:eof", self.file);
                err.message = "Finish with return followed by a value.".into();
            }
            err
        })?;
        if let Some(want) = self.declared
            && want != program.ty()
        {
            return Err(Error::new(
                "return_type",
                self.locations.last().cloned().unwrap_or_default(),
                format!(
                    "Declared {}, returned {}.",
                    want.name(),
                    program.ty().name()
                ),
            ));
        }
        for (name, spec) in &self.scope.contracts {
            program.trait_info[name] = json!(&spec.methods);
        }
        program.asynchronous = self.asynchronous;
        program.types = self.types;
        program.named_inputs = self.named_inputs;
        program.named_output = self.named_output;
        program.locations = self.locations;
        Ok(program)
    }
}
