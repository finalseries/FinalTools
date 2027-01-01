//! An index's text read so that a value no parser can hold costs only the part it is in. `serde_json` gives up the whole
//! text for a number too large, half a surrogate pair or too deep a nesting, though the text is JSON; in a list that
//! every version of the program reads, such a value may be in a field that this version only passes over.

use serde::de::IgnoredAny;
use serde_json::{Map, Value};

/// How deep a text is read. What an index has is at most 11 deep.
const MAX_DEPTH: usize = 16;
/// `serde_json` takes an object with this key for the value that its text spells, where a field is a [`Value`]. It is read
/// as another key that no field has.
const PARSERS_OWN: &str = "$serde_json::private::RawValue";

/// The value of `text`, or none when it is not JSON. In place of each value that cannot be held (one nested deeper than
/// [`MAX_DEPTH`] and that of a key said twice are among them) there is an object of one field without a name. Nothing in
/// an index may be one, so what holds it is off its shape; null, or an object without fields, would pass for what is not
/// said.
pub(crate) fn read(text: &str) -> Option<Value> {
    // This passes over every value without holding it, so it refuses only what is not JSON. The reader counts on that.
    serde_json::from_str::<IgnoredAny>(text).ok()?;
    Some(Reader { text, at: 0 }.value(MAX_DEPTH))
}

fn unreadable() -> Value {
    Value::Object(Map::from_iter([(String::new(), Value::Null)]))
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    /// The next byte that is not white space, or what separates two values; 0 at the end.
    fn peek(&mut self) -> u8 {
        let rest = &self.text.as_bytes()[self.at..];
        self.at += rest.iter().take_while(|b| b" \t\r\n,:".contains(b)).count();
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    fn value(&mut self, depth: usize) -> Value {
        match self.peek() {
            b'{' | b'[' if depth == 0 => {
                self.pass_over();
                unreadable()
            }
            b'{' => self.object(depth - 1),
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                while !matches!(self.peek(), b']' | 0) {
                    list.push(self.value(depth - 1));
                }
                self.at += 1;
                Value::Array(list)
            }
            _ => serde_json::from_str(self.plain()).unwrap_or_else(|_| unreadable()),
        }
    }

    fn object(&mut self, depth: usize) -> Value {
        self.at += 1;
        let mut map = Map::new();
        while !matches!(self.peek(), b'}' | 0) {
            let key = serde_json::from_str::<String>(self.plain()).unwrap_or_default();
            let key = if key == PARSERS_OWN { format!(" {key}") } else { key };
            let value = self.value(depth);
            let value = if map.contains_key(&key) { unreadable() } else { value };
            map.insert(key, value);
        }
        self.at += 1;
        Value::Object(map)
    }

    /// The text of the string, number or word that begins here.
    fn plain(&mut self) -> &'a str {
        let rest = &self.text[self.at..];
        let long = if rest.starts_with('"') {
            let mut escaped = false;
            let end = rest.bytes().skip(1).position(|b| {
                let ends = b == b'"' && !escaped;
                escaped = b == b'\\' && !escaped;
                ends
            });
            end.map_or(rest.len(), |end| end + 2)
        } else {
            rest.bytes().position(|b| b" \t\r\n,:]}".contains(&b)).unwrap_or(rest.len())
        };
        self.at += long;
        &rest[..long]
    }

    /// Goes past the list or object that begins here.
    fn pass_over(&mut self) {
        let mut open = 0;
        loop {
            match self.peek() {
                b'{' | b'[' => open += 1,
                b'}' | b']' => open -= 1,
                0 => return,
                _ => {
                    self.plain();
                    continue;
                }
            }
            self.at += 1;
            if open == 0 {
                return;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// Each is JSON, and no value can be held for it.
    pub(crate) fn unreadables() -> Vec<String> {
        vec![format!("{}{}", "[".repeat(5000), "]".repeat(5000)), format!(r#"{}"]}}"{}"#, r#"{"a":"#.repeat(5000), "}".repeat(5000)), "1e400".into(), r#""\ud800""#.into(), r#"{"\ud800":1}"#.into(), r#"{"a":1,"a":2}"#.into()]
    }

    #[test]
    fn what_can_be_held_is_read_as_serde_json_reads_it() {
        for text in [
            r#" { "a" : [ 1 , -2.5e3 , 18446744073709551615 , true , false , null , [ ] , { } ] , "b\"\\" : "]}, \\\" 一句话 \u4e00 \ud83d\ude00\n" } "#,
            r#"{"a":[1,[2,[3,{"b":"c\\"}]],"d"],"e":{"f":{},"g":[]}}"#,
            r#""一""#,
            "0",
            "null",
            "[]",
            "\t[\r\n\"\\\\\",\"\"]\n",
        ] {
            assert_eq!(read(text), Some(serde_json::from_str(text).unwrap()), "{text}");
        }
    }

    #[test]
    fn what_cannot_be_held_is_replaced_and_the_rest_is_read() {
        for off in unreadables() {
            let short: String = off.chars().take(60).collect();
            assert_eq!(read(&format!(r#"{{"a": [1, {off}, "b"], "c": {off}, "d": 2}}"#)).map(|v| (v["a"][0].clone(), v["a"][2].clone(), v["c"].as_str().is_none(), v["d"].clone())), Some((json!(1), json!("b"), true, json!(2))), "{short}");
        }
        for off in &unreadables()[2..4] {
            assert_eq!(read(off), Some(json!({ "": null })), "{off}");
        }
        assert_eq!(read(r#"{"a":1,"b":2,"a":3,"\ud800":4}"#), Some(json!({ "a": { "": null }, "b": 2, "": 4 })), "a key said twice, and one that is no text");
        assert_eq!(read(&format!("{}1{}", "[".repeat(16), "]".repeat(16))), serde_json::from_str(&format!("{}1{}", "[".repeat(16), "]".repeat(16))).ok());
        assert_eq!(read(&format!("{}{}", "[".repeat(17), "]".repeat(17))), serde_json::from_str(&format!("{}{{\"\":null}}{}", "[".repeat(16), "]".repeat(16))).ok());
    }

    #[test]
    fn an_object_with_the_parsers_own_key_stays_an_object() {
        for key in ["$", "\\u0024"] {
            let v = read(&format!(r#"{{"{key}serde_json::private::RawValue":"false"}}"#)).unwrap();
            assert_eq!(serde_json::from_value::<Value>(v.clone()).unwrap(), v);
            assert_eq!(v.as_object().map(Map::len), Some(1));
        }
    }

    #[test]
    fn what_is_not_json_is_none() {
        for text in ["", "nope", "{", "[1,]", "[1 2]", r#"{"a" 1}"#, r#"{"a":1,}"#, r#""a"#, "[1]]", "{}{}", "[01]", "'a'"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
