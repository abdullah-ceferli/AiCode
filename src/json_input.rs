//! Preserve serde_json number handling and reject ambiguous duplicate fields at any depth.
use serde_core::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

pub(crate) fn parse(source: &str) -> serde_json::Result<Value> {
    let value = serde_json::from_str::<Unique>(source)?.0;
    // serde_json falls back to f64 for integer tokens beyond i64/u64.
    // Reject that loss of precision before a float or mixed dict accepts it.
    if source.len() >= 20 {
        check_integer_tokens(source)?;
    }
    Ok(value)
}

// Only called on valid JSON. Skip quoted content, including escaped quotes.
fn check_integer_tokens(mut rest: &str) -> serde_json::Result<()> {
    while let Some(&first) = rest.as_bytes().first() {
        match first {
            b'"' => {
                let mut bytes = rest.bytes().enumerate().skip(1);
                while let Some((i, c)) = bytes.next() {
                    if c == b'\\' {
                        bytes.next();
                    } else if c == b'"' {
                        rest = &rest[i + 1..];
                        break;
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let end = rest
                    .find([',', ']', '}', ' ', '\n', '\r', '\t'])
                    .unwrap_or(rest.len());
                let token = &rest[..end];
                if end >= 20
                    && !token.contains(['.', 'e', 'E'])
                    && token.parse::<i64>().is_err()
                    && token.parse::<u64>().is_err()
                {
                    return Err(serde_json::Error::custom(
                        "Integer out of range. Use a decimal point or exponent for a float.",
                    ));
                }
                rest = &rest[end..];
            }
            _ => rest = &rest[1..],
        }
    }
    Ok(())
}

struct Unique(Value);
struct UniqueVisitor;

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniqueVisitor)
    }
}

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Unique;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("JSON with unique object keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Unique, M::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(M::Error::custom(format!("Duplicate key '{key}'")));
            }
            fields.insert(key, map.next_value::<Unique>()?.0);
        }
        Ok(Unique(Value::Object(fields)))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Unique, S::Error> {
        let mut values = Vec::new();
        while let Some(v) = seq.next_element::<Unique>()? {
            values.push(v.0);
        }
        Ok(Unique(Value::Array(values)))
    }

    fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
}
