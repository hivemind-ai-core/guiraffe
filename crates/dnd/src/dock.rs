//! In-window docking with managed gestures over a versioned layout model.
//!
//! A screen document can supply plain-text `panels` or a serialized `layout`. A
//! `persist-key` connects it to the host's layout store, and `layout-change`
//! emits the same snapshot shape accepted by `layout`. Rust hosts can register
//! their own panel factories for layouts containing application-specific panels.

mod managed;
mod multi_window;
pub use managed::DockDragOverlay;
pub use multi_window::{DockAction, DockControl, DockablePanel};

use guiraffe_gpui::{App, Entity, SharedString, Subscription, Window};
use guiraffe_layout::LayoutStore;

#[cfg_attr(test, allow(clippy::unwrap_used))]
mod engine;
#[cfg_attr(test, allow(clippy::unwrap_used))]
pub(crate) mod skin;

/// The behavior half of the panel traits, which every panel implements
/// alongside [`Panel`]. Exported under this name because `Panel` in this
/// module is the presentation half that extends it.
pub use engine::Panel as BasePanel;
/// The object-safe counterpart of [`BasePanel`], for the same reason.
pub use engine::PanelView as BasePanelView;
/// Everything [`engine`] exports, so an application can write a skin or read a container's
/// state. Kept in step with the engine's own list by
/// `every_engine_export_is_reachable_from_here`.
///
/// Two names are handled elsewhere and one is deliberately absent:
/// the engine's `Panel` and `PanelView` arrive as [`BasePanel`] and [`BasePanelView`]
/// because this module's `Panel`/`PanelView` are the presentation halves that
/// extend them, and the engine's `Dock` — a plain state struct holding one dock's
/// open, collapsible, size and resizing flags — is not re-exported at all,
/// because the name meant a panel container in every released version of this
/// crate and handing it back with a different meaning is worse than dropping
/// it. A skin reads a dock through [`DockContext`].
pub use engine::{
    AnyDrag, DockArea, DockAreaRenderer, DockAreaState, DockContext, DockEvent, DockLayout,
    DockPlacement, DockSizing, DockState, DragPanel, DropIndicator, DropPlaceholderBounds,
    DropTarget, EditResult, InsertTarget, NodeId, PaneNode, PaneRef, PaneTree, PanelBuildContext,
    PanelBuilder, PanelEvent, PanelId, PanelInfo, PanelRegistry, PanelSource, PanelState, RootKind,
    TabGroup, TabGroupConstraints, TabGroupContext, TabGroupEvent, TabGroupRenderer,
    register_panel,
};
pub use skin::*;

/// Construct a dock and its managed pointer-gesture overlay.
///
/// Mount the overlay beside the cached dock host in the same window.
pub fn new_dock(
    id: impl Into<SharedString>,
    version: usize,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<DockArea>, Entity<DockDragOverlay>) {
    init(cx);
    managed::new(id.into(), version, window, cx)
}

/// Construct a dock that drags through the platform instead of the managed overlay, with its
/// [`DockSkin`].
pub fn new_native_dock(
    id: impl Into<SharedString>,
    version: usize,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<DockArea>, std::rc::Rc<DockSkin>) {
    init(cx);
    DockSkin::dock_area(id, Some(version), window, cx)
}

fn init(cx: &mut App) {
    skin::init(cx);
    if !cx.has_global::<guiraffe_core::GuiraffeTheme>() {
        guiraffe_components::kit::init(cx);
    }
    if !cx.has_global::<LayoutStore>() {
        cx.set_global(LayoutStore::in_memory());
    }
}

/// Store a snapshot under an application-owned layout key.
pub fn save(
    store: &LayoutStore,
    key: &str,
    state: &DockAreaState,
) -> Result<(), serde_json::Error> {
    store.persist().save(key, &serde_json::to_string(state)?);
    Ok(())
}

/// Read a compatible snapshot. An older version leaves the caller's default
/// layout in place. A malformed snapshot is returned as an error.
pub fn load(
    store: &LayoutStore,
    key: &str,
    version: usize,
) -> Result<Option<DockAreaState>, serde_json::Error> {
    let Some(json) = store.persist().load(key) else {
        return Ok(None);
    };
    let state: DockAreaState = serde_json::from_str(&json)?;
    Ok((state.version == Some(version)).then_some(state))
}

/// Persist layout changes while the returned subscription is held.
pub fn persist_changes(
    area: &Entity<DockArea>,
    key: String,
    on_error: impl Fn(serde_json::Error, &mut App) + 'static,
    cx: &mut App,
) -> Subscription {
    cx.subscribe(area, move |area, event: &DockEvent, cx| {
        if matches!(event, DockEvent::LayoutChanged)
            && let Some(store) = cx.try_global::<LayoutStore>()
            && let Err(error) = save(store, &key, &area.read(cx).dump(cx))
        {
            on_error(error, cx);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name `crate::dock::engine` exports has to be reachable from
    /// `guiraffe_dnd::dock`, or an application cannot write its own skin
    /// .
    ///
    /// This reads both export lists rather than naming them, because the way
    /// this went wrong was checking the list against a description of the engine
    /// instead of against the engine itself: a hand-written list cannot notice a
    /// name the engine gained after it was written; two names were missing when
    /// this was added.
    ///
    /// The parse is deliberately crude — it takes the braces of each
    /// `pub use ...::{..}` and the tail of each single-name `pub use a::b;` —
    /// so a reformat of either file could trip it. That failure says "look at
    /// the two lists", which is the right thing to do anyway.
    fn exported_names(source: &str, prefix: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find(prefix) {
            rest = &rest[at + prefix.len()..];
            let Some(end) = rest.find(';') else { break };
            let (item, tail) = rest.split_at(end);
            rest = tail;
            let item = item.trim();
            let list = match (item.find('{'), item.rfind('}')) {
                (Some(open), Some(close)) if open < close => &item[open + 1..close],
                // `pub use a::b;` — the name is the last path segment.
                _ => item.rsplit("::").next().unwrap_or(""),
            };
            names.extend(
                list.split(',')
                    .map(|name| name.split(" as ").next().unwrap_or("").trim().to_string())
                    .filter(|name| !name.is_empty()),
            );
        }
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn every_engine_export_is_reachable_from_here() {
        let base = include_str!("dock/engine/mod.rs");
        let skin = include_str!("dock.rs");

        let exported = exported_names(base, "pub use ");
        assert!(
            exported.len() > 30,
            "the parse found only {} names in the engine module, so it is \
             reading the wrong thing rather than reporting the truth",
            exported.len()
        );

        let reachable = exported_names(skin, "pub use engine::");
        // `Panel` and `PanelView` are re-exported under other names because
        // this module's own `Panel`/`PanelView` extend them; `Dock` is a
        // documented omission. See the doc on the re-export block.
        let renamed = ["Panel", "PanelView"];
        let omitted = ["Dock"];

        let missing: Vec<&String> = exported
            .iter()
            .filter(|name| {
                !reachable.contains(name)
                    && !renamed.contains(&name.as_str())
                    && !omitted.contains(&name.as_str())
            })
            .collect();

        assert!(
            missing.is_empty(),
            "crate::dock::engine exports these, and guiraffe_dnd::dock does not \
             re-export them: {missing:?}. Add them to the list, or add the \
             name to `omitted` with the reason on the re-export block."
        );
    }

    #[test]
    fn layout_store_round_trip_and_version_check() -> Result<(), serde_json::Error> {
        let store = LayoutStore::in_memory();
        let state = DockAreaState {
            version: Some(2),
            center: PanelState::new("editor"),
            ..Default::default()
        };
        assert_eq!(load(&store, "ide", 2)?, None);
        save(&store, "ide", &state)?;
        assert_eq!(load(&store, "ide", 1)?, None);
        assert_eq!(load(&store, "ide", 2)?, Some(state));
        store.persist().save("ide", "{");
        assert!(load(&store, "ide", 2).is_err());
        Ok(())
    }
}

pub(crate) mod document;
