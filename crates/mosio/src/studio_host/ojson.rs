//! JSON with the key order kept, written the way `JSON.stringify(v, null, 2)` writes it. The Node host writes
//! mosio.json, settings.json, recents.json and focus.json with object keys in insertion order; `serde_json::Value`
//! sorts them, so files the two hosts both touch would differ byte for byte.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

/// `obj![("k", v), ...]` with anything `Into<J>` as a value
#[macro_export]
macro_rules! jobj {
    ($(($k:expr, $v:expr)),* $(,)?) => {
        $crate::studio_host::ojson::J::Obj(vec![$(($k.to_string(), $crate::studio_host::ojson::J::from($v))),*])
    };
}

impl From<&str> for J {
    fn from(s: &str) -> J {
        J::Str(s.to_string())
    }
}
impl From<String> for J {
    fn from(s: String) -> J {
        J::Str(s)
    }
}
impl From<bool> for J {
    fn from(b: bool) -> J {
        J::Bool(b)
    }
}
impl From<f64> for J {
    fn from(n: f64) -> J {
        J::Num(n)
    }
}
impl From<i64> for J {
    #[expect(
        clippy::cast_precision_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    fn from(n: i64) -> J {
        J::Num(n as f64)
    }
}
impl From<u64> for J {
    #[expect(
        clippy::cast_precision_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    fn from(n: u64) -> J {
        J::Num(n as f64)
    }
}
impl From<usize> for J {
    #[expect(
        clippy::cast_precision_loss,
        reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
    )]
    fn from(n: usize) -> J {
        J::Num(n as f64)
    }
}
impl From<u32> for J {
    fn from(n: u32) -> J {
        J::Num(f64::from(n))
    }
}
impl From<Vec<J>> for J {
    fn from(v: Vec<J>) -> J {
        J::Arr(v)
    }
}
impl From<Option<String>> for J {
    fn from(v: Option<String>) -> J {
        v.map_or(J::Null, J::Str)
    }
}

impl J {
    pub fn from_value(v: &Value) -> J {
        match v {
            Value::Null => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Number(n) => J::Num(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => J::Str(s.clone()),
            Value::Array(a) => J::Arr(a.iter().map(J::from_value).collect()),
            Value::Object(o) => J::Obj(o.iter().map(|(k, v)| (k.clone(), J::from_value(v))).collect()),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            J::Null => Value::Null,
            J::Bool(b) => Value::Bool(*b),
            J::Num(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
            J::Str(s) => Value::String(s.clone()),
            J::Arr(a) => Value::Array(a.iter().map(J::to_value).collect()),
            J::Obj(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), v.to_value())).collect()),
        }
    }

    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut J> {
        match self {
            J::Obj(o) => o.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// replace in place (keeps the key's position) or append
    pub fn set(&mut self, key: &str, v: J) {
        if let J::Obj(o) = self {
            match o.iter_mut().find(|(k, _)| k == key) {
                Some((_, slot)) => *slot = v,
                None => o.push((key.to_string(), v)),
            }
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            J::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&Vec<J>> {
        match self {
            J::Arr(a) => Some(a),
            _ => None,
        }
    }

    /// JS truthiness of the value (`if (v)`)
    pub fn truthy(&self) -> bool {
        match self {
            J::Null => false,
            J::Bool(b) => *b,
            J::Num(n) => *n != 0.0 && !n.is_nan(),
            J::Str(s) => !s.is_empty(),
            J::Arr(_) | J::Obj(_) => true,
        }
    }

    /// `String(v)` of a JSON value
    pub fn js_string(&self) -> String {
        match self {
            J::Null => "null".into(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => js_num(*n),
            J::Str(s) => s.clone(),
            J::Arr(a) => a.iter().map(|v| if matches!(v, J::Null) { String::new() } else { v.js_string() }).collect::<Vec<_>>().join(","),
            J::Obj(_) => "[object Object]".into(),
        }
    }

    pub fn parse(s: &str) -> Result<J, String> {
        let mut p = Parser { b: s.as_bytes(), i: 0 };
        p.ws();
        let v = p.value(0)?;
        p.ws();
        if p.i != p.b.len() {
            return Err(format!("Unexpected non-whitespace character after JSON at position {}", p.i));
        }
        Ok(v)
    }

    /// `JSON.stringify(v)`
    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// `JSON.stringify(v, null, 2)`
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, depth: usize) {
        let nl = |out: &mut String, d: usize| {
            if let Some(n) = indent {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', n * d));
            }
        };
        match self {
            J::Null => out.push_str("null"),
            J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => out.push_str(&js_num(*n)),
            J::Str(s) => out.push_str(&quote(s)),
            J::Arr(a) if a.is_empty() => out.push_str("[]"),
            J::Arr(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    nl(out, depth + 1);
                    v.write(out, indent, depth + 1);
                }
                nl(out, depth);
                out.push(']');
            }
            J::Obj(o) if o.is_empty() => out.push_str("{}"),
            J::Obj(o) => {
                out.push('{');
                for (i, (k, v)) in o.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    nl(out, depth + 1);
                    out.push_str(&quote(k));
                    out.push(':');
                    if indent.is_some() {
                        out.push(' ');
                    }
                    v.write(out, indent, depth + 1);
                }
                nl(out, depth);
                out.push('}');
            }
        }
    }
}

fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// `String(n)` / what JSON.stringify writes for a number
pub fn js_num(n: f64) -> String {
    if !n.is_finite() {
        return "null".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    let neg = n < 0.0;
    // shortest round-trip digits and exponent: d.ddde<x>
    let e = format!("{:e}", n.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let pt = exp + 1; // position of the decimal point relative to the digits
    let body = if k <= pt && pt <= 21 {
        format!("{digits}{}", "0".repeat(usize::try_from(pt - k).unwrap_or(0)))
    } else if 0 < pt && pt <= 21 {
        format!("{}.{}", &digits[..usize::try_from(pt).unwrap_or(0)], &digits[usize::try_from(pt).unwrap_or(0)..])
    } else if -6 < pt && pt <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-pt).unwrap_or(0)))
    } else {
        let sign = if pt - 1 < 0 { '-' } else { '+' };
        let ex = (pt - 1).abs();
        if k == 1 { format!("{digits}e{sign}{ex}") } else { format!("{}.{}e{sign}{ex}", &digits[..1], &digits[1..]) }
    };
    if neg { format!("-{body}") } else { body }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} in JSON at position {}", self.i))
    }

    fn lit(&mut self, word: &str, v: J) -> Result<J, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            self.err("Unexpected token")
        }
    }

    fn value(&mut self, depth: usize) -> Result<J, String> {
        if depth > 512 {
            return self.err("Nesting too deep");
        }
        match self.b.get(self.i) {
            None => Err("Unexpected end of JSON input".into()),
            Some(b'n') => self.lit("null", J::Null),
            Some(b't') => self.lit("true", J::Bool(true)),
            Some(b'f') => self.lit("false", J::Bool(false)),
            Some(b'"') => Ok(J::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(J::Arr(a));
                }
                loop {
                    self.ws();
                    a.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(J::Arr(a));
                        }
                        _ => return self.err("Unexpected token"),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut o: Vec<(String, J)> = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(J::Obj(o));
                }
                loop {
                    self.ws();
                    if self.b.get(self.i) != Some(&b'"') {
                        return self.err("Unexpected token");
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("Unexpected token");
                    }
                    self.i += 1;
                    self.ws();
                    let v = self.value(depth + 1)?;
                    // a repeated key keeps its first position and the last value, as in JS
                    match o.iter_mut().find(|(ek, _)| *ek == k) {
                        Some((_, slot)) => *slot = v,
                        None => o.push((k, v)),
                    }
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(J::Obj(o));
                        }
                        _ => return self.err("Unexpected token"),
                    }
                }
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => self.err("Unexpected token"),
        }
    }

    fn number(&mut self) -> Result<J, String> {
        let s = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        match self.b.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            _ => return self.err("No number after minus sign"),
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                return self.err("Unterminated fractional number");
            }
            while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                return self.err("Exponent part is missing a number");
            }
            while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        let t = std::str::from_utf8(&self.b[s..self.i]).unwrap_or("0");
        t.parse::<f64>().map(J::Num).map_err(|_| "Bad number".to_string())
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.b.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok());
        match h {
            Some(v) => {
                self.i += 4;
                Ok(v)
            }
            None => self.err("Bad Unicode escape"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.i) else { return Err("Unterminated string in JSON".into()) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return Err("Unterminated string in JSON".into()) };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xD800..0xDC00).contains(&hi) && self.b[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{fffd}')
                                } else {
                                    self.i = save;
                                    '\u{fffd}'
                                }
                            } else {
                                char::from_u32(hi).unwrap_or('\u{fffd}')
                            }
                        }
                        _ => return self.err("Bad escaped character"),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                0..=0x1f => return self.err("Bad control character in string literal"),
                _ => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_matches_js_pretty() {
        let j = J::parse(r#"{"b":1,"a":[1,2,{"z":null}],"c":{},"d":[],"e":"x\né","f":1.5,"g":-0,"h":1e21,"i":0.000001,"j":1e-7}"#).unwrap();
        assert_eq!(
            j.pretty(),
            "{\n  \"b\": 1,\n  \"a\": [\n    1,\n    2,\n    {\n      \"z\": null\n    }\n  ],\n  \"c\": {},\n  \"d\": [],\n  \"e\": \"x\\né\",\n  \"f\": 1.5,\n  \"g\": 0,\n  \"h\": 1e+21,\n  \"i\": 0.000001,\n  \"j\": 1e-7\n}"
        );
        assert_eq!(J::parse("[1,2]").unwrap().compact(), "[1,2]");
        assert!(J::parse("{\"a\":1,}").is_err());
        assert!(J::parse("{} x").is_err());
        assert_eq!(J::parse(r#"{"a":1,"b":2,"a":3}"#).unwrap().compact(), r#"{"a":3,"b":2}"#);
    }

    #[test]
    fn number_text() {
        assert_eq!(js_num(1920.0), "1920");
        assert_eq!(js_num(0.1), "0.1");
        assert_eq!(js_num(123456789012.5), "123456789012.5");
    }
}
