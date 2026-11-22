//! OP.GG's compact text answers.

use std::collections::HashMap;

use serde_json::{Map, Number, Value};

/// Reads the compact text form OP.GG's tools answer with:
///
/// ```text
/// class LolGetChampionAnalysis: data
/// class Data: damage_type,core_items,boots
/// class CoreItems: ids,ids_names,play,win,pick_rate
///
/// LolGetChampionAnalysis(Data("AP",CoreItems([6617,3083],["A","B"],7373,3796,0.18),[]))
/// ```
///
/// Each Name(...) becomes an object keyed by the field names its class line
/// lists, so the result has the same shape as the JSON form ({"data":
/// {"core_items": {...}}}) and the same code can read both. None if s isn't
/// this form.
pub(crate) fn parse_repr(s: &str) -> Option<Value> {
    let mut classes: HashMap<String, Vec<String>> = HashMap::new();
    let mut body = "";
    for line in s.split('\n') {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("class ") {
            let Some((name, fields)) = rest.split_once(':') else {
                continue;
            };
            let fs = fields
                .split(',')
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(String::from)
                .collect();
            classes.insert(name.trim().to_string(), fs);
            continue;
        }
        if !t.is_empty() && body.is_empty() {
            body = t;
        }
    }
    if classes.is_empty() || body.is_empty() {
        return None;
    }
    let mut p = Parser {
        s: body.as_bytes(),
        i: 0,
        classes: &classes,
        err: false,
    };
    let v = p.value();
    if p.err || !v.is_object() {
        return None;
    }
    Some(v)
}

/// Decodes a double-quoted string with its escapes, or None.
pub(crate) fn unquote(q: &str) -> Option<String> {
    serde_json::from_str::<String>(q).ok()
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    classes: &'a HashMap<String, Vec<String>>,
    err: bool,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r') {
            self.i += 1;
        }
    }

    fn text(&self, a: usize, b: usize) -> &str {
        std::str::from_utf8(&self.s[a..b]).unwrap_or("")
    }

    fn value(&mut self) -> Value {
        self.skip();
        if self.i >= self.s.len() {
            self.err = true;
            return Value::Null;
        }
        let c = self.s[self.i];
        match c {
            b'"' => {
                let mut j = self.i + 1;
                while j < self.s.len() && self.s[j] != b'"' {
                    if self.s[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                if j >= self.s.len() {
                    self.err = true;
                    return Value::Null;
                }
                let q = self.text(self.i, j + 1).to_string();
                self.i = j + 1;
                Value::String(unquote(&q).unwrap_or_else(|| q[1..q.len() - 1].to_string()))
            }
            b'[' => {
                self.i += 1;
                Value::Array(self.list(b']'))
            }
            b'-' | b'.' | b'0'..=b'9' => {
                let mut j = self.i;
                while j < self.s.len() && b"+-.eE0123456789".contains(&self.s[j]) {
                    j += 1;
                }
                let f = match self.text(self.i, j).parse::<f64>() {
                    Ok(f) => f,
                    Err(_) => {
                        self.err = true;
                        0.0
                    }
                };
                self.i = j;
                Number::from_f64(f).map_or(Value::Null, Value::Number)
            }
            _ => {
                let mut j = self.i;
                while j < self.s.len() && (self.s[j] == b'_' || self.s[j].is_ascii_alphanumeric()) {
                    j += 1;
                }
                if j == self.i {
                    self.err = true;
                    return Value::Null;
                }
                let word = self.text(self.i, j).to_string();
                self.i = j;
                self.skip();
                if self.i < self.s.len() && self.s[self.i] == b'(' {
                    self.i += 1;
                    let args = self.list(b')');
                    let fields = self.classes.get(&word).map(Vec::as_slice).unwrap_or(&[]);
                    if fields.is_empty() || args.len() > fields.len() {
                        return Value::Array(args);
                    }
                    let mut m = Map::new();
                    for (k, a) in args.into_iter().enumerate() {
                        m.insert(fields[k].clone(), a);
                    }
                    return Value::Object(m);
                }
                match word.as_str() {
                    "null" | "None" => Value::Null,
                    "true" | "True" => Value::Bool(true),
                    "false" | "False" => Value::Bool(false),
                    _ => Value::String(word),
                }
            }
        }
    }

    /// Reads comma separated values up to the closing bracket.
    fn list(&mut self, end: u8) -> Vec<Value> {
        let mut out = Vec::new();
        self.skip();
        if self.i < self.s.len() && self.s[self.i] == end {
            self.i += 1;
            return out;
        }
        while !self.err {
            out.push(self.value());
            self.skip();
            if self.i >= self.s.len() {
                self.err = true;
                break;
            }
            if self.s[self.i] == end {
                self.i += 1;
                break;
            }
            if self.s[self.i] != b',' {
                self.err = true;
                break;
            }
            self.i += 1;
        }
        out
    }
}
