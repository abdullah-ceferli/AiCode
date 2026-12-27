//! Compact context, exact token patches and opt-in repairs for .ai sources.
use super::{Parser, Project, Sources, line_words, reserved};
use crate::{Error, MAX_BYTES, Result, compiler};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn words(text: &str) -> Vec<&str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .flat_map(line_words)
        .collect()
}

fn offset(text: &str, word: &str) -> usize {
    // Every word here is a borrowed subslice of text from line_words.
    word.as_ptr() as usize - text.as_ptr() as usize
}

impl Project {
    /// Factor same-shaped functions only if the template saves bytes. Each ?
    /// represents exactly one varying word. A quoted string is a single word.
    pub fn brief(&self, names: &[String]) -> Result<String> {
        let selected = names.iter().collect::<BTreeSet<_>>();
        if selected.is_empty() {
            return Err(Error::new("function", "", "Select at least one function."));
        }
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        let mut deps = BTreeSet::new();
        for &name in &selected {
            let module = self.module(name)?;
            if !self.shared(name).trim().is_empty() {
                return self.focus(names);
            }
            let row = words(&module.source);
            deps.extend(module.dependencies.iter());
            groups
                .entry((
                    self.header(name, false),
                    module.function.output_type(),
                    row.len(),
                ))
                .or_default()
                .push((name, row));
        }
        let mut out = String::new();
        for ((_, ty, len), rows) in groups {
            let plain = rows
                .iter()
                .map(|(name, body)| format!("{name} {} -> {ty}\n", body.join(" ")))
                .collect::<String>();
            if rows.len() == 1 {
                out.push_str(&plain);
                continue;
            }
            let mut template = rows[0].1.clone();
            let mut columns = vec![];
            for (col, word) in template.iter_mut().enumerate().take(len) {
                if rows[1..].iter().any(|(_, row)| row[col] != *word) {
                    *word = "?";
                    columns.push(col);
                }
            }
            let mut compressed = format!("@ {} -> {ty}\n", template.join(" "));
            for (name, body) in &rows {
                compressed.push_str(": ");
                compressed.push_str(name);
                for &col in &columns {
                    compressed.push(' ');
                    compressed.push_str(body[col]);
                }
                compressed.push('\n');
            }
            out.push_str(if compressed.len() < plain.len() {
                &compressed
            } else {
                &plain
            });
        }
        for name in deps.difference(&selected) {
            out.push_str(&self.signature(name));
        }
        Ok(out)
    }

    /// Replace one unambiguous word sequence. Never search inside a string,
    /// erase an intervening comment, or silently choose among repeated sites.
    pub fn patch(&self, name: &str, old: &str, new: &str) -> Result<String> {
        let text = self.source(name)?;
        let invalid = || {
            Error::new(
                "patch",
                name,
                "Use 1-128 old words and one line of replacement code without comments.",
            )
        };
        let fragment = |s: &str| {
            s.contains(['\r', '\n'])
                || line_words(s).last().map_or(!s.trim().is_empty(), |last| {
                    !s[offset(s, last) + last.len()..].trim().is_empty()
                })
        };
        if fragment(old) || fragment(new) {
            return Err(invalid());
        }
        let needle = words(old);
        if needle.is_empty() || needle.len() > 128 {
            return Err(invalid());
        }
        let tokens = words(text);
        let mut matches = tokens
            .windows(needle.len())
            .filter(|w| *w == needle.as_slice());
        let window = matches.next().ok_or_else(|| {
            Error::new(
                "patch_missing",
                name,
                "No matching words. Read the current source.",
            )
        })?;
        if matches.next().is_some() {
            return Err(Error::new(
                "patch_ambiguous",
                name,
                "Include more surrounding words for a unique match.",
            ));
        }
        for pair in window.windows(2) {
            if !text[offset(text, pair[0]) + pair[0].len()..offset(text, pair[1])]
                .trim()
                .is_empty()
            {
                return Err(Error::new(
                    "patch_comment",
                    name,
                    "Split the patch to preserve this comment.",
                ));
            }
        }
        let start = offset(text, window[0]);
        let last = window.last().unwrap();
        let mut updated = text.to_owned();
        updated.replace_range(start..offset(text, last) + last.len(), new.trim());
        Ok(updated)
    }
}

/// One insertion, deletion, substitution, or adjacent transposition, on ASCII identifiers.
fn near(a: &str, b: &str) -> bool {
    if a == b
        || a.len().abs_diff(b.len()) > 1
        || a.len() < 2
        || b.len() < 2
        || !a.is_ascii()
        || !b.is_ascii()
    {
        return false;
    }
    let (a, b) = if a.len() >= b.len() {
        (a.as_bytes(), b.as_bytes())
    } else {
        (b.as_bytes(), a.as_bytes())
    };
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if a.len() > b.len() {
        return a[i + 1..] == b[i..];
    }
    a[i + 1..] == b[i + 1..]
        || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
}

// Only non-I/O language words are eligible. Never rewrite a valid program,
// change literals, or introduce a file, database or network operation.
const STATEMENTS: &[&str] = &[
    "return", "assert", "const", "set", "list", "new", "put", "del", "push", "break", "each",
    "range", "else", "end", "if",
];
const EXPRESSIONS: &[&str] = &[
    "add", "sub", "mul", "div", "mod", "min", "max", "and", "not", "len", "get", "map", "filter",
    "zip", "prod", "sum", "any", "all", "count", "cat", "lower", "upper", "trim", "text", "starts",
    "ends", "contains", "abs", "sqrt", "round", "floor", "ceil", "trunc", "real", "lookup", "keys",
    "values", "has", "parse", "dump", "range", "call", "true", "false",
];

/// Corrected source and an auditable list of replacements. No execution or file writes.
pub struct Repair {
    pub source: String,
    pub changes: Vec<Value>,
}

impl Project {
    /// Recompile after each unique, local correction. The candidate is only
    /// returned when all modules compile. Never try to fit code to expected values.
    pub fn repair(&self, name: &str, input: &Sources) -> Result<Repair> {
        if !input.contains_key(name) {
            return Err(Error::new("function", name, "Missing repair target."));
        }
        let mut edits = input.clone();
        let mut changes = vec![];
        let check = |files: &Sources| {
            if self.modules.is_empty() {
                Project::compile(files)
            } else {
                self.revised(files).map(|(project, _)| project)
            }
        };
        let (file, line, column) = self.origins.get(name).map_or_else(
            || (format!("{name}.ai"), 1, 1),
            |o| (o.file.clone(), o.line, o.column),
        );
        loop {
            let error = match check(&edits) {
                Ok(_) => {
                    return Ok(Repair {
                        source: edits.remove(name).unwrap(),
                        changes,
                    });
                }
                Err(error) => error,
            };
            if changes.len() >= 3 || !error.path.starts_with(&format!("{file}:")) {
                return Err(error);
            }
            let text = &edits[name];
            if text.len() > MAX_BYTES {
                return Err(error);
            }
            let mut parser = Parser::tokens(&file, text, line, column)?;
            if let Some(origin) = self.origins.get(name) {
                parser.include_scope(origin)?;
            }
            parser.parameters()?;
            let Some(at) = parser
                .words
                .iter()
                .position(|w| format!("{file}:{}:{}", w.line, w.position) == error.path)
            else {
                return Err(error);
            };
            let token = |i: usize| parser.words[i].text;
            let mut declared = parser
                .params
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>();
            for pair in parser.words[..at].windows(2) {
                if matches!(
                    pair[0].text,
                    "new" | "list" | "set" | "const" | "each" | "range"
                ) && compiler::valid_name(pair[1].text)
                    && !reserved(pair[1].text)
                {
                    declared.insert(pair[1].text);
                }
            }
            let mut candidates = BTreeSet::<(usize, String)>::new();
            let mut suggest = |i: usize, words: &[&str]| {
                let old = token(i);
                if compiler::valid_name(old) && !reserved(old) && !declared.contains(old) {
                    for &word in words {
                        if near(old, word) {
                            candidates.insert((i, word.to_owned()));
                        }
                    }
                }
            };
            match error.code {
                "statement" => {
                    suggest(at, STATEMENTS);
                    if at > 0 {
                        suggest(at - 1, EXPRESSIONS);
                    }
                }
                "function" => {
                    let old = token(at);
                    for target in self.modules.keys().chain(input.keys()) {
                        if target != name && near(old, target) {
                            candidates.insert((at, target.clone()));
                        }
                    }
                }
                "undefined" => {
                    // Lowered instructions locate an operation. Restrict the search
                    // to the specific undefined identifier reported by the compiler.
                    let Some(bad) = error.message.split('\'').nth(1) else {
                        return Err(error);
                    };
                    if !compiler::valid_name(bad) || reserved(bad) {
                        return Err(error);
                    }
                    if let Some(i) = (at..parser.words.len()).find(|&i| token(i) == bad) {
                        for word in declared {
                            if near(bad, word) {
                                candidates.insert((i, word.to_owned()));
                            }
                        }
                    }
                }
                "return_position"
                    if token(at) == "return"
                        && parser.words.iter().filter(|w| w.text == "return").count() == 1 =>
                {
                    candidates.insert((at, "end return".into()));
                }
                _ => return Err(error),
            }
            // A spelling such as "ad" is close to both "add" and "and".
            // A unique type-correct solution is useful. Never choose by test data.
            if (2..=6).contains(&candidates.len()) {
                let mut options = vec![];
                for (i, replacement) in &candidates {
                    let mut trial = edits.clone();
                    let old = token(*i);
                    let start = offset(text, old);
                    trial
                        .get_mut(name)
                        .unwrap()
                        .replace_range(start..start + old.len(), replacement);
                    if check(&trial).is_ok() {
                        options.push((*i, replacement.clone()));
                    }
                }
                if options.len() == 1 {
                    candidates = options.into_iter().collect();
                }
            }
            if candidates.len() > 1 {
                return Err(Error::new(
                    "repair_ambiguous",
                    error.path,
                    "Multiple possible repairs. Specify the intended edit.",
                ));
            }
            let Some((i, new)) = candidates.pop_first() else {
                return Err(error);
            };
            let old = token(i);
            let start = offset(text, old);
            let loc = parser.path(i);
            let mut fixed = text.clone();
            fixed.replace_range(start..start + old.len(), &new);
            changes.push(json!({"path":loc,"from":old,"to":new}));
            edits.insert(name.to_owned(), fixed);
        }
    }
}
