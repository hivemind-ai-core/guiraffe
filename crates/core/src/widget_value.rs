//! View data values: cheap to clone (shared strings and lists), compared for change detection.

use std::sync::Arc;

use guiraffe_gpui::SharedString;

#[derive(Debug, Clone, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(SharedString),
    List(Arc<[Value]>),
    /// Persistent list storage used after a splice (shares unaffected tree nodes).
    Sequence(imbl::Vector<Value>),
    /// Record fields for item-relative bindings.
    Record(Arc<std::collections::BTreeMap<SharedString, Value>>),
}

/// Equality tuned for change detection: numbers compare by bit pattern (so NaN == NaN and a
/// NaN patch is a no-op), and lists short-circuit on pointer identity before comparing items.
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits() || (a == b),
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a), Value::List(b)) => Arc::ptr_eq(a, b) || a[..] == b[..],
            (Value::Sequence(a), Value::Sequence(b)) => a.ptr_eq(b) || a == b,
            (Value::Record(a), Value::Record(b)) => Arc::ptr_eq(a, b) || a == b,
            (a, b) if a.list_len().is_some() && a.list_len() == b.list_len() => {
                (0..a.list_len().unwrap_or(0)).all(|i| a.list_get(i) == b.list_get(i))
            }
            _ => false,
        }
    }
}

impl Value {
    /// Convert document values back to JSON, preserving safely representable integers.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(value) => (*value).into(),
            Self::Num(value)
                if (0.0..(1_u64 << 53) as f64).contains(value) && value.fract() == 0.0 =>
            {
                (*value as u64).into()
            }
            Self::Num(value)
                if (-(1_i64 << 53) as f64..0.0).contains(value) && value.fract() == 0.0 =>
            {
                (*value as i64).into()
            }
            Self::Num(value) => (*value).into(),
            Self::Str(value) => value.as_ref().into(),
            Self::Record(value) => serde_json::Value::Object(
                value
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_json()))
                    .collect(),
            ),
            Self::List(values) => {
                serde_json::Value::Array(values.iter().map(Self::to_json).collect())
            }
            Self::Sequence(values) => {
                serde_json::Value::Array(values.iter().map(Self::to_json).collect())
            }
        }
    }

    /// Any serializable state, for a type with no [`ToValue`] of its own.
    pub fn from_serialize<T: serde::Serialize + ?Sized>(value: &T) -> Result<Self, String> {
        let json = serde_json::to_value(value).map_err(|error| error.to_string())?;
        Self::item_from_json(&json).map_err(Into::into)
    }

    /// A deserializable type, for one with no [`FromValue`] of its own.
    pub fn deserialize<T: serde::de::DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_value(self.to_json()).map_err(|error| error.to_string())
    }

    /// One field of a record.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Record(fields) => fields.get(name),
            _ => None,
        }
    }

    /// A record of these fields.
    pub fn record<K: Into<SharedString>>(fields: impl IntoIterator<Item = (K, Value)>) -> Self {
        Self::Record(Arc::new(
            fields
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect(),
        ))
    }

    pub fn list_len(&self) -> Option<usize> {
        match self {
            Self::List(v) => Some(v.len()),
            Self::Sequence(v) => Some(v.len()),
            _ => None,
        }
    }
    pub fn list_get(&self, index: usize) -> Option<&Value> {
        match self {
            Self::List(v) => v.get(index),
            Self::Sequence(v) => v.get(index),
            _ => None,
        }
    }
    pub fn field(&self, path: &[SharedString]) -> &Value {
        static NULL: Value = Value::Null;
        path.iter()
            .try_fold(self, |value, key| match value {
                Self::Record(fields) => fields.get(key),
                _ => None,
            })
            .unwrap_or(&NULL)
    }
    /// Copy only record fields along the compiled path; a missing final field may be inserted.
    /// Invalid intermediate shapes are rejected without mutation.
    pub fn with_field(&self, path: &[SharedString], value: Value) -> Option<Self> {
        let Some((head, tail)) = path.split_first() else {
            return Some(value);
        };
        let Self::Record(fields) = self else {
            return None;
        };
        let child = if tail.is_empty() {
            value
        } else {
            fields.get(head)?.with_field(tail, value)?
        };
        if fields.get(head) == Some(&child) {
            return Some(self.clone());
        }
        let mut fields = fields.as_ref().clone();
        fields.insert(head.clone(), child);
        Some(Self::Record(Arc::new(fields)))
    }
    pub fn persistent(self) -> Self {
        match self {
            Self::List(values) => Self::Sequence(values.iter().cloned().collect()),
            value => value,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_ref()),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    /// Text rendering of scalars (integral numbers without a trailing `.0`).
    pub fn display(&self) -> SharedString {
        match self {
            Value::Null => SharedString::default(),
            Value::Bool(b) => b.to_string().into(),
            Value::Num(n) if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 => {
                format!("{}", *n as i64).into()
            }
            // Like JavaScript: exponent form for huge/tiny magnitudes, never 300 digits.
            Value::Num(n) if n.is_finite() && *n != 0.0 && (n.abs() >= 1e21 || n.abs() < 1e-6) => {
                format!("{n:e}").into()
            }
            Value::Num(n) => n.to_string().into(),
            Value::Str(s) => s.clone(),
            Value::List(l) => format!("[{} items]", l.len()).into(),
            Value::Sequence(l) => format!("[{} items]", l.len()).into(),
            Value::Record(_) => "[record]".into(),
        }
    }
    /// Records are accepted inside list items, while direct object-valued props remain errors.
    pub fn item_from_json(v: &serde_json::Value) -> Result<Self, &'static str> {
        if let serde_json::Value::Object(fields) = v {
            Ok(Self::Record(Arc::new(
                fields
                    .iter()
                    .map(|(key, value)| Ok((key.clone().into(), Self::item_from_json(value)?)))
                    .collect::<Result<_, &'static str>>()?,
            )))
        } else {
            Self::try_from_json(v)
        }
    }
    /// Convert JSON; objects are not values (`Err` lets the compiler report them).
    pub fn try_from_json(v: &serde_json::Value) -> Result<Value, &'static str> {
        Ok(match v {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Num(n.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(s) => Value::Str(s.clone().into()),
            serde_json::Value::Array(a) => Value::List(
                a.iter()
                    .map(Value::item_from_json)
                    .collect::<Result<Vec<_>, _>>()?
                    .into(),
            ),
            serde_json::Value::Object(_) => return Err("objects are not supported as prop values"),
        })
    }
}

/// A Rust value as a [`Value`]: what a store, a command or a stateful component shows on the
/// action bus.
pub trait ToValue {
    fn to_value(&self) -> Value;
}

/// A Rust value read from a [`Value`], or `None` when it is of another kind or out of range.
pub trait FromValue: Sized {
    fn from_value(value: &Value) -> Option<Self>;
}

impl ToValue for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }
}
impl FromValue for Value {
    fn from_value(value: &Value) -> Option<Self> {
        Some(value.clone())
    }
}

impl ToValue for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
}
impl FromValue for bool {
    fn from_value(value: &Value) -> Option<Self> {
        value.as_bool()
    }
}

macro_rules! integer_values {
    ($($t:ty),*) => {$(
        impl ToValue for $t {
            fn to_value(&self) -> Value {
                Value::Num(*self as f64)
            }
        }
        impl FromValue for $t {
            /// Only whole numbers the type and an `f64` both hold exactly.
            fn from_value(value: &Value) -> Option<Self> {
                let number = value.as_f64()?;
                (number.fract() == 0.0 && number.abs() <= crate::protocol::MAX_BUS_ID as f64)
                    .then_some(number as i64)
                    .and_then(|number| number.try_into().ok())
            }
        }
    )*};
}
integer_values!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl ToValue for f64 {
    fn to_value(&self) -> Value {
        Value::Num(*self)
    }
}
impl FromValue for f64 {
    fn from_value(value: &Value) -> Option<Self> {
        value.as_f64()
    }
}
impl ToValue for f32 {
    fn to_value(&self) -> Value {
        Value::Num(f64::from(*self))
    }
}
impl FromValue for f32 {
    /// The nearest `f32`: a script writes `0.1`, which no `f32` holds exactly.
    fn from_value(value: &Value) -> Option<Self> {
        let number = value.as_f64()?;
        let nearest = number as f32;
        (nearest.is_finite() || !number.is_finite()).then_some(nearest)
    }
}

impl ToValue for SharedString {
    fn to_value(&self) -> Value {
        Value::Str(self.clone())
    }
}
impl FromValue for SharedString {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Str(text) => Some(text.clone()),
            _ => None,
        }
    }
}
impl ToValue for String {
    fn to_value(&self) -> Value {
        self.as_str().into()
    }
}
impl FromValue for String {
    fn from_value(value: &Value) -> Option<Self> {
        value.as_str().map(Into::into)
    }
}

/// `None` is null.
impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToValue::to_value)
    }
}
impl<T: FromValue> FromValue for Option<T> {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Null => Some(None),
            value => T::from_value(value).map(Some),
        }
    }
}

impl<T: ToValue> ToValue for Vec<T> {
    fn to_value(&self) -> Value {
        Value::List(self.iter().map(ToValue::to_value).collect())
    }
}
impl<T: FromValue> FromValue for Vec<T> {
    fn from_value(value: &Value) -> Option<Self> {
        (0..value.list_len()?)
            .map(|index| value.list_get(index).and_then(T::from_value))
            .collect()
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(SharedString::from(s.to_owned()))
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s.into())
    }
}
impl From<SharedString> for Value {
    fn from(s: SharedString) -> Self {
        Value::Str(s)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Num(n)
    }
}
impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Num(n as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_round_trip_and_refuse_what_they_cannot_hold() {
        fn round<T: ToValue + FromValue + PartialEq + std::fmt::Debug>(value: T) {
            assert_eq!(T::from_value(&value.to_value()), Some(value));
        }
        round(-3_i8);
        round(crate::protocol::MAX_BUS_ID);
        round(0.1_f32);
        round(Some("a".to_owned()));
        round(None::<bool>);
        round(vec![1_u32, 2]);
        assert_eq!(f32::from_value(&Value::Num(0.1)), Some(0.1));
        assert_eq!(f32::from_value(&Value::Num(1e300)), None);
        assert_eq!(u8::from_value(&Value::Num(256.0)), None);
        assert_eq!(u32::from_value(&Value::Num(-1.0)), None);
        assert_eq!(i32::from_value(&Value::Num(1.5)), None);
        assert_eq!(u64::from_value(&Value::Num(1e19)), None);
        assert_eq!(i64::from_value(&Value::Num(f64::NAN)), None);
        assert_eq!(Vec::<bool>::from_value(&Value::Bool(true)), None);
    }

    #[test]
    fn serde_types_convert_both_ways() {
        let value = Value::from_serialize(&[(1, "a")]).unwrap_or_default();
        assert_eq!(
            value.deserialize::<Vec<(i32, String)>>(),
            Ok(vec![(1, "a".into())])
        );
        assert!(value.deserialize::<bool>().is_err());
    }

    #[test]
    fn nan_and_shared_lists_compare_equal() {
        assert_eq!(
            Value::Num(f64::NAN),
            Value::Num(f64::NAN),
            "NaN patch is a no-op"
        );
        let l: Arc<[Value]> = vec![Value::from(1i64)].into();
        assert_eq!(Value::List(l.clone()), Value::List(l));
        assert_ne!(Value::Num(1.0), Value::Str("1".into()));
        assert_eq!(
            Value::Num(0.0),
            Value::Num(-0.0),
            "0 == -0 for display purposes"
        );
    }

    #[test]
    fn json_objects_are_rejected_and_big_numbers_display_safely() {
        assert!(Value::try_from_json(&serde_json::json!({"a": 1})).is_err());
        assert!(Value::try_from_json(&serde_json::json!([1, {"a": 1}])).is_ok());
        assert_eq!(Value::Num(1e300).display().as_ref(), "1e300");
        assert_eq!(Value::Num(42.0).display().as_ref(), "42");
        assert_eq!(Value::Num(f64::NAN).display().as_ref(), "NaN");
    }
}
