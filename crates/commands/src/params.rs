//! Command parameters and drafts. Pure: no GPUI types.
//!
//! A command declares required, typed parameters. A [`Draft`] collects them from the
//! context (a valid selection), a prompt or the caller, and never runs until complete and
//! revalidated against the current context and choice catalogues.
use crate::{Args, Command, CommandId, ContextStack, args::whole};
use guiraffe_core::widget_value::Value;
use std::collections::{BTreeMap, BTreeSet};

/// One selectable value: a stable id and the label people see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}
impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// The type of a parameter. More kinds may follow.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ParamKind {
    /// Non-blank text of at most `max_chars` characters.
    Text {
        max_chars: usize,
    },
    /// One of a fixed list.
    Choice(Vec<Choice>),
    /// One of a host-provided catalogue, looked up by key in [`Choices`] each time.
    Dynamic(String),
    /// A finite number in `min..=max`. `step` is the increment a stepper offers; a value
    /// between two steps is still accepted.
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    /// A whole number in `min..=max`.
    Integer {
        min: i64,
        max: i64,
    },
    Bool,
}

/// A required argument of a command.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub id: String,
    pub label: String,
    pub kind: ParamKind,
    /// Context key whose value fills this parameter when it is currently valid.
    /// An invalid or missing value prompts; the first choice is never picked silently.
    pub from_context: Option<String>,
}
impl Param {
    pub fn text(id: impl Into<String>, label: impl Into<String>, max_chars: usize) -> Self {
        Self::new(id, label, ParamKind::Text { max_chars })
    }
    pub fn choice(id: impl Into<String>, label: impl Into<String>, choices: Vec<Choice>) -> Self {
        Self::new(id, label, ParamKind::Choice(choices))
    }
    pub fn dynamic(
        id: impl Into<String>,
        label: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self::new(id, label, ParamKind::Dynamic(source.into()))
    }
    /// A number in `range`, stepped by `step` in a prompt.
    pub fn number(
        id: impl Into<String>,
        label: impl Into<String>,
        range: std::ops::RangeInclusive<f64>,
        step: f64,
    ) -> Self {
        let (min, max) = range.into_inner();
        Self::new(id, label, ParamKind::Number { min, max, step })
    }
    pub fn integer(
        id: impl Into<String>,
        label: impl Into<String>,
        range: std::ops::RangeInclusive<i64>,
    ) -> Self {
        let (min, max) = range.into_inner();
        Self::new(id, label, ParamKind::Integer { min, max })
    }
    pub fn bool(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label, ParamKind::Bool)
    }
    fn new(id: impl Into<String>, label: impl Into<String>, kind: ParamKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            from_context: None,
        }
    }
    /// Fill from this context key when its value is valid.
    pub fn from_context(mut self, key: impl Into<String>) -> Self {
        self.from_context = Some(key.into());
        self
    }
    pub fn choices<'a>(&'a self, catalogues: &'a Choices) -> &'a [Choice] {
        match &self.kind {
            ParamKind::Choice(choices) => choices,
            ParamKind::Dynamic(key) => catalogues.get(key),
            _ => &[],
        }
    }
    pub fn accepts(&self, value: &Value, catalogues: &Choices) -> bool {
        match (&self.kind, value) {
            (ParamKind::Text { max_chars }, Value::Str(value)) => {
                !value.trim().is_empty() && value.chars().count() <= *max_chars
            }
            (ParamKind::Choice(_) | ParamKind::Dynamic(_), Value::Str(value)) => self
                .choices(catalogues)
                .iter()
                .any(|c| c.value == value.as_ref()),
            (ParamKind::Number { min, max, .. }, Value::Num(value)) => {
                value.is_finite() && (*min..=*max).contains(value)
            }
            (ParamKind::Integer { min, max }, Value::Num(value)) => {
                whole(*value).is_some_and(|value| (*min..=*max).contains(&value))
            }
            (ParamKind::Bool, Value::Bool(_)) => true,
            _ => false,
        }
    }
    /// The value `text` (typed at a prompt, or taken from a context) stands for: a number
    /// or a yes/no where this parameter is one. `None` when it stands for neither; the
    /// result still has to be [accepted](Param::accepts).
    pub fn parse(&self, text: &str) -> Option<Value> {
        match &self.kind {
            ParamKind::Number { .. } | ParamKind::Integer { .. } => {
                text.trim().parse().ok().map(Value::Num)
            }
            ParamKind::Bool => match text.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Some(Value::Bool(true)),
                "false" | "no" | "off" => Some(Value::Bool(false)),
                _ => None,
            },
            _ => Some(text.into()),
        }
    }
    /// The JSON Schema of this parameter, for script and MCP clients.
    pub fn json_schema(&self, catalogues: &Choices) -> serde_json::Value {
        let mut schema = match &self.kind {
            ParamKind::Text { max_chars } => {
                serde_json::json!({"type": "string", "minLength": 1, "maxLength": max_chars})
            }
            ParamKind::Choice(_) | ParamKind::Dynamic(_) => {
                let values: Vec<_> = self
                    .choices(catalogues)
                    .iter()
                    .map(|c| c.value.as_str())
                    .collect();
                // A catalogue the caller does not have is not an empty one.
                if values.is_empty() {
                    serde_json::json!({"type": "string"})
                } else {
                    serde_json::json!({"type": "string", "enum": values})
                }
            }
            ParamKind::Number { min, max, .. } => {
                serde_json::json!({"type": "number", "minimum": min, "maximum": max})
            }
            ParamKind::Integer { min, max } => {
                serde_json::json!({"type": "integer", "minimum": min, "maximum": max})
            }
            ParamKind::Bool => serde_json::json!({"type": "boolean"}),
        };
        schema["description"] = self.label.as_str().into();
        schema
    }
}

/// Host-provided dynamic choice catalogues, keyed by [`ParamKind::Dynamic`] source.
/// Ids within a catalogue must be unique; a duplicate keeps the first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices(BTreeMap<String, Vec<Choice>>);
impl Choices {
    pub fn set(&mut self, key: impl Into<String>, mut choices: Vec<Choice>) {
        let mut seen = BTreeSet::new();
        choices.retain(|c| seen.insert(c.value.clone()));
        self.0.insert(key.into(), choices);
    }
    pub fn get(&self, key: &str) -> &[Choice] {
        self.0.get(key).map(Vec::as_slice).unwrap_or_default()
    }
}

/// Schema checks run when a command is registered.
pub(crate) fn validate_schema(params: &[Param]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for param in params {
        if param.id.trim().is_empty() || !ids.insert(param.id.as_str()) {
            return Err(format!("empty or duplicate parameter id {:?}", param.id));
        }
        if param.label.trim().is_empty() {
            return Err(format!("parameter {} has no label", param.id));
        }
        match &param.kind {
            ParamKind::Text { max_chars: 0 } => {
                return Err(format!(
                    "text parameter {} needs a positive limit",
                    param.id
                ));
            }
            ParamKind::Choice(choices) => {
                let mut values = BTreeSet::new();
                if choices.is_empty()
                    || choices
                        .iter()
                        .any(|c| c.value.is_empty() || !values.insert(c.value.as_str()))
                {
                    return Err(format!(
                        "parameter {} has empty or duplicate choices",
                        param.id
                    ));
                }
            }
            ParamKind::Dynamic(key) if key.trim().is_empty() => {
                return Err(format!("parameter {} has no choice source", param.id));
            }
            ParamKind::Number { min, max, step }
                if !(min.is_finite() && max.is_finite() && min <= max)
                    || !(step.is_finite() && *step > 0.0) =>
            {
                return Err(format!(
                    "number parameter {} needs a finite range and a positive step",
                    param.id
                ));
            }
            ParamKind::Integer { min, max } if min > max => {
                return Err(format!("integer parameter {} has an empty range", param.id));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Arguments being collected for one command. Values are checked as they are set, and the
/// whole draft is revalidated by [`validate`] before anything runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    command: CommandId,
    args: Args,
}
impl Draft {
    /// Start a draft, filling parameters whose context value is currently valid.
    pub fn prepare<Run>(
        command: &Command<Run>,
        contexts: &ContextStack,
        choices: &Choices,
    ) -> Self {
        let mut args = Args::new();
        for param in &command.params {
            if let Some(value) = param
                .from_context
                .as_deref()
                .and_then(|key| contexts.value(key))
                .and_then(|text| param.parse(text))
                .filter(|value| param.accepts(value, choices))
            {
                args.set(param.id.clone(), value);
            }
        }
        Self {
            command: command.id.clone(),
            args,
        }
    }
    pub fn command(&self) -> &CommandId {
        &self.command
    }
    pub fn args(&self) -> &Args {
        &self.args
    }
    /// The first parameter still missing, in declaration order.
    pub fn next<'a, Run>(&self, command: &'a Command<Run>) -> Option<&'a Param> {
        command
            .params
            .iter()
            .find(|param| self.args.get(&param.id).is_none())
    }
    /// Set one value; an unknown parameter or unacceptable value leaves the draft unchanged.
    pub fn set<Run>(
        &mut self,
        command: &Command<Run>,
        id: &str,
        value: impl Into<Value>,
        choices: &Choices,
    ) -> Result<(), String> {
        let value = value.into();
        let param = command
            .params
            .iter()
            .find(|param| param.id == id)
            .ok_or_else(|| format!("unknown parameter {id}"))?;
        if !param.accepts(&value, choices) {
            return Err(format!("invalid or unavailable value for {}", param.label));
        }
        self.args.set(id.to_owned(), value);
        Ok(())
    }
    /// Drop values that are no longer valid, so a retained prompt asks again.
    pub fn refresh<Run>(&mut self, command: &Command<Run>, choices: &Choices) {
        self.args.retain(|id, value| {
            command
                .params
                .iter()
                .find(|param| param.id == id)
                .is_some_and(|param| param.accepts(value, choices))
        });
    }
}

/// Every parameter present, valid and nothing extra. Run again at consumption time.
pub fn validate<Run>(command: &Command<Run>, args: &Args, choices: &Choices) -> Result<(), String> {
    if args.len() != command.params.len() {
        return Err("missing or extra arguments".into());
    }
    for param in &command.params {
        if !args
            .get(&param.id)
            .is_some_and(|value| param.accepts(value, choices))
        {
            return Err(format!("invalid or unavailable value for {}", param.label));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;

    fn archive() -> Command {
        Command::new(
            CommandId::parse("records.archive").expect("id"),
            "Archive",
            (),
        )
        .param(Param::dynamic("record", "Record", "records").from_context("selected"))
    }
    fn message() -> Command {
        Command::new(CommandId::parse("message").expect("id"), "Message", ())
            .param(Param::text("text", "Text", 8))
    }
    fn catalogue() -> Choices {
        let mut choices = Choices::default();
        choices.set(
            "records",
            vec![Choice::new("r1", "First"), Choice::new("r2", "Second")],
        );
        choices
    }
    fn selected(value: &str) -> ContextStack {
        let mut stack = ContextStack::default();
        stack.push(Context::parse(&format!("Records selected={value}")).expect("frame"));
        stack
    }

    #[test]
    fn selected_target_is_used_only_when_currently_valid() {
        let command = archive();
        let draft = Draft::prepare(&command, &selected("r1"), &catalogue());
        assert_eq!(draft.args().str("record"), Ok("r1"));
        assert!(draft.next(&command).is_none());
        let draft = Draft::prepare(&command, &selected("deleted"), &catalogue());
        assert_eq!(draft.next(&command).map(|p| p.id.as_str()), Some("record"));
    }

    #[test]
    fn parameters_are_validated_when_set_and_before_running() {
        let command = archive();
        let mut choices = catalogue();
        let mut draft = Draft::prepare(&command, &ContextStack::default(), &choices);
        assert!(draft.set(&command, "record", "unknown", &choices).is_err());
        draft
            .set(&command, "record", "r1", &choices)
            .expect("valid");
        assert!(validate(&command, draft.args(), &choices).is_ok());
        choices.set("records", vec![Choice::new("r2", "Second")]);
        assert!(validate(&command, draft.args(), &choices).is_err());
        draft.refresh(&command, &choices);
        assert!(draft.next(&command).is_some());
    }

    #[test]
    fn unicode_text_limits_and_unknown_parameters_are_checked() {
        let command = message();
        let choices = Choices::default();
        let mut draft = Draft::prepare(&command, &ContextStack::default(), &choices);
        assert!(draft.set(&command, "text", "   ", &choices).is_err());
        assert!(draft.set(&command, "text", "123456789", &choices).is_err());
        assert!(draft.set(&command, "other", "ok", &choices).is_err());
        draft
            .set(&command, "text", "日本語✓", &choices)
            .expect("fits");
        assert!(validate(&command, draft.args(), &choices).is_ok());
        assert!(validate(&command, &Args::new(), &choices).is_err());
    }

    #[test]
    fn typed_parameters_check_type_and_range() {
        let none = Choices::default();
        let gain = Param::number("gain", "Gain", -60.0..=6.0, 0.5);
        assert!(gain.accepts(&Value::Num(-3.25), &none), "between two steps");
        assert!(!gain.accepts(&Value::Num(7.0), &none));
        assert!(!gain.accepts(&Value::Num(f64::NAN), &none));
        assert!(
            !gain.accepts(&"3".into(), &none),
            "a string is not a number"
        );
        assert_eq!(gain.parse(" -3.5 "), Some(Value::Num(-3.5)));
        assert_eq!(gain.parse("loud"), None);
        let bars = Param::integer("bars", "Bars", 1..=64);
        assert!(bars.accepts(&Value::Num(64.0), &none));
        assert!(!bars.accepts(&Value::Num(1.5), &none));
        assert!(!bars.accepts(&Value::Num(0.0), &none));
        let mute = Param::bool("mute", "Mute");
        assert_eq!(mute.parse("Yes"), Some(Value::Bool(true)));
        assert!(!mute.accepts(&Value::Num(1.0), &none));
        assert_eq!(
            bars.json_schema(&none),
            serde_json::json!({
                "type": "integer", "minimum": 1, "maximum": 64, "description": "Bars"
            })
        );
    }

    #[test]
    fn invalid_schemas_are_rejected_at_registration() {
        let id = || CommandId::parse("a").expect("id");
        for param in [
            Param::text("t", "T", 0),
            Param::choice("c", "C", vec![]),
            Param::choice("c", "C", vec![Choice::new("x", "X"), Choice::new("x", "Y")]),
            Param::dynamic("d", "D", " "),
            Param::text("", "T", 3),
            Param::number("n", "N", 1.0..=0.0, 0.1),
            Param::number("n", "N", 0.0..=f64::INFINITY, 0.1),
            Param::number("n", "N", 0.0..=1.0, 0.0),
            Param::integer("i", "I", std::ops::RangeInclusive::new(2, 1)),
        ] {
            assert!(Command::new(id(), "A", ()).param(param).validate().is_err());
        }
        let twice = Command::new(id(), "A", ())
            .param(Param::text("t", "T", 3))
            .param(Param::text("t", "U", 3));
        assert!(twice.validate().is_err());
    }
}
