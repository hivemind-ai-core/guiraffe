//! Typed command arguments. Pure: values are the action bus's own [`Value`]s, so an argument
//! is the same data from a prompt, a script or an MCP client.
use crate::Error;
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::SharedString;
use std::collections::BTreeMap;

/// The arguments of one command run, by parameter id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Args(BTreeMap<SharedString, Value>);

impl Args {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, id: impl Into<SharedString>, value: impl Into<Value>) {
        self.0.insert(id.into(), value.into());
    }
    pub fn remove(&mut self, id: &str) -> Option<Value> {
        self.0.remove(id)
    }
    pub fn get(&self, id: &str) -> Option<&Value> {
        self.0.get(id)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The arguments in id order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(id, value)| (id.as_ref(), value))
    }
    /// As a record, or null without any.
    pub(crate) fn to_value(&self) -> Value {
        if self.is_empty() {
            return Value::Null;
        }
        Value::record(self.0.iter().map(|(id, value)| (id.clone(), value.clone())))
    }
    /// The inverse of [`Args::to_value`].
    pub(crate) fn from_value(value: &Value) -> Self {
        match value {
            Value::Record(fields) => Self(BTreeMap::clone(fields)),
            _ => Self::new(),
        }
    }
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&str, &Value) -> bool) {
        self.0.retain(|id, value| keep(id, value));
    }

    fn expect<'a, T>(
        &'a self,
        id: &str,
        expected: &str,
        get: impl FnOnce(&'a Value) -> Option<T>,
    ) -> Result<T, Error> {
        self.get(id)
            .and_then(get)
            .ok_or_else(|| Error::InvalidArguments(format!("`{id}` must be {expected}")))
    }
    pub fn str(&self, id: &str) -> Result<&str, Error> {
        self.expect(id, "a string", Value::as_str)
    }
    pub fn number(&self, id: &str) -> Result<f64, Error> {
        self.expect(id, "a number", Value::as_f64)
    }
    pub fn integer(&self, id: &str) -> Result<i64, Error> {
        self.expect(id, "a whole number", |value| value.as_f64().and_then(whole))
    }
    pub fn bool(&self, id: &str) -> Result<bool, Error> {
        self.expect(id, "true or false", Value::as_bool)
    }

    /// From a JSON object, as a script or an MCP client sends them.
    pub fn from_json(json: &serde_json::Value) -> Result<Self, Error> {
        let object = json
            .as_object()
            .ok_or_else(|| Error::InvalidArguments("expected an object".into()))?;
        object
            .iter()
            .map(|(id, value)| {
                Value::item_from_json(value)
                    .map(|value| (SharedString::from(id.clone()), value))
                    .map_err(|reason| Error::InvalidArguments(format!("`{id}`: {reason}")))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }
    pub fn to_json(&self) -> serde_json::Value {
        self.iter()
            .map(|(id, value)| (id.to_owned(), value.to_json()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

/// `value` as an integer, when it is one an `f64` holds exactly.
pub(crate) fn whole(value: f64) -> Option<i64> {
    (value.fract() == 0.0 && value.abs() <= guiraffe_core::protocol::MAX_BUS_ID as f64)
        .then_some(value as i64)
}

impl<K: Into<SharedString>, V: Into<Value>> FromIterator<(K, V)> for Args {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(id, value)| (id.into(), value.into()))
                .collect(),
        )
    }
}
