use serde_json::{Value, json};

use crate::{MAX_INPUTS, MAX_NAME, MAX_ROWS};

use crate::data::Math;
use crate::document::Extra;
pub(crate) use crate::engine::{Binary, Text, Ty};
#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Set,
    Math(Math),
    Extra(Extra),
    New,
    Put,
    Del,
    Has,
    Keys,
    Values,
    Lookup,
    Binary(Binary),
    Text(Text),
    Format,
    Not,
    List,
    Push,
    Len,
    Get,
    If,
    Else,
    End,
    Each,
    Range,
    Break,
    Try,
    Catch,
    Throw,
    Assert,
    Return,
}

#[derive(Clone, Copy)]
pub(crate) enum Arg {
    Name,
    List,
    Dict,
    Collection,
    CollectionType,
    Type,
    Item,
    Number,
    Sequence,
    Str,
    Int,
    Bool,
    Scalar,
    Value,
}

impl Action {
    pub fn args(self) -> &'static [Arg] {
        use crate::document::Extra::*;
        use Arg::*;
        use Binary::*;
        match self {
            Self::Try => &[],
            Self::Catch | Self::Extra(Absent) => &[Name],
            Self::Throw => &[Str],
            Self::Extra(Present | Wrap) => &[Name, Value],
            Self::Extra(Exec) => &[Str, Value],
            Self::Extra(Query | Post | Http) => &[Name, Str, Value],
            Self::Extra(Tcp | Udp) => &[Name, Str, Str],
            Self::Extra(Fetch | Read | Load | Exists | Parse) => &[Name, Str],
            Self::Extra(Write | Append) => &[Str, Str],
            Self::Extra(Save) => &[Str, Value],
            Self::Extra(Dump) => &[Name, Value],
            Self::Extra(Cast | Unwrap) => &[Name, Type, Value],
            Self::Extra(_) => unreachable!("internal operation"),
            Self::Binary(And | Or) => &[Name, Bool, Bool],
            Self::Binary(Eq | Ne) => &[Name, Scalar, Scalar],
            Self::Binary(_) => &[Name, Number, Number],
            Self::Math(_) => &[Name, Number],
            Self::New => &[Name, CollectionType],
            Self::Put => &[Dict, Scalar, Value],
            Self::Del => &[Dict, Str],
            Self::Has => &[Name, Dict, Str],
            Self::Lookup => &[Name, Dict, Str, Scalar],
            Self::Keys | Self::Values => &[Name, Dict],
            Self::Text(Text::Trim | Text::Lower | Text::Upper) => &[Name, Str],
            Self::Text(_) => &[Name, Str, Str],
            Self::Format => &[Name, Scalar],
            Self::Set => &[Name, Value],
            Self::Not => &[Name, Bool],
            Self::List => &[Name],
            Self::Push => &[List, Value],
            Self::Range => &[Name, Int],
            Self::Each => &[Name, List],
            Self::Len => &[Name, Sequence],
            Self::Get => &[Name, Collection, Scalar],
            Self::If | Self::Assert => &[Bool],
            Self::Else | Self::End | Self::Break => &[],
            Self::Return => &[Value],
        }
    }
}

pub(crate) const OPS: &[(&str, Action)] = {
    use Action::Binary as Bin;
    use Binary::*;
    &[
        ("set", Action::Set),
        ("fetch", Action::Extra(Extra::Fetch)),
        ("post", Action::Extra(Extra::Post)),
        ("http", Action::Extra(Extra::Http)),
        ("tcp", Action::Extra(Extra::Tcp)),
        ("udp", Action::Extra(Extra::Udp)),
        ("exec", Action::Extra(Extra::Exec)),
        ("query", Action::Extra(Extra::Query)),
        ("read", Action::Extra(Extra::Read)),
        ("write", Action::Extra(Extra::Write)),
        ("append", Action::Extra(Extra::Append)),
        ("exists", Action::Extra(Extra::Exists)),
        ("load", Action::Extra(Extra::Load)),
        ("save", Action::Extra(Extra::Save)),
        ("parse", Action::Extra(Extra::Parse)),
        ("dump", Action::Extra(Extra::Dump)),
        ("as", Action::Extra(Extra::Cast)),
        ("new", Action::New),
        ("put", Action::Put),
        ("del", Action::Del),
        ("has", Action::Has),
        ("keys", Action::Keys),
        ("values", Action::Values),
        ("lookup", Action::Lookup),
        ("real", Action::Math(Math::Real)),
        ("round", Action::Math(Math::Round)),
        ("floor", Action::Math(Math::Floor)),
        ("ceil", Action::Math(Math::Ceil)),
        ("trunc", Action::Math(Math::Trunc)),
        ("abs", Action::Math(Math::Abs)),
        ("sqrt", Action::Math(Math::Sqrt)),
        ("add", Bin(Add)),
        ("sub", Bin(Sub)),
        ("mul", Bin(Mul)),
        ("div", Bin(Div)),
        ("mod", Bin(Mod)),
        ("min", Bin(Min)),
        ("max", Bin(Max)),
        ("lt", Bin(Lt)),
        ("le", Bin(Le)),
        ("gt", Bin(Gt)),
        ("ge", Bin(Ge)),
        ("eq", Bin(Eq)),
        ("ne", Bin(Ne)),
        ("and", Bin(And)),
        ("or", Bin(Or)),
        ("not", Action::Not),
        ("cat", Action::Text(Text::Cat)),
        ("lower", Action::Text(Text::Lower)),
        ("upper", Action::Text(Text::Upper)),
        ("trim", Action::Text(Text::Trim)),
        ("contains", Action::Text(Text::Contains)),
        ("starts", Action::Text(Text::Starts)),
        ("ends", Action::Text(Text::Ends)),
        ("text", Action::Format),
        ("list", Action::List),
        ("push", Action::Push),
        ("len", Action::Len),
        ("get", Action::Get),
        ("if", Action::If),
        ("else", Action::Else),
        ("end", Action::End),
        ("each", Action::Each),
        ("range", Action::Range),
        ("break", Action::Break),
        ("try", Action::Try),
        ("catch", Action::Catch),
        ("throw", Action::Throw),
        ("some", Action::Extra(Extra::Wrap)),
        ("none", Action::Extra(Extra::Absent)),
        ("present", Action::Extra(Extra::Present)),
        ("unwrap", Action::Extra(Extra::Unwrap)),
        ("assert", Action::Assert),
        ("return", Action::Return),
    ]
};

/// JSON Schema for generators that support the draft 2020-12 tuple syntax.
/// Scopes, types of references and control flow are checked by the compiler.
pub fn schema() -> Value {
    let rows: Vec<_> = OPS
        .iter()
        .map(|(name, op)| {
            let mut fields = vec![json!({"const":name})];
            for arg in op.args() {
                let def = match arg {
                    Arg::CollectionType => "collection",
                    Arg::Type => "type",
                    Arg::Number => "numeric",
                    Arg::Name | Arg::List | Arg::Dict | Arg::Collection => "name",
                    Arg::Sequence | Arg::Str => "str",
                    Arg::Int => "int",
                    Arg::Bool => "bool",
                    Arg::Scalar | Arg::Value | Arg::Item => "scalar",
                };
                fields.push(json!({"$ref":format!("#/$defs/{def}")}));
            }
            json!({"type":"array","minItems":fields.len(),"prefixItems":fields,"items":false})
        })
        .collect();
    json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "title":format!("AICode v{}", env!("CARGO_PKG_VERSION")),
        "$defs":{
            "name":{"type":"string","pattern":format!("^[A-Za-z_][A-Za-z0-9_]{{0,{}}}$", MAX_NAME - 1)},
            "number":{"type":"integer","minimum":i64::MIN,"maximum":i64::MAX},
            "numeric":{"anyOf":[{"$ref":"#/$defs/name"},{"type":"number"}]},
            "type":{"enum":Ty::ALL.map(Ty::name)},
            "collection":{"enum":Ty::ALL.into_iter().filter(|t|t.collection()).map(Ty::name).chain(["object","array"]).collect::<Vec<_>>()},
            "int":{"anyOf":[{"$ref":"#/$defs/name"},{"$ref":"#/$defs/number"}]},
            "bool":{"anyOf":[{"$ref":"#/$defs/name"},{"type":"boolean"}]},
            "literal":{"type":"object","required":["str"],"additionalProperties":false,"properties":{"str":{"type":"string"}}},
            "str":{"anyOf":[{"$ref":"#/$defs/name"},{"$ref":"#/$defs/literal"}]},
            "scalar":{"anyOf":[{"$ref":"#/$defs/numeric"},{"type":"boolean"},{"$ref":"#/$defs/literal"}]}
        },
        "type":"object","required":["inputs","code"],"additionalProperties":false,
        "properties":{
            "inputs":{"type":"object","maxProperties":MAX_INPUTS,"propertyNames":{"$ref":"#/$defs/name"},
                      "additionalProperties":{"enum":Ty::ALL.map(Ty::name)}},
            "code":{"type":"array","minItems":1,"maxItems":MAX_ROWS,"items":{"oneOf":rows}}
        }
    })
}
