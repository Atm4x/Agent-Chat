//! Frontend-neutral, bounded authoring IR. Neither expansion nor typed decoding
//! requires a JSON round trip. JSON is one input codec, not the language model.
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{
        self, IntoDeserializer, Visitor,
        value::{Error, MapDeserializer, SeqDeserializer, StringDeserializer},
    },
};
use std::{collections::BTreeMap, fmt};

pub type Record = BTreeMap<String, Source>;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Source {
    Null,
    Bool(bool),
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    Text(String),
    Array(Vec<Source>),
    Object(Record),
}
impl Source {
    pub fn record<const N: usize>(fields: [(&str, Self); N]) -> Self {
        Self::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Self::Text(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub fn is_string(&self) -> bool {
        self.as_str().is_some()
    }
    pub fn as_object(&self) -> Option<&Record> {
        if let Self::Object(o) = self {
            Some(o)
        } else {
            None
        }
    }
    pub fn as_object_mut(&mut self) -> Option<&mut Record> {
        if let Self::Object(o) = self {
            Some(o)
        } else {
            None
        }
    }
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_object()?.get(key)
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Signed(n) => Some(*n),
            Self::Unsigned(n) => i64::try_from(*n).ok(),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Signed(n) => Some(*n as f64),
            Self::Unsigned(n) => Some(*n as f64),
            Self::Float(n) => Some(*n),
            _ => None,
        }
    }
    pub fn decode<T: de::DeserializeOwned>(self) -> Result<T, String> {
        T::deserialize(self).map_err(|e| e.to_string())
    }
    pub fn encoded_size(&self) -> Result<usize, String> {
        fn text_size(s: &str) -> usize {
            2 + s
                .bytes()
                .map(|b| match b {
                    b'"' | b'\\' | 8 | 9 | 10 | 12 | 13 => 2,
                    0..=31 => 6,
                    _ => 1,
                })
                .sum::<usize>()
        }
        Ok(match self {
            Self::Null => 4,
            Self::Bool(true) => 4,
            Self::Bool(false) => 5,
            Self::Signed(n) => n.to_string().len(),
            Self::Unsigned(n) => n.to_string().len(),
            Self::Float(n) if n.is_finite() => zmij::Buffer::new().format_finite(*n).len(),
            Self::Float(_) => return Err("Non-finite source number".into()),
            Self::Text(s) => text_size(s),
            Self::Array(a) => {
                let mut n = 2 + a.len().saturating_sub(1);
                for v in a {
                    n += v.encoded_size()?;
                }
                n
            }
            Self::Object(o) => {
                let mut n = 2 + o.len().saturating_sub(1);
                for (k, v) in o {
                    n += text_size(k) + 1 + v.encoded_size()?;
                }
                n
            }
        })
    }
}
impl From<String> for Source {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}
impl From<&str> for Source {
    fn from(s: &str) -> Self {
        Self::Text(s.into())
    }
}
impl From<bool> for Source {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<i64> for Source {
    fn from(n: i64) -> Self {
        Self::Signed(n)
    }
}
impl From<f64> for Source {
    fn from(n: f64) -> Self {
        Self::Float(n)
    }
}
impl From<crate::dsl::RuntimeValue> for Source {
    fn from(v: crate::dsl::RuntimeValue) -> Self {
        v.to_source()
    }
}
impl std::ops::Index<&str> for Source {
    type Output = Source;
    fn index(&self, k: &str) -> &Source {
        self.get(k).unwrap_or(&Source::Null)
    }
}
#[cfg(test)]
impl std::ops::Index<usize> for Source {
    type Output = Source;
    fn index(&self, i: usize) -> &Source {
        if let Source::Array(a) = self {
            &a[i]
        } else {
            panic!("not an array")
        }
    }
}
impl PartialEq<&str> for Source {
    fn eq(&self, s: &&str) -> bool {
        self.as_str() == Some(*s)
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Source;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a bounded source value")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Source, E> {
                Ok(Source::Null)
            }
            fn visit_none<E: de::Error>(self) -> Result<Source, E> {
                Ok(Source::Null)
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Source, E> {
                Ok(Source::Bool(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Source, E> {
                Ok(Source::Signed(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Source, E> {
                Ok(Source::Unsigned(v))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Source, E> {
                if v.is_finite() {
                    Ok(Source::Float(v))
                } else {
                    Err(E::custom("Non-finite source number"))
                }
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Source, E> {
                Ok(Source::Text(v.into()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Source, E> {
                Ok(Source::Text(v))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut a: A) -> Result<Source, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = a.next_element()? {
                    if out.len() >= 512 {
                        return Err(de::Error::custom("Array limit"));
                    }
                    out.push(v);
                }
                Ok(Source::Array(out))
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut a: A) -> Result<Source, A::Error> {
                let mut out = Record::new();
                while let Some((k, v)) = a.next_entry()? {
                    if out.len() >= 64 {
                        return Err(de::Error::custom("Object limit"));
                    }
                    if out.insert(k, v).is_some() {
                        return Err(de::Error::custom("Duplicate source field"));
                    }
                }
                Ok(Source::Object(out))
            }
        }
        d.deserialize_any(Read)
    }
}
impl<'de> IntoDeserializer<'de, Error> for Source {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}
impl<'de> Deserializer<'de> for Source {
    type Error = Error;
    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Self::Null => v.visit_unit(),
            Self::Bool(b) => v.visit_bool(b),
            Self::Signed(n) => v.visit_i64(n),
            Self::Unsigned(n) => v.visit_u64(n),
            Self::Float(n) => v.visit_f64(n),
            Self::Text(s) => v.visit_string(s),
            Self::Array(a) => v.visit_seq(SeqDeserializer::new(a.into_iter())),
            Self::Object(o) => v.visit_map(MapDeserializer::new(o.into_iter())),
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Self::Null => v.visit_none(),
            other => v.visit_some(other),
        }
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Error> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        match self {
            Self::Text(s) => v.visit_enum(StringDeserializer::<Error>::new(s)),
            _ => Err(de::Error::custom("Expected enum name")),
        }
    }
    serde::forward_to_deserialize_any! {bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier ignored_any}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized_cost_matches_prior_codec() {
        for source in [
            r#"[null,true,false,-42,0,18446744073709551615,1.0,1e-100,1e100,-0.0]"#,
            r#"{"\u0000":"\b\f\t\r\n\u0001\u001f\\\"Привет😀","array":[{},[]]}"#,
            include_str!("../../../tests/fixtures/v46_nested.json"),
        ] {
            let v: Source = serde_json::from_str(source).unwrap();
            assert_eq!(
                v.encoded_size().unwrap(),
                serde_json::to_vec(&v).unwrap().len()
            );
        }
        assert_eq!(
            Source::Unsigned(u64::MAX).decode::<u64>().unwrap(),
            u64::MAX
        );
    }
}
