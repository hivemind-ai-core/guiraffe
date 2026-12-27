//! The dope sheet's configurable input: which modifier starts which pointer gesture, and
//! which key runs which command. Pure data, so hosts can rebind or switch off single keys.

use guiraffe_geometry::{Modifier, select::SelectModifiers};
use guiraffe_gpui::{Modifiers, SharedString};

/// Which modifier changes the selection and which starts which pointer gesture on a key
/// or segment. A gesture is `None` when off. When two drag gestures share a modifier, the
/// earlier field wins: duplicate, then value, then bend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DopeModifiers {
    /// Click and box selection: toggle (Cmd or Ctrl by default) flips a key and makes a box
    /// add; range (Shift) selects every key in the time range from the anchor key (the
    /// last plain or toggle click) to the clicked key on the rows between them; both add
    /// that range. Box add (Shift) adds the box to the selection.
    pub select: SelectModifiers,
    /// Drag the selected keys and drop copies, leaving the originals. Off by default.
    pub duplicate_drag: Option<Modifier>,
    /// Drag a value key vertically to change its value (Alt by default).
    pub value_drag: Option<Modifier>,
    /// Drag inside a value segment to bend it (Control or Platform by default).
    pub bend_drag: Option<Modifier>,
}

impl Default for DopeModifiers {
    fn default() -> Self {
        Self {
            select: SelectModifiers::default(),
            duplicate_drag: None,
            value_drag: Some(Modifier::Alt),
            bend_drag: Some(Modifier::Command),
        }
    }
}

/// A built-in keyboard command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DopeCommand {
    /// Remove the selected keys.
    Delete,
    /// Move the selected keys a frame (a tick in musical time) earlier.
    NudgeBack,
    NudgeForward,
    /// Move the selected keys a bar (musical time) or a second earlier.
    NudgeBackLarge,
    NudgeForwardLarge,
    SelectAll,
    /// Copy the selected keys a frame later.
    Duplicate,
    CursorUp,
    CursorDown,
    /// Step the playhead a frame.
    StepBack,
    StepForward,
    /// Select the key before or after the playhead on the cursor row, and seek to it.
    PreviousKey,
    NextKey,
    /// Insert a key at the playhead on the cursor row (a toggle row toggles there).
    InsertAtPlayhead,
    /// Cycle the interpolation of the selected keys' segments.
    CycleInterp,
    /// Copy the selected keys to the sheet's clipboard.
    Copy,
    /// Paste the clipboard at the playhead (see [`super::DopeSheet::paste`]).
    Paste,
}

/// A key with exact modifiers. `command` matches Control or Platform, so one chord serves
/// every OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChord {
    pub key: SharedString,
    pub shift: bool,
    pub alt: bool,
    pub command: bool,
}

impl KeyChord {
    /// Parse `"shift-left"`, `"ctrl-a"`, `"cmd-c"`, `"alt-]"`: modifiers (`shift`, `alt`,
    /// `ctrl`, `cmd`, `secondary`, joined by `-`) then a GPUI key name. `None` for an
    /// unknown modifier or a missing key.
    pub fn parse(chord: &str) -> Option<Self> {
        let (mods, key) = match chord.rsplit_once('-') {
            // "-" alone, or a chord ending in "--", names the minus key.
            Some((mods, "")) if mods.is_empty() || mods.ends_with('-') => {
                (mods.trim_end_matches('-'), "-")
            }
            Some((mods, key)) => (mods, key),
            None => ("", chord),
        };
        if key.is_empty() {
            return None;
        }
        let mut out = Self {
            key: key.to_lowercase().into(),
            shift: false,
            alt: false,
            command: false,
        };
        for m in mods.split('-').filter(|m| !m.is_empty()) {
            match m {
                "shift" => out.shift = true,
                "alt" | "option" => out.alt = true,
                "ctrl" | "control" | "cmd" | "super" | "secondary" | "platform" => {
                    out.command = true
                }
                _ => return None,
            }
        }
        Some(out)
    }

    pub fn matches(&self, key: &str, m: &Modifiers) -> bool {
        self.key.as_ref() == key
            && self.shift == m.shift
            && self.alt == m.alt
            && self.command == (m.control || m.platform)
    }
}

/// Keys to commands. [`DopeKeyMap::default`] is the built-in map; [`DopeKeyMap::unbind`]
/// switches single keys off so the host's handlers receive them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DopeKeyMap {
    bindings: Vec<(KeyChord, DopeCommand)>,
}

impl Default for DopeKeyMap {
    /// Delete/Backspace remove; Left/Right nudge a frame, Shift+Left/Right a bar (or a
    /// second); Up/Down move the row cursor; `,`/`.` step the playhead; `[`/`]` select the
    /// previous or next key; K or Enter insert at the playhead; I cycles interpolation;
    /// Ctrl/Cmd+A select all, +D duplicate, +C copy, +V paste.
    fn default() -> Self {
        use DopeCommand::*;
        let mut map = Self::empty();
        for (chord, command) in [
            ("delete", Delete),
            ("backspace", Delete),
            ("left", NudgeBack),
            ("right", NudgeForward),
            ("shift-left", NudgeBackLarge),
            ("shift-right", NudgeForwardLarge),
            ("cmd-a", SelectAll),
            ("cmd-d", Duplicate),
            ("up", CursorUp),
            ("down", CursorDown),
            (",", StepBack),
            (".", StepForward),
            ("[", PreviousKey),
            ("]", NextKey),
            ("k", InsertAtPlayhead),
            ("enter", InsertAtPlayhead),
            ("i", CycleInterp),
            ("cmd-c", Copy),
            ("cmd-v", Paste),
        ] {
            map.bind(chord, command);
        }
        map
    }
}

impl DopeKeyMap {
    /// No bindings: the sheet handles no keys.
    pub fn empty() -> Self {
        Self {
            bindings: Vec::new(),
        }
    }

    /// Bind `chord` (see [`KeyChord::parse`]) to `command`, replacing its old binding.
    /// Returns false for a chord that doesn't parse.
    pub fn bind(&mut self, chord: &str, command: DopeCommand) -> bool {
        let Some(chord) = KeyChord::parse(chord) else {
            debug_assert!(false, "unparsable key chord");
            return false;
        };
        self.bindings.retain(|(c, _)| *c != chord);
        self.bindings.push((chord, command));
        true
    }

    /// Remove `chord`'s binding. Returns whether it had one.
    pub fn unbind(&mut self, chord: &str) -> bool {
        let Some(chord) = KeyChord::parse(chord) else {
            return false;
        };
        let before = self.bindings.len();
        self.bindings.retain(|(c, _)| *c != chord);
        self.bindings.len() != before
    }

    /// Remove every binding to `command`.
    pub fn unbind_command(&mut self, command: DopeCommand) {
        self.bindings.retain(|(_, c)| *c != command);
    }

    /// The command for a key press, if bound.
    pub fn command(&self, key: &str, modifiers: &Modifiers) -> Option<DopeCommand> {
        self.bindings
            .iter()
            .find(|(c, _)| c.matches(key, modifiers))
            .map(|(_, command)| *command)
    }

    pub fn bindings(&self) -> impl Iterator<Item = (&KeyChord, DopeCommand)> {
        self.bindings.iter().map(|(c, command)| (c, *command))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_core::ModifiersExt;

    /// Whether `modifier` is set and held.
    fn held(modifier: Option<Modifier>, modifiers: &Modifiers) -> bool {
        modifier.is_some_and(|m| m.held(&modifiers.to_modifiers()))
    }

    fn mods(shift: bool, alt: bool, control: bool, platform: bool) -> Modifiers {
        Modifiers {
            shift,
            alt,
            control,
            platform,
            ..Default::default()
        }
    }

    #[test]
    fn chords_parse_modifiers_and_the_minus_key() {
        let c = KeyChord::parse("shift-left").expect("parses");
        assert!(c.shift && !c.alt && !c.command && c.key == "left");
        assert!(KeyChord::parse("ctrl-a").is_some_and(|c| c.command));
        assert!(
            KeyChord::parse("Cmd-A").is_none(),
            "modifiers are lower case"
        );
        assert!(KeyChord::parse("cmd-A").is_some_and(|c| c.key == "a"));
        assert!(KeyChord::parse("-").is_some_and(|c| c.key == "-"));
        assert!(KeyChord::parse("alt--").is_some_and(|c| c.alt && c.key == "-"));
        assert!(KeyChord::parse("hyper-a").is_none());
        assert!(KeyChord::parse("").is_none());
    }

    #[test]
    fn modifiers_match_exactly_and_command_is_either_key() {
        let map = DopeKeyMap::default();
        let none = Modifiers::default();
        assert_eq!(map.command("left", &none), Some(DopeCommand::NudgeBack));
        assert_eq!(
            map.command("left", &mods(true, false, false, false)),
            Some(DopeCommand::NudgeBackLarge)
        );
        assert_eq!(map.command("left", &mods(false, true, false, false)), None);
        for command in [
            mods(false, false, true, false),
            mods(false, false, false, true),
        ] {
            assert_eq!(map.command("a", &command), Some(DopeCommand::SelectAll));
        }
        assert_eq!(map.command("a", &none), None);
    }

    #[test]
    fn rebinding_replaces_and_unbinding_frees_a_key() {
        let mut map = DopeKeyMap::default();
        let none = Modifiers::default();
        assert!(map.bind("i", DopeCommand::InsertAtPlayhead));
        assert_eq!(map.command("i", &none), Some(DopeCommand::InsertAtPlayhead));
        assert_eq!(map.bindings().filter(|(c, _)| c.key == "i").count(), 1);
        assert!(map.unbind("k"));
        assert!(!map.unbind("k"));
        assert_eq!(map.command("k", &none), None);
        map.unbind_command(DopeCommand::Delete);
        assert_eq!(map.command("delete", &none), None);
        assert_eq!(map.command("backspace", &none), None);
        assert_eq!(DopeKeyMap::empty().command("left", &none), None);
    }

    #[test]
    fn gesture_modifiers_resolve_and_off_never_holds() {
        let alt = mods(false, true, false, false);
        assert!(held(Some(Modifier::Alt), &alt));
        assert!(!held(None, &alt));
        assert!(held(
            Some(Modifier::Command),
            &mods(false, false, false, true)
        ));
        let d = DopeModifiers::default();
        assert_eq!(d.duplicate_drag, None);
        assert_eq!(d.value_drag, Some(Modifier::Alt));
        assert_eq!(
            d.select
                .click_mode(&mods(true, false, false, false).to_modifiers()),
            guiraffe_geometry::select::SelectMode::Range
        );
    }
}
