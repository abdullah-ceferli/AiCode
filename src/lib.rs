//! Compile compact or JSON source once and run it with one or more sets of arguments.
#![forbid(unsafe_code)]

mod common;
mod compact;
mod compiler;
mod data;
mod database;
mod document;
mod engine;
mod files;
mod json_input;
mod language;
pub mod native;
mod network;
mod reduce;
mod vm;
pub mod web;

pub use common::*;
use serde_json::Value;

pub use compact::{Preview, Project, Repair, has_function_blocks, pack};
pub use language::schema;
pub use vm::Program;

pub const GUIDE: &str = include_str!("../PROMPT.md");
pub const JSON_GUIDE: &str = include_str!("../GUIDE.md");

/// Machine-readable, versioned facts for host tools.
pub fn info() -> Value {
    serde_json::json!({
        "version":env!("CARGO_PKG_VERSION"),
        "protocol":1,
        "features":["function_blocks","typed_recursion","constants","native_scalar_loops","structs","enums","type_aliases","classes","methods","constructors","shared_types","traits","interfaces","generic_functions","visibility","try_catch","throw","optional_values","async_functions","spawn","await","project_environments","dependency_lock","local_registry","package_publish","auto_install","web_routes","http_server","middleware","request_transactions"],
        "types":data::Ty::ALL.map(data::Ty::name),
        "limits":{
            "bytes":MAX_BYTES,"instructions":MAX_ROWS,"steps":MAX_STEPS,
            "items":MAX_ITEMS,"text_bytes":MAX_TEXT_BYTES,"inputs":MAX_INPUTS,
            "name":MAX_NAME,"modules":MAX_MODULES,"depth":MAX_DEPTH,"tasks":MAX_TASKS
        },
        "session":["api","focus","brief","source","audit","describe","run","edit","body","patch","fix","test"]
    })
}

impl Program {
    pub fn compile(source: &str) -> Result<Self> {
        if source.len() > MAX_BYTES {
            return Err(Error::new(
                "size_limit",
                "",
                format!("Maximum source size is {MAX_BYTES} bytes."),
            ));
        }
        let source = source.trim_start_matches('\u{feff}').trim_start();
        if source.starts_with(['{', '[']) {
            compiler::compile(&parse_json(source)?, None).map(Self::single)
        } else {
            compact::single(source)
        }
    }

    pub fn run_json(&self, input: &str) -> Result<Value> {
        self.run(&parse_json(input)?)
    }
}
