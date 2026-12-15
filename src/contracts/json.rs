//! Reject duplicate keys before the request reaches schema validation,
//! authorization or operation hashing. Checks apply inside nested files too.
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use std::fmt;

pub fn parse_json(bytes: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice::<Unique>(bytes).map(|v| v.0)
}

struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Json).map(Unique)
    }
}

struct Json;

impl<'de> Visitor<'de> for Json {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value with unique object fields")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(de::Error::custom("Duplicate JSON field"));
            }
            object.insert(key, map.next_value::<Unique>()?.0);
        }
        Ok(Value::Object(object))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(n) = values.next_element::<Unique>()? {
            list.push(n.0);
        }
        Ok(Value::Array(list))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(b.into())
    }
    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(s.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_duplicates_at_every_depth() {
        let sample = br#"{"n":7,"f":[null,-42,true,false,1.25,{"x":"y"}]}"#;
        assert_eq!(
            parse_json(sample).unwrap(),
            serde_json::from_slice::<Value>(sample).unwrap()
        );
        assert!(parse_json(br#"{"x":false,"x":true}"#).is_err());
        assert!(parse_json(br#"{"files":[{"path":"a","\u0070ath":"b"}]}"#).is_err());
        assert!(parse_json(br#"{}{}"#).is_err());
    }
}
