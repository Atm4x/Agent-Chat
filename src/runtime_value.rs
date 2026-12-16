//! Shared immutable structural values, including the compact numeric-array representation.
use crate::number_vector::{MAX_LEN, NumberVector};
use crate::ui_source::Source;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, sync::Arc};

const MAX_DEPTH: usize = 6;
const MAX_RECORD_FIELDS: usize = 16;
const MAX_VALUE_NODES: usize = 512;
const MAX_VALUE_BYTES: usize = 16 * 1024;
const MAX_TYPE_NODES: usize = 128;

pub type Vars = BTreeMap<String, RuntimeValue>;

pub(crate) fn optional_same_bits(a:Option<&RuntimeValue>,b:Option<&RuntimeValue>)->bool {
    match (a,b){(Some(a),Some(b))=>a.same_bits(b),(None,None)=>true,_=>false}
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    Boolean,
    Number,
    Text,
    NumberVector,
    Array(Arc<ValueType>),
    Record(Arc<BTreeMap<String, ValueType>>),
}

pub fn field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

impl ValueType {
    pub fn array(element: Self) -> Self {
        if element == Self::Number {
            Self::NumberVector
        } else {
            Self::Array(Arc::new(element))
        }
    }

    pub fn record(fields: BTreeMap<String, ValueType>) -> Self {
        Self::Record(Arc::new(fields))
    }

    pub(crate) fn memo_charge(&self) -> usize {
        std::mem::size_of::<Self>() + match self {
            Self::Array(t) => 32 + t.memo_charge(),
            Self::Record(fields) => 64 + fields.iter().map(|(k,t)| 64 + k.capacity() + t.memo_charge()).sum::<usize>(),
            _ => 0,
        }
    }

    pub fn element(&self) -> Option<Self> {
        match self {
            Self::NumberVector => Some(Self::Number),
            Self::Array(t) => Some((**t).clone()),
            _ => None,
        }
    }

    pub fn of(value: &RuntimeValue) -> Self {
        match value {
            RuntimeValue::Bool(_) => Self::Boolean,
            RuntimeValue::Num(_) => Self::Number,
            RuntimeValue::Text(_) => Self::Text,
            RuntimeValue::Vector(_) => Self::NumberVector,
            RuntimeValue::Array(a) => Self::Array(a.array_type.clone()),
            RuntimeValue::Record(r) => r.schema.clone(),
        }
    }

    fn measure(&self, depth: usize, nodes: &mut usize) -> bool {
        *nodes += 1;
        if depth > MAX_DEPTH || *nodes > MAX_TYPE_NODES {
            return false;
        }
        match self {
            Self::Array(t) => **t != Self::Number && t.measure(depth + 1, nodes),
            Self::Record(fields) => {
                !fields.is_empty()
                    && fields.len() <= MAX_RECORD_FIELDS
                    && fields
                        .iter()
                        .all(|(k, t)| field_name(k) && t.measure(depth + 1, nodes))
            }
            _ => true,
        }
    }

    pub fn valid(&self) -> bool {
        self.measure(0, &mut 0)
    }

    fn valid_encoded_size(&self) -> usize {
        match self {
            Self::Boolean => 9,
            Self::Number => 8,
            Self::Text => 6,
            Self::NumberVector => 15,
            Self::Array(element) => 10 + element.valid_encoded_size(),
            Self::Record(fields) => 13 + fields.len().saturating_sub(1)
                + fields.iter().map(|(key, ty)| key.len() + 3 + ty.valid_encoded_size()).sum::<usize>(),
        }
    }

    fn from_source(source: Source, depth: usize) -> Result<Self, String> {
        if depth > MAX_DEPTH {
            return Err("Compound type nesting limit".into());
        }
        let result = match source {
            Source::Text(name) => match name.as_str() {
                "boolean" => Self::Boolean,
                "number" => Self::Number,
                "text" => Self::Text,
                "number_vector" => Self::NumberVector,
                _ => return Err(format!("Unknown value type: {name}")),
            },
            Source::Object(mut map) if map.len() == 1 => {
                if let Some(t) = map.remove("array") {
                    Self::array(Self::from_source(t, depth + 1)?)
                } else if let Some(Source::Object(fields)) = map.remove("record") {
                    Self::record(
                        fields
                            .into_iter()
                            .map(|(k, v)| Ok((k, Self::from_source(v, depth + 1)?)))
                            .collect::<Result<_, String>>()?,
                    )
                } else {
                    return Err("Expected array or record type".into());
                }
            }
            _ => return Err("Expected value type".into()),
        };
        if !result.valid() {
            return Err("Compound type limit or invalid field".into());
        }
        Ok(result)
    }

    pub fn to_source(&self) -> Source {
        match self {
            Self::Boolean => "boolean".into(),
            Self::Number => "number".into(),
            Self::Text => "text".into(),
            Self::NumberVector => "number_vector".into(),
            Self::Array(t) => Source::record([("array", t.to_source())]),
            Self::Record(fields) => Source::record([(
                "record",
                Source::Object(
                    fields
                        .iter()
                        .map(|(k, t)| (k.clone(), t.to_source()))
                        .collect(),
                ),
            )]),
        }
    }
}
impl Serialize for ValueType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_source().serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for ValueType {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::from_source(Source::deserialize(d)?, 0).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArrayValue {
    array_type: Arc<ValueType>,
    items: Arc<[RuntimeValue]>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RecordValue {
    record: Arc<Vars>,
    #[serde(skip)]
    schema: ValueType,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum RuntimeValue {
    Bool(bool),
    Num(f64),
    Text(String),
    Vector(NumberVector),
    Array(ArrayValue),
    Record(RecordValue),
}
impl RuntimeValue {
    pub fn array(element: Option<ValueType>, values: Vec<Self>) -> Result<Self, String> {
        let element = element.unwrap_or_else(|| values.first().map_or(ValueType::Number, ValueType::of));
        Self::array_with_type(ValueType::array(element), values)
    }

    pub(crate) fn array_with_type(ty: ValueType, values: Vec<Self>) -> Result<Self, String> {
        if values.len() > MAX_LEN {
            return Err("Array length limit (64)".into());
        }
        if ty == ValueType::NumberVector {
            return Ok(Self::Vector(NumberVector::new(
                values.into_iter().map(|v| v.num().ok_or("Expected number in numeric array"))
                    .collect::<Result<_, _>>()?,
            )?));
        }
        let ValueType::Array(element) = ty else { return Err("Expected array type".into()); };
        if !element.valid() || values.iter().any(|v| ValueType::of(v) != *element) {
            return Err("Array elements must have one declared type".into());
        }
        let result = Self::Array(ArrayValue { array_type: element, items: values.into() });
        if !result.valid(8192) {
            return Err("Compound value budget exceeded".into());
        }
        Ok(result)
    }

    pub fn record(fields: Vars) -> Result<Self, String> {
        let schema = ValueType::record(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), ValueType::of(v)))
                .collect(),
        );
        Self::record_with_type(fields, schema)
    }

    pub(crate) fn record_with_type(fields: Vars, schema: ValueType) -> Result<Self, String> {
        let ValueType::Record(types) = &schema else {
            return Err("Expected record type".into());
        };
        if fields.len() != types.len() || fields.iter().any(|(key, value)| types.get(key) != Some(&ValueType::of(value))) {
            return Err("Record fields must match declared type".into());
        }
        let result = Self::Record(RecordValue {
            record: Arc::new(fields),
            schema,
        });
        if !result.valid(8192) {
            return Err("Invalid record fields or compound value budget exceeded".into());
        }
        Ok(result)
    }

    fn from_source(source: Source, depth: usize) -> Result<Self, String> {
        if depth > MAX_DEPTH {
            return Err("Compound value nesting limit".into());
        }
        let result = match source {
            Source::Bool(b) => Self::Bool(b),
            Source::Text(s) => Self::Text(s),
            Source::Signed(n) => Self::Num(n as f64),
            Source::Unsigned(n) => Self::Num(n as f64),
            Source::Float(n) => Self::Num(n),
            Source::Array(items) => Self::array(
                None,
                items
                    .into_iter()
                    .map(|v| Self::from_source(v, depth + 1))
                    .collect::<Result<_, _>>()?,
            )?,
            Source::Object(mut o) if o.len() == 1 && o.contains_key("record") => {
                let Some(Source::Object(fields)) = o.remove("record") else {
                    return Err("Expected record fields".into());
                };
                Self::record(
                    fields
                        .into_iter()
                        .map(|(k, v)| Ok((k, Self::from_source(v, depth + 1)?)))
                        .collect::<Result<_, String>>()?,
                )?
            }
            Source::Object(mut o)
                if o.len() == 2 && o.contains_key("array_type") && o.contains_key("items") =>
            {
                let element = ValueType::from_source(o.remove("array_type").unwrap(), 0)?;
                let Some(Source::Array(items)) = o.remove("items") else {
                    return Err("Expected array items".into());
                };
                Self::array(
                    Some(element),
                    items
                        .into_iter()
                        .map(|v| Self::from_source(v, depth + 1))
                        .collect::<Result<_, _>>()?,
                )?
            }
            _ => return Err("Expected a literal value".into()),
        };
        if !result.valid(8192) {
            return Err("Invalid or oversized literal value".into());
        }
        Ok(result)
    }

    pub fn to_source(&self) -> Source {
        match self {
            Self::Bool(b) => (*b).into(),
            Self::Num(n) => (*n).into(),
            Self::Text(s) => s.clone().into(),
            Self::Vector(v) => Source::Array(v.iter().copied().map(Source::Float).collect()),
            Self::Array(a) => Source::record([
                ("array_type", a.array_type.to_source()),
                (
                    "items",
                    Source::Array(a.items.iter().map(Self::to_source).collect()),
                ),
            ]),
            Self::Record(r) => Source::record([(
                "record",
                Source::Object(
                    r.record
                        .iter()
                        .map(|(k, v)| (k.clone(), v.to_source()))
                        .collect(),
                ),
            )]),
        }
    }

    pub fn display(&self) -> String {
        match self {
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => {
                if *n != 0.0 && (n.abs() < 0.0001 || n.abs() >= 1e9) {
                    format!("{n:.6e}")
                } else {
                    n.to_string()
                }
            }
            Self::Text(t) => t.clone(),
            Self::Vector(values) => format!(
                "[{}]",
                values
                    .iter()
                    .map(|n| Self::Num(*n).display())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Array(_) | Self::Record(_) => self.payload().to_string(),
        }
    }

    pub fn num(&self) -> Option<f64> {
        if let Self::Num(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    pub fn boolean(&self) -> Option<bool> {
        if let Self::Bool(b) = self {
            Some(*b)
        } else {
            None
        }
    }
    pub fn vector(&self) -> Option<&[f64]> {
        if let Self::Vector(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn fields(&self) -> Option<&Vars> {
        if let Self::Record(r) = self {
            Some(&r.record)
        } else {
            None
        }
    }
    pub fn array_len(&self) -> Option<usize> {
        match self {
            Self::Vector(v) => Some(v.len()),
            Self::Array(a) => Some(a.items.len()),
            _ => None,
        }
    }
    pub fn array_at(&self, index: usize) -> Option<Self> {
        self.array_at_value(index).map(std::borrow::Cow::into_owned)
    }
    pub(crate) fn array_at_value(&self,index:usize)->Option<std::borrow::Cow<'_,Self>>{
        match self {
            Self::Vector(v)=>v.get(index).map(|v|std::borrow::Cow::Owned(Self::Num(*v))),
            Self::Array(a)=>a.items.get(index).map(std::borrow::Cow::Borrowed),
            _=>None,
        }
    }
    pub fn array_values(&self) -> Option<Vec<Self>> {
        match self {
            Self::Vector(v) => Some(v.iter().map(|n| Self::Num(*n)).collect()),
            Self::Array(a) => Some(a.items.to_vec()),
            _ => None,
        }
    }

    pub fn append(&self, value: Self) -> Result<Self, String> {
        if self.array_len().ok_or("Expected array")? >= MAX_LEN {
            return Err("Array length limit (64)".into());
        }
        if let Self::Vector(v) = self {
            let mut next = v.to_vec();
            next.push(value.num().ok_or("Expected number in numeric array")?);
            return Ok(Self::Vector(NumberVector::new(next)?));
        }
        let Self::Array(a) = self else {
            return Err("Expected array".into());
        };
        let mut next = a.items.to_vec();
        next.push(value);
        Self::array_with_type(ValueType::Array(a.array_type.clone()), next)
    }
    pub fn replace_at(&self, index: usize, value: Self) -> Result<Self, String> {
        if index >= self.array_len().ok_or("Expected array")? {
            return Err("Array index out of bounds".into());
        }
        if let Self::Vector(v) = self {
            let mut next = v.to_vec();
            next[index] = value.num().ok_or("Expected number in numeric array")?;
            return Ok(Self::Vector(NumberVector::new(next)?));
        }
        let Self::Array(a) = self else {
            return Err("Expected array".into());
        };
        let mut next = a.items.to_vec();
        next[index] = value;
        Self::array_with_type(ValueType::Array(a.array_type.clone()), next)
    }
    pub fn remove_at(&self, index: usize) -> Result<Self, String> {
        if index >= self.array_len().ok_or("Expected array")? {
            return Err("Array index out of bounds".into());
        }
        if let Self::Vector(v) = self {
            let mut next = v.to_vec();
            next.remove(index);
            return Ok(Self::Vector(NumberVector::new(next)?));
        }
        let Self::Array(a) = self else {
            return Err("Expected array".into());
        };
        let mut next = a.items.to_vec();
        next.remove(index);
        Self::array_with_type(ValueType::Array(a.array_type.clone()), next)
    }
    pub fn slice(&self, start: usize, end: usize) -> Result<Self, String> {
        if start > end || end > self.array_len().ok_or("Expected array")? {
            return Err("Invalid array slice".into());
        }
        if let Self::Vector(v) = self {
            return Ok(Self::Vector(NumberVector::new(v[start..end].to_vec())?));
        }
        let Self::Array(a) = self else {
            return Err("Expected array".into());
        };
        Self::array_with_type(ValueType::Array(a.array_type.clone()), a.items[start..end].to_vec())
    }

    pub fn payload(&self) -> serde_json::Value {
        match self {
            Self::Bool(b) => serde_json::json!(b),
            Self::Num(n) => serde_json::json!(n),
            Self::Text(s) => serde_json::json!(s),
            Self::Vector(v) => serde_json::json!(v),
            Self::Array(a) => serde_json::Value::Array(a.items.iter().map(Self::payload).collect()),
            Self::Record(r) => serde_json::Value::Object(
                r.record
                    .iter()
                    .map(|(k, v)| (k.clone(), v.payload()))
                    .collect(),
            ),
        }
    }

    pub fn valid(&self, text_limit: usize) -> bool {
        fn measure(
            value: &RuntimeValue,
            text_limit: usize,
            depth: usize,
            nodes: &mut usize,
            bytes: &mut usize,
        ) -> bool {
            *nodes += 1;
            *bytes += 8;
            if depth > MAX_DEPTH || *nodes > MAX_VALUE_NODES || *bytes > MAX_VALUE_BYTES {
                return false;
            }
            let valid = match value {
                RuntimeValue::Bool(_) => true,
                RuntimeValue::Num(n) => n.is_finite() && n.abs() <= 1e15,
                RuntimeValue::Text(s) => {
                    *bytes += s.len();
                    s.len() <= text_limit
                }
                RuntimeValue::Vector(v) => {
                    *nodes += v.len();
                    *bytes += 8 * v.len();
                    true
                }
                RuntimeValue::Array(a) => {
                    if !a.array_type.valid() {
                        return false;
                    }
                    *bytes += a.array_type.valid_encoded_size();
                    a.items.len() <= MAX_LEN
                        && a.items
                            .iter()
                            .all(|v| measure(v, text_limit, depth + 1, nodes, bytes))
                }
                RuntimeValue::Record(r) => {
                    !r.record.is_empty()
                        && r.record.len() <= MAX_RECORD_FIELDS
                        && r.record.iter().all(|(k, v)| {
                            *bytes += k.len();
                            field_name(k) && measure(v, text_limit, depth + 1, nodes, bytes)
                        })
                }
            };
            valid && *nodes <= MAX_VALUE_NODES && *bytes <= MAX_VALUE_BYTES
        }
        measure(self, text_limit, 0, &mut 0, &mut 0) && ValueType::of(self).valid()
    }
    pub fn same_kind(&self, other: &Self) -> bool {
        ValueType::of(self) == ValueType::of(other)
    }
    /// Rebase an exact-equal snapshot onto a newer immutable allocation so
    /// subsequent comparisons can use identity. Scalar values have no such
    /// storage; their existing exact comparison is already cheap.
    pub(crate) fn distinct_compound_storage(&self, other:&Self)->bool {
        match (self,other) {
            (Self::Vector(a),Self::Vector(b))=>!a.shares_storage(b),
            (Self::Array(a),Self::Array(b))=>!Arc::ptr_eq(&a.items,&b.items),
            (Self::Record(a),Self::Record(b))=>!Arc::ptr_eq(&a.record,&b.record),
            _=>false,
        }
    }
    pub fn same_bits(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.to_bits() == b.to_bits(),
            (Self::Vector(a), Self::Vector(b)) => a.same_bits(b),
            (Self::Array(a), Self::Array(b)) => {
                (Arc::ptr_eq(&a.array_type, &b.array_type) || a.array_type == b.array_type)
                    && (Arc::ptr_eq(&a.items, &b.items)
                        || a.items.len() == b.items.len()
                            && a.items
                                .iter()
                                .zip(b.items.iter())
                                .all(|(a, b)| a.same_bits(b)))
            }
            (Self::Record(a), Self::Record(b)) => {
                Arc::ptr_eq(&a.record, &b.record)
                    || a.record.len() == b.record.len()
                        && a.record
                            .iter()
                            .zip(b.record.iter())
                            .all(|((ka, a), (kb, b))| ka == kb && a.same_bits(b))
            }
            _ => self == other,
        }
    }
    /// Conservative logical charge for bounded caches. Shared allocations are
    /// charged again per retained reference; this is not a process RSS meter.
    pub(crate) fn memo_charge(&self) -> usize {
        let payload = match self {
            Self::Bool(_) | Self::Num(_) => 0,
            Self::Text(t) => t.capacity(),
            Self::Vector(v) => 32 + v.len() * std::mem::size_of::<f64>(),
            Self::Array(a) => 32 + a.array_type.memo_charge()
                + a.items.iter().map(Self::memo_charge).sum::<usize>(),
            Self::Record(r) => 64 + r.schema.memo_charge()
                + r.record.iter().map(|(k, v)| 64 + k.capacity() + v.memo_charge()).sum::<usize>(),
        };
        std::mem::size_of::<Self>() + payload
    }

}
impl<'de> Deserialize<'de> for RuntimeValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::from_source(Source::deserialize(d)?, 0).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn shared_type_descriptors_preserve_wire_and_exact_budget() {
        let types = [ValueType::Boolean, ValueType::Number, ValueType::Text, ValueType::NumberVector,
            ValueType::array(ValueType::Text), ValueType::record(BTreeMap::from([
                ("a".into(), ValueType::NumberVector), ("b_2".into(), ValueType::array(ValueType::record(BTreeMap::from([("flag".into(), ValueType::Boolean)]))))
            ]))];
        for ty in &types {
            assert!(ty.valid());
            assert_eq!(ty.valid_encoded_size(), ty.to_source().encoded_size().unwrap());
            let wire = serde_json::to_string(ty).unwrap();
            assert_eq!(wire.len(), ty.valid_encoded_size());
            assert_eq!(*ty, serde_json::from_str::<ValueType>(&wire).unwrap());
        }
        let schema = ValueType::record(BTreeMap::from([("n".into(), ValueType::Number)]));
        let record = RuntimeValue::record_with_type(Vars::from([("n".into(), RuntimeValue::Num(-0.0))]), schema.clone()).unwrap();
        assert!(RuntimeValue::record_with_type(Vars::from([("n".into(), RuntimeValue::Bool(true))]), schema.clone()).is_err());
        let (ValueType::Record(original), ValueType::Record(actual)) = (&schema, ValueType::of(&record)) else { panic!() };
        assert!(Arc::ptr_eq(original, &actual));
        let array = RuntimeValue::array(Some(schema), vec![record]).unwrap();
        let ty = ValueType::of(&array);
        let empty = array.slice(0,0).unwrap();
        let (ValueType::Array(original), ValueType::Array(actual)) = (&ty, ValueType::of(&empty)) else { panic!() };
        assert!(Arc::ptr_eq(original, &actual));
        let clone = array.clone();
        let restored: RuntimeValue = serde_json::from_str(&serde_json::to_string(&array).unwrap()).unwrap();
        assert!(array.same_bits(&clone) && array.same_bits(&restored));
        assert_eq!(ty, ValueType::of(&restored));
        assert_ne!(ty, ValueType::array(ValueType::Text));
        // Compound byte accounting is logical even when the descriptor/values are shared.
        let text = RuntimeValue::Text("a".repeat(1024));
        assert!(RuntimeValue::array(None, vec![text.clone();15]).is_ok());
        assert!(RuntimeValue::array(None, vec![text;16]).is_err());
        #[cfg(not(feature="desktop"))] {
            let stats = crate::test_alloc::measure(|| for _ in 0..200 {
                std::hint::black_box(array.clone());
                std::hint::black_box(ValueType::of(&array));
                std::hint::black_box(array.valid(8192));
            });
            assert_eq!(stats.allocations, 0, "{stats:?}");
            assert_eq!(stats.reallocations, 0);
        }
    }

    #[test]
    fn typed_empty_and_record_wire_round_trip() {
        let value:RuntimeValue=serde_json::from_str(r#"[{"record":{"label":"A","samples":[1,2],"ok":true}},{"record":{"label":"B","samples":[],"ok":false}}]"#).unwrap();
        let wire = serde_json::to_string(&value).unwrap();
        let restored: RuntimeValue = serde_json::from_str(&wire).unwrap();
        assert!(value.same_bits(&restored));
        assert!(value.same_kind(&restored));
        assert_eq!(
            value.payload(),
            json!([{"label":"A","samples":[1.,2.],"ok":true},{"label":"B","samples":[],"ok":false}])
        );
        let empty = RuntimeValue::array(ValueType::of(&value).element(), vec![]).unwrap();
        assert!(value.same_kind(&empty));
        assert!(!empty.same_kind(&RuntimeValue::array(None, vec![]).unwrap()));
        assert!(
            empty
                .same_bits(&serde_json::from_str(&serde_json::to_string(&empty).unwrap()).unwrap())
        );
        let numeric: RuntimeValue =
            serde_json::from_str(r#"{"array_type":"number","items":[1,2]}"#).unwrap();
        assert_eq!(serde_json::to_value(numeric).unwrap(), json!([1., 2.]));
    }
    #[test]
    fn structural_bounds_and_bitwise_equality() {
        let a = RuntimeValue::record(Vars::from([("x".into(), RuntimeValue::Num(0.))])).unwrap();
        let b = RuntimeValue::record(Vars::from([("x".into(), RuntimeValue::Num(-0.))])).unwrap();
        assert!(a.same_kind(&b));
        assert_eq!(a, b);
        assert!(!a.same_bits(&b));
        let a = RuntimeValue::array(None, vec![a]).unwrap();
        let b = RuntimeValue::array(None, vec![b]).unwrap();
        assert!(!a.same_bits(&b));
        let bad = RuntimeValue::record(Vars::from([("bad key".into(), RuntimeValue::Bool(true))]));
        assert!(bad.is_err());
        let row = RuntimeValue::record(Vars::from([(
            "items".into(),
            RuntimeValue::array(None, vec![RuntimeValue::Num(1.); 64]).unwrap(),
        )]))
        .unwrap();
        assert!(RuntimeValue::array(None, vec![row; 64]).is_err());
        let large = RuntimeValue::Text("a".repeat(1024));
        assert!(RuntimeValue::array(None, vec![large; 32]).is_err());
        for bad in [
            r#"[true,1]"#,
            r#"{"record":{}}"#,
            r#"{"array_type":"text","items":[true]}"#,
            r#"{"record":{"x":1e16}}"#,
            r#"{"record":{"x":1,"x":2}}"#,
        ] {
            assert!(serde_json::from_str::<RuntimeValue>(bad).is_err(), "{bad}");
        }
    }
}
