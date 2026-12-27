//! Compile a route table once. Both the CLI and Rust hosts use the same dispatch path.
use crate::{Access, Error, MAX_BYTES, Program, Project, Result, database, parse_json};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MAX_ROUTES: usize = 256;
const MAX_MIDDLEWARE: usize = 8;
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    middleware: Vec<String>,
    routes: BTreeMap<String, Chain>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Chain {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone)]
struct Step {
    name: String,
    program: Program,
    needs_request: bool,
}
struct Route {
    method: String,
    pattern: String,
    parts: Vec<String>,
    // Literal segments win at the first point where matching templates differ.
    rank: Vec<bool>,
    steps: Vec<Step>,
}

/// An immutable, checked application. Access grants are supplied per request.
pub struct App {
    routes: Vec<Route>,
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub status: u16,
    pub body: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
}
impl Response {
    fn new(status: u16, body: Value) -> Self {
        Self {
            status,
            body,
            allow: Vec::new(),
        }
    }
    fn error(status: u16, code: &str) -> Self {
        Self::new(status, json!({"error":code}))
    }
    fn explicit(value: &Value) -> Result<Option<Self>> {
        let Some(map) = value.as_object() else {
            return Ok(None);
        };
        if !(map.contains_key("status") && map.contains_key("body")) {
            return Ok(None);
        }
        let invalid = || {
            Error::new(
                "web_response",
                "status",
                "Use only status (200..599) and body. Status 204, 205 or 304 needs a null body.",
            )
        };
        let status = map["status"]
            .as_u64()
            .filter(|v| (200..=599).contains(v))
            .ok_or_else(invalid)? as u16;
        if map.len() != 2 || (matches!(status, 204 | 205 | 304) && !map["body"].is_null()) {
            return Err(invalid());
        }
        Ok(Some(Self::new(status, map["body"].clone())))
    }
}

fn config_error(path: &str, message: &str) -> Error {
    Error::new("web_route", path, message)
}
fn segments(path: &str) -> Option<Vec<&str>> {
    if path == "/" {
        return Some(vec![]);
    }
    let parts = path.strip_prefix('/')?.split('/').collect::<Vec<_>>();
    (parts.len() <= 32 && parts.iter().all(|s| !matches!(*s, "" | "." | ".."))).then_some(parts)
}
fn template(pattern: &str) -> Result<Vec<String>> {
    let bad = || {
        config_error(
            pattern,
            "Use an absolute route with literal segments or unique :name parameters.",
        )
    };
    let parts = segments(pattern).ok_or_else(bad)?;
    let mut names = BTreeSet::new();
    for part in &parts {
        if let Some(name) = part.strip_prefix(':') {
            if !names.insert(name)
                || name.len() > crate::MAX_NAME
                || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(bad());
            }
        } else if !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        {
            return Err(bad());
        }
    }
    Ok(parts.into_iter().map(String::from).collect())
}

fn decode(raw: &str, query: bool) -> Option<String> {
    let bytes = raw.as_bytes();
    for (pos, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && !bytes
                .get(pos + 1..pos + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        {
            return None;
        }
    }
    let replaced;
    let input = if query && raw.contains('+') {
        replaced = raw.replace('+', " ");
        &replaced
    } else {
        raw
    };
    let value = percent_decode_str(input).decode_utf8().ok()?.into_owned();
    if value.chars().any(char::is_control)
        || (!query && (value.contains(['/', '\\']) || matches!(value.as_str(), "." | "..")))
    {
        return None;
    }
    Some(value)
}
struct Target {
    path: String,
    parts: Vec<String>,
    query: BTreeMap<String, String>,
}
impl Target {
    fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 8192 || raw.contains('#') || raw.bytes().any(|b| b <= 32 || b == 127) {
            return None;
        }
        let (path, q) = raw.split_once('?').unwrap_or((raw, ""));
        let parts = segments(path)?
            .into_iter()
            .map(|s| decode(s, false))
            .collect::<Option<Vec<_>>>()?;
        let mut query = BTreeMap::new();
        if !q.is_empty() {
            for pair in q.split('&') {
                let (key, val) = pair.split_once('=').unwrap_or((pair, ""));
                let key = decode(key, true)?;
                if key.is_empty()
                    || query.len() >= 128
                    || query.insert(key, decode(val, true)?).is_some()
                {
                    return None;
                }
            }
        }
        Some(Self {
            path: format!("/{}", parts.join("/")),
            parts,
            query,
        })
    }
}

impl App {
    /// Validate all route patterns and public entry points before accepting requests.
    pub fn compile(project: &Project, config: &str) -> Result<Self> {
        let config: Config = serde_json::from_value(parse_json(config)?)
            .map_err(|e| config_error("routes.json", &e.to_string()))?;
        if !(1..=MAX_ROUTES).contains(&config.routes.len()) {
            return Err(config_error("routes.json", "Expected 1 to 256 routes."));
        }
        let mut routes = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cache = BTreeMap::<String, Step>::new();
        for (key, chain) in config.routes {
            let (method, pattern) = key
                .split_once(' ')
                .filter(|(m, _)| METHODS.contains(m))
                .ok_or_else(|| {
                    config_error(
                        &key,
                        "Expected METHOD /path using GET, POST, PUT, PATCH or DELETE.",
                    )
                })?;
            let parts = template(pattern)?;
            let rank = parts.iter().map(|s| !s.starts_with(':')).collect();
            let shape = parts
                .iter()
                .map(|s| if s.starts_with(':') { ":" } else { s.as_str() })
                .collect::<Vec<_>>()
                .join("/");
            if !seen.insert((method.to_owned(), shape)) {
                return Err(config_error(&key, "Duplicate route shape for this method."));
            }
            let names = match chain {
                Chain::One(n) => vec![n],
                Chain::Many(v) => v,
            };
            if names.is_empty() || names.len() + config.middleware.len() > MAX_MIDDLEWARE + 1 {
                return Err(config_error(
                    &key,
                    "Use one handler and up to eight middleware functions.",
                ));
            }
            let mut steps = Vec::new();
            for name in config.middleware.iter().chain(&names) {
                if !cache.contains_key(name) {
                    let program = project.function(name)?;
                    let inputs = &program.describe()["inputs"];
                    let needs_request = *inputs == json!({"req":"json"});
                    if !needs_request && *inputs != json!({}) {
                        return Err(config_error(
                            name,
                            "Expected no parameters or exactly json req.",
                        ));
                    }
                    cache.insert(
                        name.clone(),
                        Step {
                            name: name.clone(),
                            program: program.clone(),
                            needs_request,
                        },
                    );
                }
                steps.push(cache[name].clone());
            }
            routes.push(Route {
                method: method.into(),
                pattern: pattern.into(),
                parts,
                rank,
                steps,
            });
        }
        routes.sort_by(|a, b| b.rank.cmp(&a.rank));
        Ok(Self { routes })
    }

    pub fn routes(&self) -> Value {
        Value::Array(
            self.routes
                .iter()
                .map(|r| {
                    json!({
                        "method": r.method,
                        "path": r.pattern,
                        "chain": r.steps.iter().map(|s| &s.name).collect::<Vec<_>>()
                    })
                })
                .collect(),
        )
    }

    /// Pass lower-case headers and an optional parsed JSON body. A bad HTTP
    /// request returns a client response. Execution errors are local diagnostics.
    pub fn dispatch(
        &self,
        method: &str,
        target: &str,
        headers: &BTreeMap<String, String>,
        body: Option<Value>,
        access: &Access,
    ) -> Result<Response> {
        let Some(target) = Target::parse(target) else {
            return Ok(Response::error(400, "bad_target"));
        };
        if method == "GET" && body.is_some() {
            return Ok(Response::error(400, "unexpected_body"));
        }
        let mut matching = self
            .routes
            .iter()
            .filter(|r| {
                r.parts.len() == target.parts.len()
                    && r.parts
                        .iter()
                        .zip(&target.parts)
                        .all(|(a, b)| a.starts_with(':') || a == b)
            })
            .peekable();
        let Some(first) = matching.peek().copied() else {
            return Ok(Response::error(404, "not_found"));
        };
        let mut denied = Response::error(405, "method_not_allowed");
        for r in matching.take_while(|r| r.rank == first.rank) {
            if r.method != method {
                denied.allow.push(r.method.clone());
                continue;
            }
            let params = r
                .parts
                .iter()
                .zip(&target.parts)
                .filter_map(|(k, v)| k.strip_prefix(':').map(|name| (name, v)))
                .collect::<BTreeMap<_, _>>();
            let mut input = json!({
                "req": {
                    "method": method, "path": target.path, "query": target.query,
                    "params": params, "body": body, "headers": headers, "context": {}
                }
            });
            let mut io = database::State::default();
            let reply = r.execute(&mut input, access, &mut io)?;
            if reply.body.to_string().len() > MAX_BYTES {
                return Err(Error::new(
                    "size_limit",
                    "response",
                    "Response exceeds 1 MiB.",
                ));
            }
            if reply.status < 400 {
                io.finish()?
            }
            return Ok(reply);
        }
        Ok(denied)
    }
}

impl Route {
    fn execute(
        &self,
        input: &mut Value,
        access: &Access,
        io: &mut database::State,
    ) -> Result<Response> {
        let empty = json!({});
        for (i, step) in self.steps.iter().enumerate() {
            let args = if step.needs_request { &*input } else { &empty };
            let value = step.program.evaluate_in(args, Some(access), io)?;
            if let Some(reply) = Response::explicit(&value)? {
                return Ok(reply);
            }
            if i + 1 == self.steps.len() {
                return Ok(Response::new(200, value));
            }
            match value {
                Value::Bool(true) => (),
                Value::Bool(false) => return Ok(Response::error(403, "forbidden")),
                Value::Object(mut map) if map.len() == 1 && map.contains_key("next") => {
                    input["req"]["context"] = map.remove("next").unwrap();
                }
                _ => {
                    return Err(Error::new(
                        "web_middleware",
                        &step.name,
                        "Return true, false, a next context or a status/body response.",
                    ));
                }
            }
        }
        unreachable!("a route always ends with a handler")
    }
}
