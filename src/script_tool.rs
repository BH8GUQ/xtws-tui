//! `--test-script` 离线工具：解析候选 JSON，直接调用 Lua 脚本并打印分数。

use crate::auto_reply::{DecodeCandidate, WorkedContext};
use crate::lua_script::{LuaScorer, ScriptContext};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn obj(&self) -> Result<&BTreeMap<String, Json>, String> {
        match self {
            Json::Obj(map) => Ok(map),
            _ => Err("expected JSON object".into()),
        }
    }

    fn str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    fn num(&self) -> Option<f64> {
        match self {
            Json::Num(value) => Some(*value),
            _ => None,
        }
    }

    fn bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse(&mut self) -> Result<Json, String> {
        let value = match self.peek().ok_or("unexpected end of JSON")? {
            b'{' => self.object()?,
            b'[' => self.array()?,
            b'"' => Json::Str(self.string()?),
            b't' => {
                self.literal("true")?;
                Json::Bool(true)
            }
            b'f' => {
                self.literal("false")?;
                Json::Bool(false)
            }
            b'n' => {
                self.literal("null")?;
                Json::Null
            }
            _ => Json::Num(self.number()?),
        };
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(format!("trailing JSON at byte {}", self.pos));
        }
        Ok(value)
    }

    fn literal(&mut self, word: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(format!("invalid JSON literal at byte {}", self.pos))
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(map));
        }
        loop {
            match self.peek() {
                Some(b'"') => {}
                _ => return Err(format!("expected object key at byte {}", self.pos)),
            }
            let key = self.string()?;
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(map));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.parse_value()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        match self.peek().ok_or("unexpected end of JSON")? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            _ => Ok(Json::Num(self.number()?)),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escaped = *self.bytes.get(self.pos).ok_or("unterminated escape")?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or("short unicode escape")?;
                            let hex = std::str::from_utf8(hex).map_err(|_| "bad unicode escape")?;
                            let code =
                                u32::from_str_radix(hex, 16).map_err(|_| "bad unicode escape")?;
                            out.push(char::from_u32(code).unwrap_or('?'));
                            self.pos += 4;
                        }
                        _ => return Err(format!("bad escape at byte {}", self.pos)),
                    }
                }
                other => out.push(other as char),
            }
        }
        Err("unterminated string".into())
    }

    fn number(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self.pos < self.bytes.len()
            && matches!(
                self.bytes[self.pos],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad number")?;
        text.parse::<f64>()
            .map_err(|_| format!("invalid number '{text}'"))
    }
}

fn object<'a>(value: &'a Json, key: &str) -> Result<&'a BTreeMap<String, Json>, String> {
    value
        .obj()
        .map_err(|_| "JSON root must be an object".to_string())?
        .get(key)
        .map(|inner| {
            inner
                .obj()
                .map_err(|_| format!("field '{key}' must be an object"))
        })
        .unwrap_or_else(|| Err(format!("missing field '{key}'")))
}

fn string_field(map: &BTreeMap<String, Json>, key: &str, default: &str) -> String {
    map.get(key)
        .and_then(Json::str)
        .unwrap_or(default)
        .to_string()
}

fn number_field(map: &BTreeMap<String, Json>, key: &str) -> Option<f64> {
    map.get(key).and_then(Json::num)
}

fn array_strings(map: &BTreeMap<String, Json>, key: &str) -> HashSet<String> {
    map.get(key)
        .and_then(|value| match value {
            Json::Arr(items) => Some(
                items
                    .iter()
                    .filter_map(|item| item.str().map(str::to_string))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

fn bool_or(map: &BTreeMap<String, Json>, key: &str, default: bool) -> bool {
    map.get(key).and_then(Json::bool).unwrap_or(default)
}

use std::collections::HashSet;

/// 从 JSON 文件读取 candidate/context，调用脚本并打印：`script_score: <value>`。
pub fn run_test_script(path: &str, script_path: &str) -> Result<(), String> {
    let input = std::fs::read_to_string(path).map_err(|error| format!("read {path}: {error}"))?;
    let root = Parser::new(&input)
        .parse()
        .map_err(|error| format!("{path}: {error}"))?;
    let candidate_obj = object(&root, "candidate")?;
    let context_obj = object(&root, "context")?;

    let call = string_field(candidate_obj, "call", "");
    let grid = string_field(candidate_obj, "grid", "");
    let snr = number_field(candidate_obj, "snr")
        .or_else(|| number_field(candidate_obj, "snr_db"))
        .ok_or("candidate.snr is required")?;
    if call.is_empty() {
        return Err("candidate.call is required".into());
    }
    let my_call = string_field(context_obj, "my_call", "");
    let my_grid = string_field(context_obj, "my_grid", "");
    let protocol = string_field(context_obj, "protocol", "FT8");

    let mut worked = WorkedContext {
        calls: array_strings(context_obj, "worked_calls"),
        grids: array_strings(context_obj, "worked_grids"),
        dxcc: array_strings(context_obj, "worked_dxcc"),
        my_grid: my_grid.clone(),
    };
    if bool_or(context_obj, "worked_before", false)
        || context_obj
            .get("is_new_call")
            .and_then(Json::bool)
            .is_some_and(|new| !new)
    {
        worked.calls.insert(call.clone());
    }
    if context_obj
        .get("is_new_grid")
        .and_then(Json::bool)
        .is_some_and(|new| !new)
    {
        worked.grids.insert(grid.clone());
    }
    if context_obj
        .get("is_new_dxcc")
        .and_then(Json::bool)
        .is_some_and(|new| !new)
        && let Some(entity) = crate::dxcc::entity_for_call(&call)
    {
        worked.dxcc.insert(entity);
    }

    let scorer = LuaScorer::load(script_path)?;
    let candidate = DecodeCandidate {
        call,
        grid,
        snr_db: snr as f32,
    };
    let outcome = scorer.score_batch(
        &[candidate],
        &worked,
        &ScriptContext {
            my_call: &my_call,
            my_grid: &my_grid,
            protocol: &protocol,
        },
    );
    match outcome.into_iter().next() {
        Some(Ok(value)) => {
            println!("script_score: {value:.6}");
            Ok(())
        }
        Some(Err(error)) => Err(format!("script error: {error}")),
        None => Err("script returned no result".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_script_input() {
        let json = r#"{"candidate":{"call":"JA1ABC","grid":"PM95","snr":-12},
            "context":{"my_call":"BH8GUQ","my_grid":"OM89","protocol":"FT8","worked_before":true}}"#;
        let root = Parser::new(json).parse().unwrap();
        let candidate = object(&root, "candidate").unwrap();
        assert_eq!(string_field(candidate, "call", ""), "JA1ABC");
        assert_eq!(number_field(candidate, "snr"), Some(-12.0));
        let context = object(&root, "context").unwrap();
        assert!(bool_or(context, "worked_before", false));
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(Parser::new("{bad}").parse().is_err());
    }
}
