// SPDX-License-Identifier: MPL-2.0
//! Declared tool arguments. An argument a tool does not declare is refused,
//! never ignored.

use serde_json::{Map, Value, json};

use crate::{Result, ToolError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Integer,
    /// An integer that can be negative.
    Signed,
    Boolean,
    Text,
    Strings,
    StringMap,
    /// A number, `0x`/`$` hexadecimal text, or a symbol.
    Address,
    /// An array of byte values, or hexadecimal text.
    Bytes,
    /// Checked by the tool itself.
    Any,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Param {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub kind: Kind,
    pub required: bool,
    pub help: &'static str,
}

impl Param {
    pub const fn new(name: &'static str, kind: Kind, help: &'static str) -> Self {
        Self {
            name,
            aliases: &[],
            kind,
            required: false,
            help,
        }
    }
    pub const fn required(self) -> Self {
        Self {
            required: true,
            ..self
        }
    }
    pub const fn or(self, aliases: &'static [&'static str]) -> Self {
        Self { aliases, ..self }
    }
}

const SESSION: Param = Param::new(
    "session",
    Kind::Text,
    "Session handle or alias from session.open or session.load_rom. Defaults to the active session.",
);

pub(crate) fn schema(params: &[Param]) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for param in params.iter().chain([&SESSION]) {
        let kind = match param.kind {
            Kind::Integer | Kind::Signed | Kind::Address => json!({"type": ["integer", "string"]}),
            Kind::Boolean => json!({"type": ["boolean", "integer"]}),
            Kind::Strings => json!({"type":"array","items":{"type":"string"}}),
            Kind::StringMap => json!({"type":"object","additionalProperties":{"type":"string"}}),
            Kind::Text => json!({"type": "string"}),
            Kind::Bytes => json!({"type": ["array", "string"], "items": {"type": "integer"}}),
            Kind::Any => json!({}),
        };
        let mut property = kind;
        property["description"] = param.help.into();
        properties.insert(param.name.into(), property.clone());
        for alias in param.aliases {
            property["description"] = format!("Same as `{}`.", param.name).into();
            properties.insert((*alias).into(), property.clone());
        }
        // A schema cannot say "this name or its alias", so a parameter with
        // aliases is checked by the call only.
        if param.required && param.aliases.is_empty() {
            required.push(param.name);
        }
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// Arguments under their canonical names, each of its declared kind.
#[derive(Clone, Debug, Default)]
pub(crate) struct Args(Map<String, Value>);

impl Args {
    pub fn check(tool: &str, params: &[Param], given: &Map<String, Value>) -> Result<Self> {
        let mut checked = Map::new();
        for (name, value) in given {
            let Some(param) = params
                .iter()
                .chain([&SESSION])
                .find(|param| param.name == name || param.aliases.contains(&name.as_str()))
            else {
                return Err(unknown(tool, params, name));
            };
            if value.is_null() {
                continue;
            }
            let value = coerce(param.kind, value).ok_or_else(|| {
                ToolError(format!(
                    "{tool}: argument `{name}` must be {}.",
                    match param.kind {
                        Kind::Integer => "a non-negative integer",
                        Kind::Signed => "an integer",
                        Kind::Boolean => "true or false",
                        Kind::Text => "text",
                        Kind::Strings => "an array of strings",
                        Kind::StringMap => "an object of string values",
                        Kind::Address => "an integer, 0x or $ hexadecimal text, or a symbol",
                        Kind::Bytes => "an array of byte values or hexadecimal text",
                        Kind::Any => "present",
                    }
                ))
            })?;
            if checked.insert(param.name.into(), value).is_some() {
                return Err(ToolError(format!(
                    "{tool}: `{}` was given twice, once as an alias.",
                    param.name
                )));
            }
        }
        for param in params.iter().filter(|param| param.required) {
            if !checked.contains_key(param.name) {
                return Err(ToolError(format!(
                    "{tool}: argument `{}` is required. {}",
                    param.name, param.help
                )));
            }
        }
        Ok(Self(checked))
    }

    /// These arguments and one more, for a tool that ends in another.
    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.0.insert(name.into(), value);
        self
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn any(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name)?.as_str()
    }

    pub fn int(&self, name: &str) -> Option<u64> {
        self.0.get(name)?.as_u64()
    }

    pub fn signed(&self, name: &str) -> Option<i64> {
        self.0.get(name)?.as_i64()
    }

    /// An integer within `1..=max`, or `default`.
    pub fn count(&self, name: &str, default: u64, max: u64) -> Result<u64> {
        let value = self.int(name).unwrap_or(default);
        if value == 0 || value > max {
            return Err(ToolError(format!("`{name}` must be from 1 to {max}.")));
        }
        Ok(value)
    }

    pub fn flag(&self, name: &str, default: bool) -> bool {
        self.0.get(name).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn address(&self, name: &str) -> Option<Address> {
        match self.0.get(name)? {
            Value::Number(number) => number.as_u64().map(Address::Number),
            Value::String(text) => Some(Address::Text(text.clone())),
            _ => None,
        }
    }

    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.0
            .get(name)?
            .as_array()?
            .iter()
            .map(|byte| u8::try_from(byte.as_u64()?).ok())
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Address {
    Number(u64),
    Text(String),
}

pub(crate) fn parse_number(text: &str) -> Option<u64> {
    let text = text.trim();
    if let Some(hex) = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('$'))
    {
        return parse_hex(hex);
    }
    if text.starts_with('+') {
        return None;
    }
    text.parse().ok()
}

pub(crate) fn parse_hex(text: &str) -> Option<u64> {
    // from_str_radix alone would accept a leading sign.
    text.bytes()
        .all(|byte| byte.is_ascii_hexdigit())
        .then(|| u64::from_str_radix(text, 16).ok())
        .flatten()
}

fn coerce(kind: Kind, value: &Value) -> Option<Value> {
    match kind {
        Kind::Integer => match value {
            Value::Number(number) => number.as_u64().map(Value::from),
            Value::String(text) => parse_number(text).map(Value::from),
            _ => None,
        },
        Kind::Signed => match value {
            Value::Number(number) => number.as_i64().map(Value::from),
            Value::String(text) if text.trim().starts_with('-') => {
                text.trim().parse::<i64>().ok().map(Value::from)
            }
            Value::String(text) => i64::try_from(parse_number(text)?).ok().map(Value::from),
            _ => None,
        },
        Kind::Boolean => match value {
            Value::Bool(_) => Some(value.clone()),
            Value::Number(number) => match number.as_u64()? {
                0 => Some(false.into()),
                1 => Some(true.into()),
                _ => None,
            },
            _ => None,
        },
        Kind::Strings => value
            .as_array()?
            .iter()
            .all(Value::is_string)
            .then(|| value.clone()),
        Kind::StringMap => value
            .as_object()?
            .values()
            .all(Value::is_string)
            .then(|| value.clone()),
        Kind::Text => value.is_string().then(|| value.clone()),
        Kind::Address => (value.as_u64().is_some()
            || value.as_str().is_some_and(|text| !text.is_empty()))
        .then(|| value.clone()),
        Kind::Bytes => match value {
            Value::Array(items) => items
                .iter()
                .all(|item| item.as_u64().is_some_and(|byte| byte <= 0xff))
                .then(|| value.clone()),
            Value::String(text) => {
                let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
                if digits.len() % 2 != 0 {
                    return None;
                }
                digits
                    .chunks(2)
                    .map(|pair| parse_hex(std::str::from_utf8(pair).ok()?).map(Value::from))
                    .collect::<Option<Vec<_>>>()
                    .map(Value::Array)
            }
            _ => None,
        },
        Kind::Any => Some(value.clone()),
    }
}

fn unknown(tool: &str, params: &[Param], name: &str) -> ToolError {
    let accepted: Vec<&str> = params
        .iter()
        .chain([&SESSION])
        .flat_map(|param| std::iter::once(param.name).chain(param.aliases.iter().copied()))
        .collect();
    let hint = nearest(name, accepted.iter().copied())
        .map_or_else(String::new, |near| format!(" Did you mean `{near}`?"));
    ToolError(format!(
        "{tool}: unknown argument `{name}`.{hint} Accepted: {}.",
        accepted.join(", ")
    ))
}

/// The closest name, when it is close enough to be a misspelling.
pub(crate) fn nearest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    known
        .map(|candidate| (distance(name, candidate), candidate))
        .min()
        .filter(|&(distance, _)| distance <= 1 + name.len() / 3)
        .map(|(_, candidate)| candidate)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, left) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(left != *right);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}
