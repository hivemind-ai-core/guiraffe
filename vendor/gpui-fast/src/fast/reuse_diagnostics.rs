// Modified by Longbridge for gpui-fast.
//! Why retained views were built again instead of drawn from last frame.
//!
//! A window drawing with view retention reuses a view whose record says
//! nothing it depends on changed, or splices it: draws it from last frame
//! around the nested views that changed (see [`crate::fast::splice`]). When
//! neither happens, the view is rendered again. This module reports why, for
//! the frames it is armed for: the first predicate that ruled reuse or
//! splicing out, and the view it ruled out.
//!
//! Disarmed, it costs one branch on the paths that build a retained view,
//! none on the paths that reuse one. Arm it with
//! [`Window::capture_reuse_rejections`] and read it back with
//! [`Window::take_reuse_rejections`].

use crate::fast::splice::view_entity;
use crate::{App, Bounds, EntityId, GlobalElementId, Pixels, Window};
use std::any::TypeId;

/// When in drawing a retained view its reuse was ruled out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReusePhase {
    /// While its layout was requested: neither reused nor spliced, so it was
    /// rendered.
    Layout,
    /// At prepaint, after its layout was reused or spliced: it is drawn
    /// somewhere else, or the splice did not hold, so it was rendered at the
    /// layout it kept.
    Prepaint,
}

/// What a retained view read that changed since it was drawn, as far as it
/// can be told. Reported with [`ReuseRejection::DependenciesChanged`] and
/// [`ReuseRejection::OwnDependenciesChanged`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangedDependency {
    /// The pointer position ([`Window::mouse_position`]) it read moved.
    Pointer,
    /// The modifier keys or caps lock it read changed.
    Keys,
    /// An entity it read was notified or updated.
    Entity(EntityId),
    /// An entity it read was written by another view while the window drew.
    EntityWritten(EntityId),
    /// A global it read was set or updated.
    Global(TypeId),
    /// A versioned element state it read changed: a scroll handle or list
    /// state.
    State,
    /// A scroll offset it read moved.
    ScrollOffset,
}

/// Which part of where a view is drawn differs from where it was drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextChange {
    /// It is drawn inside a composited layer, which paints afresh.
    InsideLayer,
    /// Its bounds.
    Bounds,
    /// The opacity it inherits.
    Opacity,
    /// The content mask it inherits.
    ContentMask,
    /// The text style it inherits.
    TextStyle,
    /// Whether it is drawn input inert.
    InputInert,
    /// The composition surface it is drawn into.
    CompositionSurface,
}

/// The first predicate that ruled out drawing a retained view from last
/// frame, in the order they are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReuseRejection {
    /// The window is refreshing: everything is built.
    Refreshing,
    /// A drag started, ended or changed (value, preview or cursor) since
    /// last frame, so drag-dependent styles and listeners may differ.
    ActiveDrag,
    /// The accessibility tree is out of date.
    AccessibilityStale,
    /// The inspector is picking.
    InspectorPicking,
    /// An interaction inside the view (a hover, a click, a scroll) marked it
    /// to be built again.
    InteractionInside,
    /// The view was already drawn this frame.
    AlreadyDrawn,
    /// The view is drawn inside a composited layer, which paints afresh.
    InsideLayer,
    /// The view left no record last frame: it is new, or was not drawn.
    NoRecord,
    /// The view left no layout to reuse.
    NoLayout,
    /// The rem size, text style or inherited state it was laid out under
    /// changed.
    LayoutContextChanged,
    /// The layout nodes it was laid out with could not be kept.
    LayoutNotKept,
    /// The view itself was notified.
    Notified,
    /// Something the view or a view nested in it read changed (the view is
    /// not dirty itself; it is reused only if nothing changed).
    DependenciesChanged,
    /// Something the view read itself, outside the views nested in it,
    /// changed.
    OwnDependenciesChanged,
    /// A hitbox whose hover the view or one nested in it painted by is
    /// hovered differently.
    HoverChanged,
    /// A hitbox whose hover the view itself painted by is hovered
    /// differently.
    OwnHoverChanged,
    /// A dirty view nested in it cannot be built again on its own: it left
    /// no way to rebuild it, no layout, or was not painted (for a cached
    /// view: it is not a cached view).
    NestedNotRebuildable(EntityId),
    /// It is dirty, yet no view nested in it is: there is nothing to splice
    /// around.
    NoDirtyNested,
    /// A deferred draw outside the nested views being rebuilt drew a dirty
    /// view or read something that changed.
    DeferredChanged,
    /// The nested view built again asked for a different layout root.
    NestedNewRoot(EntityId),
    /// The nested view built again, laid out under a separate layout root
    /// (an overlay) the view places in prepaint, laid out differently.
    DetachedNestedChanged(EntityId),
    /// Where it is drawn differs from where it was: see the change.
    ContextChanged(ContextChange),
    /// A nested view built again laid out differently, and the view's own
    /// nodes came out of layout differently too.
    SpliceLayoutChanged,
}

/// Why a retained view was built again rather than drawn from last frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ReuseRejectionRecord {
    /// The view's entity.
    pub entity_id: EntityId,
    /// The view's type, as [`std::any::type_name`] gives it.
    pub type_name: &'static str,
    /// Whether the view is a cached view ([`crate::Entity::cached`]).
    pub cached: bool,
    /// When its reuse was ruled out.
    pub phase: ReusePhase,
    /// The first predicate that ruled it out.
    pub reason: ReuseRejection,
    /// For the reasons about what the view read, the first thing found
    /// changed, when it can be told.
    pub changed: Option<ChangedDependency>,
}

/// A window's capture of [`ReuseRejectionRecord`]s.
#[derive(Default)]
pub(crate) struct ReuseDiagnostics {
    /// Whether the frame being drawn is captured.
    pub(crate) active: bool,
    /// How many frames after the one being drawn are still to be captured.
    frames: usize,
    records: Vec<ReuseRejectionRecord>,
}

/// The type of the view `view` renders: the entity's type for an
/// [`crate::Entity`] or an [`crate::AnyView`], else the view's own.
pub(crate) fn view_type_name<V: 'static>(view: Option<&V>) -> &'static str {
    if let Some(any) =
        view.and_then(|view| (view as &dyn std::any::Any).downcast_ref::<crate::AnyView>())
    {
        return any.view_type_name;
    }
    let name = std::any::type_name::<V>();
    name.strip_suffix('>')
        .and_then(|inner| inner.split_once("::Entity<"))
        .filter(|(path, _)| !path.contains('<'))
        .map_or(name, |(_, inner)| inner)
}

/// Starts a frame: captures it if it is one of those armed for.
#[inline(always)]
pub(crate) fn begin_frame(window: &mut Window) {
    let diagnostics = &mut window.retained_state.reuse_diagnostics;
    if diagnostics.frames > 0 {
        diagnostics.frames -= 1;
        diagnostics.active = true;
    } else {
        diagnostics.active = false;
    }
}

impl Window {
    /// Captures, for the next `frames` frames this window draws, why each
    /// retained view built in them was not drawn from last frame instead. A
    /// further call replaces the count. Read the records with
    /// [`Window::take_reuse_rejections`]. Zero stops capturing.
    pub fn capture_reuse_rejections(&mut self, frames: usize) {
        let diagnostics = &mut self.retained_state.reuse_diagnostics;
        diagnostics.frames = frames;
        if frames == 0 {
            diagnostics.active = false;
        }
    }

    /// The records captured since this was last called, in the order the
    /// views were drawn. See [`Window::capture_reuse_rejections`].
    pub fn take_reuse_rejections(&mut self) -> Vec<ReuseRejectionRecord> {
        std::mem::take(&mut self.retained_state.reuse_diagnostics.records)
    }

    /// Whether the frame being drawn is captured.
    #[inline(always)]
    pub(crate) fn reuse_diagnostics_active(&self) -> bool {
        self.retained_state.reuse_diagnostics.active
    }

    /// Captures why the view `id`, of type `type_name`, was built.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_reuse_rejection(
        &mut self,
        id: &GlobalElementId,
        type_name: &'static str,
        cached: bool,
        phase: ReusePhase,
        reason: ReuseRejection,
        cx: &App,
    ) {
        let Some(entity_id) = view_entity(id) else {
            return;
        };
        let changed = self.rendered_frame.retained.find(id).and_then(|index| {
            let record = &self.rendered_frame.retained.records[index];
            let dependencies = match reason {
                ReuseRejection::DependenciesChanged => &record.dependencies,
                ReuseRejection::OwnDependenciesChanged => &record.own_dependencies,
                _ => return None,
            };
            cx.first_changed_dependency(dependencies, self.inside_notified_view())
                .or_else(|| {
                    crate::fast::layers::invalidate::offset_read_changed(self, dependencies)
                        .then_some(ChangedDependency::ScrollOffset)
                })
        });
        self.retained_state
            .reuse_diagnostics
            .records
            .push(ReuseRejectionRecord {
                entity_id,
                type_name,
                cached,
                phase,
                reason,
                changed,
            });
    }

    /// What differs between where last frame's record `previous` was drawn
    /// and `bounds` here, the first of what
    /// [`Window::retained_context_matches`] compares.
    pub(crate) fn retained_context_change(
        &self,
        previous: usize,
        bounds: Bounds<Pixels>,
    ) -> Option<ContextChange> {
        let context = &self.rendered_frame.retained.records[previous].context;
        if crate::fast::layers::paint::inside_layer(self) {
            Some(ContextChange::InsideLayer)
        } else if context.bounds != bounds {
            Some(ContextChange::Bounds)
        } else if context.opacity != self.element_opacity {
            Some(ContextChange::Opacity)
        } else if context.content_mask != self.content_mask() {
            Some(ContextChange::ContentMask)
        } else if context.text_style != self.text_style() {
            Some(ContextChange::TextStyle)
        } else if context.input_inert != self.input_inert {
            Some(ContextChange::InputInert)
        } else if context.composition_surface != crate::fast::composition::input_surface(self) {
            Some(ContextChange::CompositionSurface)
        } else {
            None
        }
    }

    /// What about this frame rules out drawing the retained subtree `id`
    /// from last frame, or splicing it, whatever it read.
    #[inline(always)]
    pub(crate) fn frame_reuse_rejection(
        &self,
        id: &GlobalElementId,
        cx: &App,
    ) -> Option<ReuseRejection> {
        if self.refreshing {
            Some(ReuseRejection::Refreshing)
        } else if cx.drag_stamp() != self.drawn_drag {
            Some(ReuseRejection::ActiveDrag)
        } else if crate::fast::a11y::stale(&self.a11y) {
            Some(ReuseRejection::AccessibilityStale)
        } else if self.is_inspector_picking(cx) {
            Some(ReuseRejection::InspectorPicking)
        } else if self.retained_state.dirty_subtrees.contains(id) {
            Some(ReuseRejection::InteractionInside)
        } else if self.next_frame.retained.by_id.contains_key(id) {
            Some(ReuseRejection::AlreadyDrawn)
        } else if crate::fast::layers::paint::inside_layer(self) {
            Some(ReuseRejection::InsideLayer)
        } else {
            None
        }
    }
}
