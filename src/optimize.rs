//! Specialize a pure entry point to borrowed inputs and fixed-size scalar storage.
//! None replays the standard checked path from the beginning, including input
//! validation. Never admit effects, calls or a partially traversed input here.
use crate::engine::{Binary, Ty};
use crate::vm::{Code, Op, Source};
use std::collections::BTreeSet;
use std::fmt::Write;

fn binary(op: Binary, a: usize, b: usize) -> String {
    use Binary::*;
    let method = match op {
        Add => "checked_add",
        Sub => "checked_sub",
        Mul => "checked_mul",
        Div => "checked_div",
        Mod => "checked_rem",
        Max => return format!("r[{a}].max(r[{b}])"),
        Min => return format!("r[{a}].min(r[{b}])"),
        And => return format!("r[{a}] & r[{b}]"),
        Or => return format!("r[{a}] | r[{b}]"),
        cmp => {
            let symbol = match cmp {
                Lt => "<",
                Le => "<=",
                Gt => ">",
                Ge => ">=",
                Eq => "==",
                Ne => "!=",
                _ => unreachable!(),
            };
            return format!("i64::from(r[{a}] {symbol} r[{b}])");
        }
    };
    format!("r[{a}].{method}(r[{b}])?")
}

pub(super) fn entry(p: &Code) -> Option<String> {
    if p.initial.len() > 1024
        || p.ops.len() > 1024
        || p.lists > 2
        || !matches!(p.ty(), Ty::Int | Ty::Bool)
    {
        return None;
    }
    let mut out = String::from(
        "fn fast_entry(input: &Value) -> Option<Value> {\n    let args = input.as_object()?;\n",
    );
    writeln!(
        out,
        "    if args.len() != {} {{ return None; }}",
        p.inputs.len()
    )
    .ok()?;
    writeln!(
        out,
        "    let mut r: [i64; {}] = {:?};",
        p.initial.len(),
        p.initial
    )
    .ok()?;
    let mut lists = BTreeSet::new();
    for (name, s) in &p.inputs {
        let id = s.id;
        let input = format!("args.get({name:?})?");
        let binding = match s.ty {
            Ty::Int => format!("r[{id}] = {input}.as_i64()?"),
            Ty::Bool => format!("r[{id}] = i64::from({input}.as_bool()?)"),
            Ty::Ints => {
                lists.insert(id);
                format!("let xs{id} = {input}.as_array()?")
            }
            _ => return None,
        };
        writeln!(out, "    {binding};").ok()?;
    }
    if lists.len() != p.lists {
        return None;
    }
    if !lists.is_empty() {
        let size = lists
            .iter()
            .map(|i| format!("xs{i}.len()"))
            .collect::<Vec<_>>()
            .join(" + ");
        writeln!(out, "    if {size} > MAX_ITEMS {{ return None; }}").ok()?;
    }
    let mut depth = 0usize;
    let mut loop_used = false;
    let mut consumed = BTreeSet::new();
    let mut resume = 0;
    for (pc, &op) in p.ops.iter().enumerate() {
        if pc < resume {
            continue;
        }
        let indent = "    ".repeat(depth + 1);
        let line = match op {
            Op::Verified => continue,
            Op::Set(d, a) if matches!(d.ty, Ty::Int | Ty::Bool) => format!("r[{}] = r[{a}];", d.id),
            Op::Binary(op, d, a, b) => format!("r[{d}] = {};", binary(op, a, b)),
            Op::Not(d, a) => format!("r[{d}] = i64::from(r[{a}] == 0);"),
            Op::Len(d, i) => format!("r[{d}] = xs{i}.len() as i64;"),
            Op::Assert(i) => format!("if r[{i}] == 0 {{ return None; }}"),
            Op::If(i, _) => {
                depth += 1;
                format!("if r[{i}] != 0 {{")
            }
            Op::Jump(_) => "} else {".to_owned(),
            Op::Nop | Op::Next(_) => {
                depth -= 1;
                "}".to_owned()
            }
            Op::For(item, src, end) if depth == 0 && !loop_used => {
                // An upper bound covers both arms of every branch. If it is
                // too large, the ordinary budget determines the exact outcome.
                loop_used = true;
                depth += 1;
                let id = item.id;
                let inner = format!("{indent}    ");
                let (count, body) = match src {
                    Source::Fold(a) | Source::List(a) => {
                        consumed.insert(a);
                        (
                            format!("xs{a}.len()"),
                            format!("for x in xs{a} {{\n{inner}r[{id}] = x.as_i64()?;"),
                        )
                    }
                    Source::FoldCount(n) => {
                        let [Op::Get(x, a, i, None), Op::Get(y, b, j, None), ..] =
                            p.ops[pc + 1..end]
                        else {
                            return None;
                        };
                        if i.id != id || j.id != id || x.id == id {
                            return None;
                        }
                        consumed.extend([a, b]);
                        resume = pc + 3;
                        writeln!(out,"{indent}if r[{n}] != xs{a}.len() as i64 || xs{a}.len() != xs{b}.len() {{ return None; }}").ok()?;
                        (
                            format!("xs{a}.len()"),
                            format!(
                                "for (i,(x,y)) in xs{a}.iter().zip(xs{b}).enumerate() {{\n{inner}r[{id}] = i as i64;\n{inner}r[{}] = x.as_i64()?;\n{inner}r[{}] = y.as_i64()?;",
                                x.id, y.id
                            ),
                        )
                    }
                    Source::Count(n) => (
                        format!("usize::try_from(r[{n}]).ok()?"),
                        format!("for i in 0..r[{n}] {{\n{inner}r[{id}] = i;"),
                    ),
                    _ => return None,
                };
                let cost = end - pc - 1;
                let base = p.ops.len() - cost;
                format!(
                    "if {count} > (MAX_STEPS - {base}) / {cost} {{ return None; }}\n{indent}{body}"
                )
            }
            Op::Return(slot) if pc + 1 == p.ops.len() && depth == 0 => {
                let cast = if slot.ty == Ty::Bool { " != 0" } else { "" };
                format!("Some(Value::from(r[{}]{cast}))", slot.id)
            }
            _ => return None,
        };
        writeln!(out, "{indent}{line}").ok()?;
    }
    // Even unused lists must be checked. Restrict streaming to whole arrays.
    if consumed != lists {
        return None;
    }
    out.push_str("}\n\n");
    Some(out)
}
