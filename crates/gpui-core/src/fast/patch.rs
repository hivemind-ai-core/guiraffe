// Added for GUIraffe on top of gpui-fast's retained subtrees and splices.
//! Patching last frame in place.
//!
//! A frame in which one cached view changed is otherwise drawn as a splice
//! (see [`crate::fast::splice`]): the view is built again, and everything
//! around it is copied from last frame, stretch by stretch, into a new frame.
//! Copying is cheap per primitive, but it is still done for every primitive,
//! hitbox, listener and dispatch node of the window, and the copied scene is
//! put in drawing order again.
//!
//! When the view built again comes out the same shape as it was drawn last
//! frame — the same primitives at the same bounds under the same clips, the
//! same hitboxes, dispatch nodes, tab stops and element states — nothing
//! around it can tell it apart from last frame's. Then the window keeps last
//! frame, and the view's new primitives, listeners, dispatch nodes and
//! records take the places of its old ones there. The scene stays in drawing
//! order, since every primitive keeps the draw order it had; the bounds tree,
//! the hitboxes, the tab order and the dispatch tree's indices stand as they
//! are. What the frame costs is the view's, not the window's.
//!
//! Two looser shapes are patched too. Hitboxes may move, keeping their ids,
//! order and behaviour, as long as none gained or lost the pointer: the
//! pointer's hit test, hover and cursor come out as they were, and the new
//! bounds are written in. And primitives that no longer line up slot for
//! slot (rows scrolled into or out of view) have the scene put together
//! again from last frame's paint operations with the view's in place
//! ([`Shape::Scene`]): the window's primitives cost, but nothing around the
//! view renders or lays out.
//!
//! Independent leaf patches are validated together before committing any.
//! The ordinary draw handles a nested group of changes, an uncached
//! view, a change in what anything else
//! read, a moved pointer, focus, scroll, layer, drag, prompt, accessibility,
//! or a view built again that came out another shape (other geometry, text
//! shaped to another number of glyphs, another set of handlers). The view
//! built for the patch is then built again by the frame, as a splice builds
//! it.

use crate::fast::dependencies::state_epoch;
use crate::fast::retained::PaintStatus;
use crate::fast::splice::view_entity;
use crate::window::{DrawPhase, PaintIndex, PrepaintStateIndex};
use crate::{
    App, EntityId, FocusId, GlobalElementId, PaintOperation, Pixels, Point, Primitive, Size, Window,
};
use collections::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use std::ops::Range;

/// What a patched frame compares against and looks subtrees up by.
pub(crate) struct PatchState {
    /// Off where `GPUI_FRAME_PATCH=0`, to compare against drawing every
    /// frame.
    pub(crate) enabled: bool,
    last: Option<LastFrame>,
    // Isolate speculative node construction from the published tree.
    accessibility: Option<Box<crate::window::a11y::A11y>>,
    /// Whether `index` stands for the rendered frame's records.
    indexed: bool,
    /// Whether the rendered frame holds any view a patch could build again:
    /// a cached view that can be built on its own. A frame of none, such as
    /// a `uniform_list`'s rows, which have no rebuild handle, is not tried.
    patchable: bool,
    index: PatchIndex,
    /// The frame a patch builds its view into, swapped in for the window's
    /// next frame while it does, kept from one patch to the next so that it
    /// stays as small as a view and costs little to clear.
    scratch: Vec<(crate::window::Frame, Option<OldGap>)>,
    /// Of the two sets the entities accessed are recorded in, a whole
    /// frame's and a patch's, the one not in use. A draw records into the
    /// small one until it is known to draw a frame in full, for the same
    /// reason. See [`use_small_accessed_set`].
    accessed: FxHashSet<EntityId>,
    /// Whether the small set is the one in use.
    small_accessed: bool,
    /// What the patch records where the views it renders began to render,
    /// and what they wrote, in place of the window's maps, for the same
    /// reason. See [`crate::fast::retained::RetainedState::rendering_since`].
    rendering_since: FxHashMap<EntityId, u64>,
    render_writes: FxHashMap<EntityId, Range<u64>>,
    /// Room to copy a stretch of the scene's slots into, kept from one patch
    /// to the next.
    slots: Vec<u32>,
    /// Room for last frame's paint operations while a patch puts the scene
    /// together again: see [`Shape::Scene`].
    operations: Vec<PaintOperation>,
    pub(crate) stats: PatchStats,
}

/// How many frames were patched, and how many could have been but were drawn
/// after all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchStats {
    /// Frames drawn by patching last frame.
    pub patched: u64,
    /// Frames that tried to and were drawn as before.
    pub refused: u64,
}

impl PatchState {
    pub(crate) fn new() -> Self {
        PatchState {
            enabled: std::env::var("GPUI_FRAME_PATCH").map_or(true, |value| value != "0"),
            last: None,
            accessibility: None,
            indexed: false,
            patchable: false,
            index: PatchIndex::default(),
            scratch: Vec::new(),
            accessed: FxHashSet::default(),
            small_accessed: false,
            rendering_since: FxHashMap::default(),
            render_writes: FxHashMap::default(),
            slots: Vec::new(),
            operations: Vec::new(),
            stats: PatchStats::default(),
        }
    }
}

/// What the last frame was drawn under.
#[derive(Clone, Copy, PartialEq)]
struct LastFrame {
    global_generation: u64,
    state_epoch: u64,
    mouse_position: Point<Pixels>,
    viewport_size: Size<Pixels>,
    scale_factor: f32,
    focus: Option<FocusId>,
    active: bool,
    accessible: bool,
}

impl LastFrame {
    fn of(window: &Window, cx: &App) -> Self {
        LastFrame {
            global_generation: cx.dependencies.global_generation(),
            state_epoch: state_epoch(),
            mouse_position: window.mouse_position,
            viewport_size: window.viewport_size,
            scale_factor: window.scale_factor(),
            focus: window.focus,
            active: window.active.get(),
            accessible: window.a11y.is_active(),
        }
    }
}

/// The records of the frame a patch draws on, looked up by what they read
/// and by the view they stand for. Built the first time a frame is patched
/// and kept while frames are patched, since a patch leaves the records where
/// they are. Built again into the room it had, so that a frame that tries to
/// patch and cannot allocates nothing for it.
#[derive(Default)]
struct PatchIndex {
    /// Most recent reader and the index of its predecessor, if any.
    readers: FxHashMap<EntityId, (u32, usize)>,
    /// Reuse one arena for all additional readers. Clearing a map of per-entity
    /// vectors would free their spilled allocations on every full frame.
    earlier_readers: Vec<(u32, usize)>,
    /// The record of each view.
    views: FxHashMap<EntityId, u32>,
    /// The record each one is nested in, `u32::MAX` for those nested in none.
    parents: Vec<u32>,
    /// Room for the records open while it is built, each with the last
    /// record nested in it.
    open: Vec<(u32, usize)>,
}

impl PatchIndex {
    fn build(&mut self, records: &[crate::fast::retained::RetainedSubtree]) {
        let PatchIndex {
            readers,
            earlier_readers,
            views,
            parents,
            open,
        } = self;
        readers.clear();
        earlier_readers.clear();
        views.clear();
        parents.clear();
        open.clear();
        for (index, record) in records.iter().enumerate() {
            while open.last().is_some_and(|&(_, last)| index > last) {
                open.pop();
            }
            parents.push(open.last().map_or(u32::MAX, |&(parent, _)| parent));
            open.push((index as u32, index + record.nested));
            if let Some(entity) = view_entity(&record.id) {
                views.insert(entity, index as u32);
            }
            for entity in record.own_dependencies.entities.iter() {
                let current = index as u32;
                let head = readers.entry(*entity).or_insert((current, usize::MAX));
                if head.0 != current {
                    earlier_readers.push(*head);
                    *head = (current, earlier_readers.len() - 1);
                }
            }
        }
    }

    /// The records `record` is nested in, innermost first.
    fn ancestors(&self, record: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(record as u32), |&index| {
            let parent = self.parents[index as usize];
            (parent != u32::MAX).then_some(parent)
        })
        .skip(1)
        .map(|index| index as usize)
    }
}

/// Notes what a frame was drawn under, once it is drawn, for the next one
/// to be patched on it. `start` is where the change log stood as the frame
/// began: what came before, the frame accounted for. A frame drawn in full
/// leaves new records, which the index has to be built again for.
pub(crate) fn finish_frame(window: &mut Window, cx: &mut App, start: usize, patched: bool) {
    cx.entities.access_log.patch_log.drop_before(start);
    let last = LastFrame::of(window, cx);
    let state = &mut window.retained_state.patch;
    state.last = Some(last);
    if !patched {
        state.indexed = false;
        state.patchable = window.rendered_frame.retained.records.iter().any(|record| {
            record
                .rebuild
                .as_ref()
                .is_some_and(|rebuild| rebuild.is_cached())
        });
    }
}

/// Draws this frame by patching last frame, if it can be. See the module
/// documentation. Returns whether it did; if not, nothing it did has to be
/// undone before the frame is drawn as before.
pub(crate) fn try_patch_frame(window: &mut Window, cx: &mut App) -> bool {
    let state = &window.retained_state.patch;
    if !state.enabled {
        return false;
    }
    let Some(last) = state.last else {
        return false;
    };
    if !state.patchable {
        return false;
    }
    if !eligible(window, cx, last) {
        return false;
    }
    let patched = find_gaps(window, cx).is_some_and(|gaps| patch_gaps(window, &gaps, cx));
    let stats = &mut window.retained_state.patch.stats;
    if patched {
        stats.patched += 1;
    } else {
        stats.refused += 1;
    }
    patched
}

/// Whether nothing about the window rules out patching: nothing that is not
/// an entity read by a retained subtree changed since last frame.
fn eligible(window: &mut Window, cx: &App, last: LastFrame) -> bool {
    window.a11y.sync_active_flag();
    let frame = &window.rendered_frame;
    !window.refreshing
        && window.retained_state.view_retention
        && !cx.has_active_drag()
        && !window.is_inspector_picking(cx)
        && !window.has_prompt()
        && window.fast_layers.layers.values().all(|layer| {
            // Without a record a plain panel painted into the ordinary
            // frame. Its promotion history alone cannot invalidate a patch.
            // If it has tiles, they must still be safe to reuse.
            !layer.rows.list
                && layer.record.as_ref().is_none_or(|record| {
                    record.views.is_empty()
                        && !cx.dependencies_changed(&record.dependencies, true)
                        && window.hovers_unchanged(&record.hovers)
                })
        })
        && !window.fast_layers.scrolls.any_scrolled()
        && !window.retained_state.recheck_hovers
        && window.retained_state.dirty_subtrees.is_empty()
        && window.retained_state.prebuilt.is_empty()
        && crate::fast::composition::no_surfaces(window, frame, false)
        && frame.focus == window.focus
        && frame.window_active == window.active.get()
        && LastFrame::of(window, cx) == last
}

/// The outermost changed records. Each candidate must account for its
/// dirty ancestors, and every dirty view must be covered.
fn find_gaps(window: &mut Window, cx: &App) -> Option<SmallVec<[usize; 2]>> {
    let changes = cx.entities.access_log.patch_log.entries()?;
    if changes.is_empty() && window.retained_state.notified_entities.is_empty() {
        return None;
    }
    let state = &mut window.retained_state.patch;
    if !state.indexed {
        state.index.build(&window.rendered_frame.retained.records);
        state.indexed = true;
    }
    let index = &window.retained_state.patch.index;
    let records = &window.rendered_frame.retained.records;
    let notified = &window.retained_state.notified_entities;
    let drawn_views = &window.rendered_frame.dispatch_tree.view_node_ids;

    let mut candidates: SmallVec<[u32; 8]> = SmallVec::new();
    for entity in changes {
        let mut reader = index.readers.get(entity);
        while let Some(&(record, earlier)) = reader {
            candidates.push(record);
            reader = index.earlier_readers.get(earlier);
        }
    }
    for entity in notified {
        match index.views.get(entity) {
            Some(&record) => candidates.push(record),
            // A view drawn without a record of its own cannot be patched.
            None if drawn_views.contains_key(entity) => return None,
            None => {}
        }
    }
    candidates.sort_unstable();
    candidates.dedup();

    let mut leaves: SmallVec<[usize; 2]> = SmallVec::new();
    for &candidate in &candidates {
        let record = &records[candidate as usize];
        // As `Window::mark_changed_retained_views_dirty` decides it, but
        // taking every update for a change, as inside a notified view.
        let changed = view_entity(&record.id).is_some_and(|entity| notified.contains(&entity))
            || if record.is_cached() {
                cx.notified_dependencies_changed(&record.own_dependencies)
            } else {
                cx.dependencies_changed(&record.own_dependencies, true)
            }
            || crate::fast::layers::invalidate::offset_read_changed(
                window,
                &record.own_dependencies,
            );
        if changed {
            leaves.push(candidate as usize);
        }
    }
    // A view inside one built again is built with it.
    let outermost: SmallVec<[usize; 2]> = leaves
        .iter()
        .copied()
        .filter(|&leaf| {
            !index
                .ancestors(leaf)
                .any(|ancestor| leaves.contains(&ancestor))
        })
        .collect();
    if outermost.is_empty() {
        return None;
    }
    let mut around: SmallVec<[EntityId; 8]> = SmallVec::new();
    let draws = &window.rendered_frame.deferred_draws;
    for &gap in &outermost {
        let record = &records[gap];
        // Reusing a nested child could move listeners before the other
        // candidates have passed validation. Stage independent leaves only.
        if (outermost.len() > 1 || !draws.is_empty()) && record.nested != 0 {
            return None;
        }
        around.extend(
            index
                .ancestors(gap)
                .filter_map(|ancestor| view_entity(&records[ancestor].id)),
        );
        let view = view_entity(&record.id)?;
        around.push(view);
        if !draws.is_empty() {
            if draws
                .iter()
                .any(|draw| draw.retained_records.contains(&gap))
            {
                around.extend(window.rendered_frame.dispatch_tree.view_path_reversed(view));
            } else if !window.deferred_draws_unchanged(
                0..draws.len(),
                records[0].own_dependencies.updates,
                cx,
            ) {
                return None;
            }
        }
    }
    // Every dirty view is the gap, one around it, or not a view drawn here.
    window
        .dirty_views
        .iter()
        .all(|view| around.contains(view) || !drawn_views.contains_key(view))
        .then_some(outermost)
}

/// Stage every replacement before moving any listeners, records or scene
/// slots. Each scratch frame has local indices starting at zero.
fn patch_gaps(window: &mut Window, gaps: &[usize], cx: &mut App) -> bool {
    let mut scratch = std::mem::take(&mut window.retained_state.patch.scratch);
    for (i, &gap) in gaps.iter().enumerate() {
        let Some(old) = OldGap::of(window, gap) else {
            window.retained_state.patch.scratch = scratch;
            return false;
        };
        if i == scratch.len() {
            scratch.push((Window::new_patch_frame(cx), None));
        }
        scratch[i].1 = Some(old);
    }
    let entity_updates = cx.entities.access_log.update_generation();
    window.global_ids.begin_patch();
    swap_render_maps(window);
    window.layout_engine.as_mut().unwrap().begin_patched_frame();
    let claims = window.record_claimed_layout_keys();
    // A changed leaf can gain semantics even if it had none last frame.
    // Collect them separately and let the normal draw publish any change.
    let mut accessibility = window.a11y.is_active().then(|| {
        let mut scratch = window
            .retained_state
            .patch
            .accessibility
            .take()
            .unwrap_or_else(|| {
                Box::new(crate::window::a11y::A11y::new(
                    window.a11y.active_flag.clone(),
                    false,
                    None,
                ))
            });
        scratch.sync_active_flag();
        scratch.begin_frame();
        std::mem::swap(&mut window.a11y, &mut *scratch);
        scratch
    });
    let patched = gaps.iter().zip(&mut scratch).all(|(&gap, (frame, old))| {
        let Some(old) = old else {
            return false;
        };
        let hitboxes = old.prepaint.start.hitboxes_index..old.prepaint.end.hitboxes_index;
        let Some(resume) = window.reuse_hitbox_ids(hitboxes) else {
            return false;
        };
        std::mem::swap(&mut window.next_frame, frame);
        if let Some(entity) = view_entity(&old.id) {
            window.dirty_views.insert(entity);
        }
        let valid = build_gap(window, gap, old, cx);
        window.resume_hitbox_ids(resume);
        window.invalidator.set_phase(DrawPhase::None);
        let valid = valid
            && same_shape_but_primitives(window, gap, old)
            && (window.rendered_frame.deferred_draws.is_empty()
                || window.next_frame.scene.paint_operations.len()
                    == old.paint.end.scene_index - old.paint.start.scene_index);
        std::mem::swap(&mut window.next_frame, frame);
        valid
    });
    let patched = if let Some(mut original) = accessibility.take() {
        let visual_only = crate::fast::a11y::ops_index(window) == 0
            && crate::fast::a11y::actions_index(window) == 0
            && window.a11y.is_active();
        std::mem::swap(&mut window.a11y, &mut *original);
        window.retained_state.patch.accessibility = Some(original);
        patched && visual_only
    } else {
        patched
    };
    let claimed = window.finish_recording_claimed_layout_keys(claims);
    let mut lines = LineSlots::new();
    let mut rebuild = false;
    for (&gap, (frame, old)) in gaps.iter().zip(&mut scratch) {
        if patched {
            if let Some(mut old) = old.take() {
                // Earlier replacements can move this range. Deferred
                // frames only admit equal lengths, since their paint and
                // record orders need not agree.
                if rebuild {
                    let range = &window.rendered_frame.retained.records[gap].paint_range;
                    old.paint.start.scene_index = range.start.scene_index;
                    old.paint.end.scene_index = range.end.scene_index;
                }
                std::mem::swap(&mut window.next_frame, frame);
                let shape = if !rebuild && same_primitives(window, &old) {
                    Shape::Slots
                } else {
                    rebuild = true;
                    Shape::Scene
                };
                commit(window, gap, &old, shape, entity_updates, cx, &mut lines);
                std::mem::swap(&mut window.next_frame, frame);
            }
        } else {
            window
                .rendered_frame
                .element_states
                .extend(frame.element_states.drain());
        }
        frame.clear();
    }
    if rebuild {
        rebuild_scene(window);
    }
    if patched {
        window.text_system().finish_patched_frame(&lines);
    }
    window
        .layout_engine
        .as_mut()
        .unwrap()
        .end_patched_frame(&claimed, patched);
    swap_render_maps(window);
    let state = &mut window.retained_state;
    if patched {
        state.patch.rendering_since.clear();
        state.patch.render_writes.clear();
    } else {
        state
            .rendering_since
            .extend(state.patch.rendering_since.drain());
        state
            .render_writes
            .extend(state.patch.render_writes.drain());
    }
    window.global_ids.end_patch(patched);
    window.retained_state.patch.scratch = scratch;
    patched
}

/// Records the entities accessed from now on in the small set a patch uses
/// (`small`), or in the set a whole frame's go into, which then takes what
/// the small one holds.
pub(crate) fn use_small_accessed_set(window: &mut Window, cx: &mut App, small: bool) {
    let state = &mut window.retained_state.patch;
    if state.small_accessed == small {
        return;
    }
    cx.entities.swap_accessed(&mut state.accessed);
    state.small_accessed = small;
    if !small {
        cx.entities.extend_accessed(state.accessed.drain());
    }
}

/// Swaps the window's maps of where views began to render, and what they
/// wrote, with the patch's. See [`PatchState::rendering_since`].
fn swap_render_maps(window: &mut Window) {
    let state = &mut window.retained_state;
    std::mem::swap(&mut state.rendering_since, &mut state.patch.rendering_since);
    std::mem::swap(&mut state.render_writes, &mut state.patch.render_writes);
}

/// What last frame drew of the view to patch, and where.
struct OldGap {
    id: GlobalElementId,
    nested: usize,
    prepaint: Range<PrepaintStateIndex>,
    paint: Range<PaintIndex>,
    /// The ids of the records it holds, itself first.
    ancestors: SmallVec<[GlobalElementId; 4]>,
}

impl OldGap {
    fn of(window: &Window, gap: usize) -> Option<Self> {
        let frame = &window.rendered_frame;
        let record = &frame.retained.records[gap];
        let (prepaint, paint) = (&record.prepaint_range, &record.paint_range);
        let index = &window.retained_state.patch.index;
        // Earlier paint can contribute to the opaque background baked into
        // a scroll tile. Only patch content above the last composite.
        if !frame.scene.layers.frames.is_empty()
            && frame.scene.paint_operations[paint.start.scene_index..]
                .iter()
                .any(|op| {
                    let PaintOperation::Primitive(Primitive::PolychromeSprite(sprite)) = op else {
                        return false;
                    };
                    let tile = &sprite.tile;
                    crate::fast::layers::scene::decode_layer_tile(tile.texture_id, tile.tile_id)
                        .is_some()
                })
        {
            return None;
        }
        let can = record
            .rebuild
            .as_ref()
            .is_some_and(|rebuild| rebuild.is_cached())
            && matches!(record.paint, PaintStatus::Painted { .. })
            && record.context.composition_surface.is_none()
            && prepaint.start.tooltips_index == prepaint.end.tooltips_index
            && prepaint.start.deferred_draws_index == prepaint.end.deferred_draws_index
            && prepaint.start.fast_a11y_index == prepaint.end.fast_a11y_index
            && paint.start.input_handlers_index == paint.end.input_handlers_index
            && paint.start.fast == paint.end.fast
            && frame.scene.paint_operations[paint.start.scene_index..paint.end.scene_index]
                .iter()
                .all(|op| {
                    // A canvas containing retained children can reclaim
                    // their state as it renders. Keep nested path canvases
                    // on the splice, where those children can be reused.
                    patchable(op)
                        && (record.nested == 0
                            || !matches!(op, PaintOperation::Primitive(Primitive::Path(_))))
                });
        if !can {
            return None;
        }
        let mut ancestors: SmallVec<[GlobalElementId; 4]> = index
            .ancestors(gap)
            .map(|ancestor| frame.retained.records[ancestor].id.clone())
            .collect();
        ancestors.reverse();
        Some(OldGap {
            id: record.id.clone(),
            nested: record.nested,
            prepaint: prepaint.clone(),
            paint: paint.clone(),
            ancestors,
        })
    }
}

/// Operations a scene rebuild can replay.
fn patchable(operation: &PaintOperation) -> bool {
    match operation {
        PaintOperation::Primitive(primitive) => patchable_primitive(primitive),
        // A layer drawn at the bounds it had keeps its draw order, which the
        // primitives in it share.
        PaintOperation::StartLayer(_) | PaintOperation::EndLayer => true,
        PaintOperation::FastRoundedClip(_) => false,
        PaintOperation::Quads(_) => true,
    }
}

/// Surfaces require composition outside the primitive slots.
fn patchable_primitive(primitive: &Primitive) -> bool {
    !matches!(primitive, Primitive::Surface(_))
}

/// Builds the view of last frame's record `gap` again into the window's next
/// frame, which is empty, as a splice builds it in its gap: where it was, at
/// the bounds it had, with what it inherited there. Returns whether it was
/// built.
fn build_gap(window: &mut Window, gap: usize, old: &OldGap, cx: &mut App) -> bool {
    let record = &window.rendered_frame.retained.records[gap];
    let (Some(rebuild), context) = (record.rebuild.clone(), record.context.clone()) else {
        return false;
    };
    let Some(mut built) = window.cached_gap(gap, cx) else {
        return false;
    };
    let Some(bounds) = built.bounds else {
        return false;
    };
    window
        .retained_state
        .subtree_stack
        .extend(old.ancestors.iter().cloned());
    window.invalidator.set_phase(DrawPhase::Prepaint);
    // The node the view hung off last frame, which its first node is moved
    // back under when it is patched in.
    let parent = window.next_frame.dispatch_tree.push_node();
    let inherited = window.enter_gap(
        &built.global_id,
        &rebuild,
        context.content_mask,
        context.opacity,
    );
    window.element_id_stack.push(built.element_id());
    let scope = crate::fast::layout_key::enter_prepaint_scope(window, built.layout_key);
    let mut prepaint = crate::fast::retained::prepaint_view(
        &mut built.view,
        Some(&built.global_id),
        bounds,
        &mut built.layout,
        window,
        cx,
    );
    crate::fast::layout_key::exit_prepaint_scope(window, scope);
    window.next_frame.dispatch_tree.pop_node();
    window.element_id_stack.pop();
    window.leave_gap(inherited);

    window.invalidator.set_phase(DrawPhase::Paint);
    let inherited = window.enter_gap(
        &built.global_id,
        &rebuild,
        context.content_mask,
        context.opacity,
    );
    window.element_id_stack.push(built.element_id());
    window.next_frame.dispatch_tree.set_active_node(parent);
    crate::fast::retained::paint_view(
        &mut built.view,
        Some(&built.global_id),
        &mut prepaint,
        window,
        cx,
    );
    window.element_id_stack.pop();
    window.leave_gap(inherited);
    let depth = window.retained_state.subtree_stack.len() - old.ancestors.len();
    window.retained_state.subtree_stack.truncate(depth);
    true
}

/// Whether what was built into the next frame stands for what last frame
/// drew of the view `old`, slot for slot: patched in where that lies, nothing
/// around it would draw, hit-test, focus or dispatch differently.
/// How what a patch built can take the place of what last frame drew.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    /// Slot for slot, primitives included.
    Slots,
    /// Slot for slot but for its primitives, which are another number or
    /// kind, or meet what they did not: rows scrolled into or out of view.
    /// The scene is put together again from last frame's paint operations
    /// with the view's in place of its old ones, which costs the scene's
    /// primitives but renders and lays out nothing. See [`rebuild_scene`].
    Scene,
}

type LineSlots = SmallVec<[Range<crate::text_system::LineLayoutIndex>; 2]>;
fn same_shape_but_primitives(window: &mut Window, gap: usize, old: &OldGap) -> bool {
    let new = &window.next_frame;
    let frame = &window.rendered_frame;
    let records = &new.retained.records;
    let old_records = &frame.retained.records[gap..];
    if !new.scene.layers.frames.is_empty()
        || records.len() != old.nested + 1
        || records.iter().zip(old_records).any(|(new, old)| {
            new.id != old.id
                || !matches!(new.paint, PaintStatus::Painted { .. })
                || new.nested != old.nested
                || new.hover_dependencies != old.hover_dependencies
                || new.own_hovers != old.own_hovers
                || *new.dependencies.entities != *old.dependencies.entities
                || *new.own_dependencies.entities != *old.own_dependencies.entities
        })
    {
        return false;
    }
    let record = &records[0];
    let prepaint = &record.prepaint_range;
    // Its prepaint went first, after the node it hangs off; its paint came
    // straight after.
    let lengths_match = |new: Range<usize>, old: Range<usize>| new.len() == old.len();
    if !lengths_match(
        prepaint.start.hitboxes_index..prepaint.end.hitboxes_index,
        old.prepaint.start.hitboxes_index..old.prepaint.end.hitboxes_index,
    ) || !lengths_match(
        prepaint.start.dispatch_tree_index..prepaint.end.dispatch_tree_index,
        old.prepaint.start.dispatch_tree_index..old.prepaint.end.dispatch_tree_index,
    ) || new.tooltip_requests.len() + new.deferred_draws.len() + new.input_handlers.len() != 0
        || new.window_control_hitboxes.len() != 0
        || !crate::fast::composition::no_surfaces(window, new, true)
        || !lengths_match(
            0..new.mouse_listeners.len(),
            old.paint.start.mouse_listeners_index..old.paint.end.mouse_listeners_index,
        )
    {
        return false;
    }

    // Hitboxes: the same ids, in the same order, with the same behaviour. One
    // may have moved, as rows a scroll moves do, as long as it holds the
    // pointer exactly when it did: the hitboxes stay in order and those
    // around the view stand still, so the pointer's hit test, and with it
    // hover and the cursor, come out as they were. `commit` writes the new
    // bounds in.
    let old_hitboxes =
        &frame.hitboxes[old.prepaint.start.hitboxes_index..old.prepaint.end.hitboxes_index];
    let pointer = window.mouse_position;
    let holds_pointer = |hitbox: &crate::window::Hitbox| {
        hitbox
            .bounds
            .intersect(&hitbox.content_mask.bounds)
            .contains(&pointer)
    };
    if new.hitboxes.len() != old_hitboxes.len()
        || new.hitboxes.iter().zip(old_hitboxes).any(|(new, old)| {
            new.id != old.id
                || new.behavior != old.behavior
                || ((new.bounds != old.bounds || new.content_mask != old.content_mask)
                    && holds_pointer(new) != holds_pointer(old))
        })
    {
        return false;
    }

    // Cursor styles, the element states it used and its tab stops, as they
    // were.
    let old_cursors = &frame.cursor_styles
        [old.paint.start.cursor_styles_index..old.paint.end.cursor_styles_index];
    if new.cursor_styles.len() != old_cursors.len()
        || new.cursor_styles.iter().zip(old_cursors).any(|(new, old)| {
            new.hitbox_id != old.hitbox_id || new.style != old.style || new.custom != old.custom
        })
    {
        return false;
    }
    let old_states = frame.accessed_element_states[old.prepaint.start.accessed_element_states_index
        ..old.prepaint.end.accessed_element_states_index]
        .iter()
        .chain(
            &frame.accessed_element_states[old.paint.start.accessed_element_states_index
                ..old.paint.end.accessed_element_states_index],
        );
    if new.accessed_element_states.len()
        != (old.prepaint.end.accessed_element_states_index
            - old.prepaint.start.accessed_element_states_index)
            + (old.paint.end.accessed_element_states_index
                - old.paint.start.accessed_element_states_index)
        || !new.accessed_element_states.iter().eq(old_states)
    {
        return false;
    }
    if !new.tab_stops.same_insertions(
        &frame.tab_stops.insertion_history
            [old.paint.start.tab_handle_index..old.paint.end.tab_handle_index],
    ) {
        return false;
    }

    // Dispatch nodes: the same tree under the node it hangs off, with the
    // same focusable elements and views at the same places.
    let old_start = old.prepaint.start.dispatch_tree_index;
    let old_nodes = &frame.dispatch_tree.nodes;
    let hung_off = old_nodes[old_start].parent;
    let new_nodes = &new.dispatch_tree.nodes;
    if new_nodes.len() != 1 + (old.prepaint.end.dispatch_tree_index - old_start) {
        return false;
    }
    for (offset, node) in new_nodes[1..].iter().enumerate() {
        let old_node = &old_nodes[old_start + offset];
        let parent = node.parent.map(|parent| {
            if parent.0 == 0 {
                hung_off
            } else {
                Some(crate::key_dispatch::DispatchNodeId(
                    old_start + parent.0 - 1,
                ))
            }
        });
        if parent.flatten() != old_node.parent
            || node.focus_id != old_node.focus_id
            || node.view_id != old_node.view_id
        {
            return false;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    if new.debug_bounds_records.len()
        != old.paint.end.debug_bounds_index - old.paint.start.debug_bounds_index
    {
        return false;
    }
    true
}

/// Whether the primitives built into the next frame can take the places of
/// those last frame drew of the view `old`: the same kinds under the same
/// clips, each keeping its draw order. A primitive in a layer takes the
/// layer's, wherever it lies in it. A layer, or a primitive outside any, takes
/// its draw order from what it meets: it may move only where it meets what it
/// met, which its bounds tree entry is moved to check (see
/// [`crate::fast::bounds_tree::BoundsTree::patch`]). Last of the checks, as
/// it moves them; if it fails, it moves them back.
fn same_primitives(window: &mut Window, old: &OldGap) -> bool {
    let range = old.paint.start.scene_index..old.paint.end.scene_index;
    let new = &window.next_frame.scene.paint_operations;
    let scene = &mut window.rendered_frame.scene;
    if new.len() != range.len() {
        return false;
    }
    let mut insertions = std::mem::take(&mut window.retained_state.patch.slots);
    let Some((_, all)) = crate::fast::scene::SceneSlots::operations(scene) else {
        window.retained_state.patch.slots = insertions;
        return false;
    };
    insertions.clear();
    insertions.extend_from_slice(&all[range.clone()]);
    let mut moved: SmallVec<[(usize, crate::Bounds<crate::ScaledPixels>); 4]> = SmallVec::new();
    let mut fits = true;
    for ((new, old), insertion) in new
        .iter()
        .zip(&scene.paint_operations[range])
        .zip(insertions.iter().copied())
    {
        let (new_bounds, old_bounds) = match (new, old) {
            (PaintOperation::Primitive(new), PaintOperation::Primitive(old)) => {
                let clipped = crate::scene::inserted_bounds;
                if !patchable_primitive(new)
                    || crate::fast::scene::primitive_kind(new)
                        != crate::fast::scene::primitive_kind(old)
                    || new.content_mask() != old.content_mask()
                    || clipped(new).is_empty()
                {
                    fits = false;
                    break;
                }
                (clipped(new), clipped(old))
            }
            (PaintOperation::StartLayer(new), PaintOperation::StartLayer(old)) => (*new, *old),
            (PaintOperation::EndLayer, PaintOperation::EndLayer) => continue,
            // A batch of as many quads under the same clip takes the old
            // one's places and draw order.
            (PaintOperation::Quads(new), PaintOperation::Quads(old)) => {
                if new.quads.len() != old.quads.len()
                    || new.mask != old.mask
                    || new.bounds.is_empty()
                {
                    fits = false;
                    break;
                }
                (new.bounds, old.bounds)
            }
            _ => {
                fits = false;
                break;
            }
        };
        if insertion == u32::MAX || new_bounds == old_bounds {
            continue;
        }
        if !scene.primitive_bounds.patch(insertion as usize, new_bounds) {
            fits = false;
            break;
        }
        moved.push((insertion as usize, old_bounds));
    }
    if !fits {
        for (insertion, bounds) in moved.into_iter().rev() {
            scene.primitive_bounds.unpatch(insertion, bounds);
        }
    }
    window.retained_state.patch.slots = insertions;
    fits
}

/// Puts what was built into the next frame where last frame drew the view
/// `old`, which [`same_shape`] found it can take the place of.
fn commit(
    window: &mut Window,
    gap: usize,
    old: &OldGap,
    shape: Shape,
    entity_updates: u64,
    cx: &mut App,
    line_slots: &mut LineSlots,
) {
    let writes_now = cx.entities.write_generation();
    // Where the view's paint operations begin, and how many more it has than
    // it had (as `scene_index` counts them).
    let scene_start = old.paint.start.scene_index;
    let old_len = old.paint.end.scene_index - scene_start;
    let new_len = window.next_frame.scene.paint_operations.len();
    if shape == Shape::Scene {
        window.rendered_frame.scene.paint_operations.splice(
            scene_start..scene_start + old_len,
            window.next_frame.scene.paint_operations.drain(..),
        );
    } else {
        commit_primitives(window, old);
    }
    let new = &mut window.next_frame;
    let frame = &mut window.rendered_frame;

    // Hitboxes, at the bounds they moved to.
    let hitboxes = old.prepaint.start.hitboxes_index;
    for (offset, hitbox) in new.hitboxes.drain(..).enumerate() {
        frame.hitboxes[hitboxes + offset] = hitbox;
    }

    // Listeners and cursor styles take the old ones' places.
    let listeners = old.paint.start.mouse_listeners_index;
    for (offset, listener) in new.mouse_listeners.drain(..).enumerate() {
        frame.mouse_listeners[listeners + offset] = listener;
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        let start = old.paint.start.debug_bounds_index;
        for (offset, (selector, bounds)) in new.debug_bounds_records.drain(..).enumerate() {
            frame.debug_bounds.insert(selector.clone(), bounds);
            frame.debug_bounds_records[start + offset] = (selector, bounds);
        }
    }

    // Dispatch nodes, moved back under the node the view hung off.
    let old_start = old.prepaint.start.dispatch_tree_index;
    let hung_off = frame.dispatch_tree.nodes[old_start].parent;
    for (offset, mut node) in new.dispatch_tree.nodes.drain(..).skip(1).enumerate() {
        node.parent = match node.parent {
            Some(parent) if parent.0 == 0 => hung_off,
            Some(parent) => Some(crate::key_dispatch::DispatchNodeId(
                old_start + parent.0 - 1,
            )),
            None => None,
        };
        frame.dispatch_tree.nodes[old_start + offset] = node;
    }

    // Element states, back with the rest.
    frame.element_states.extend(new.element_states.drain());

    // Records, at their old ranges, which every slot kept.
    let first = gap;

    for (offset, mut record) in new.retained.records.drain(..).enumerate() {
        let old_record = &mut frame.retained.records[first + offset];
        let scene = record.paint_range.start.scene_index..record.paint_range.end.scene_index;
        record.prepaint_range = old_record.prepaint_range.clone();
        record.paint_range = old_record.paint_range.clone();
        if shape == Shape::Scene {
            // Its primitives are where the view's new ones put them.
            record.paint_range.start.scene_index = scene_start + scene.start;
            record.paint_range.end.scene_index = scene_start + scene.end;
        }
        record.paint = PaintStatus::Painted { source: None };
        if offset == 0 {
            line_slots.push(
                record.prepaint_range.start.line_layout_index.clone()
                    ..record.prepaint_range.end.line_layout_index.clone(),
            );
            line_slots.push(
                record.paint_range.start.line_layout_index.clone()
                    ..record.paint_range.end.line_layout_index.clone(),
            );
        }
        *old_record = record;
    }

    // The records after the view, and those around it, see its paint
    // operations take up `new_len` where they took `old_len`. Which records
    // move is told by where they stand in record order, not by their scene
    // indices: a view that drew nothing (`old_len == 0`) begins where a
    // record before it ends and where one around it begins, and those stay.
    if new_len != old_len {
        let ancestors: SmallVec<[usize; 8]> =
            window.retained_state.patch.index.ancestors(gap).collect();
        let after = first + old.nested + 1;
        let shift = |index: &mut usize| *index = *index + new_len - old_len;
        let records = &mut window.rendered_frame.retained.records;
        // The records around it end after its new primitives.
        for &ancestor in &ancestors {
            shift(&mut records[ancestor].paint_range.end.scene_index);
        }
        // Those after it begin and end after them.
        for record in records.iter_mut().skip(after) {
            shift(&mut record.paint_range.start.scene_index);
            shift(&mut record.paint_range.end.scene_index);
        }
    }

    // The views around it are up to date with everything written and
    // updated so far: what changed in them is the view patched.
    let index = &window.retained_state.patch.index;
    for ancestor in index.ancestors(gap) {
        let record = &mut window.rendered_frame.retained.records[ancestor];
        let mut dependencies = record.dependencies.written_up_to(writes_now);
        dependencies.updates = entity_updates;
        record.dependencies = dependencies;
    }
}

/// Puts the view's primitives where its old ones lie, at their draw orders:
/// see [`Shape::Slots`].
fn commit_primitives(window: &mut Window, old: &OldGap) {
    let scene_start = old.paint.start.scene_index;
    let new = &mut window.next_frame;
    let frame = &mut window.rendered_frame;
    let mut slots = std::mem::take(&mut window.retained_state.patch.slots);
    slots.clear();
    if let Some((all, _)) = crate::fast::scene::SceneSlots::operations(&mut frame.scene) {
        slots.extend_from_slice(&all[scene_start..old.paint.end.scene_index]);
    }
    for (offset, operation) in new.scene.paint_operations.drain(..).enumerate() {
        let at = scene_start + offset;
        if let PaintOperation::Quads(mut run) = operation {
            if let PaintOperation::Quads(old_run) = &frame.scene.paint_operations[at] {
                run.order = old_run.order;
                let start = slots[offset] as usize;
                if let Some(places) = frame.scene.quads.get_mut(start..start + run.quads.len()) {
                    for (place, quad) in places.iter_mut().zip(run.quads.iter()) {
                        *place = crate::Quad {
                            order: run.order,
                            ..*quad
                        };
                    }
                }
            }
            frame.scene.paint_operations[at] = PaintOperation::Quads(run);
            continue;
        }
        // A layer keeps its draw order where it moved: see `same_primitives`.
        let PaintOperation::Primitive(mut primitive) = operation else {
            frame.scene.paint_operations[at] = operation;
            continue;
        };
        let PaintOperation::Primitive(old_primitive) = &frame.scene.paint_operations[at] else {
            continue;
        };
        // The scratch scene numbers paths from zero. A slot replacement
        // must keep the original scene ID, including after draw-order sorting.
        if let (Primitive::Path(new), Primitive::Path(old)) = (&mut primitive, old_primitive) {
            new.id = old.id;
        }
        set_order(&mut primitive, order(old_primitive));
        place(&mut frame.scene, slots[offset] as usize, &primitive);
        frame.scene.paint_operations[at] = PaintOperation::Primitive(primitive);
    }

    window.retained_state.patch.slots = slots;
}

/// Puts the scene together again from last frame's paint operations, with
/// the view's new ones in place of its old ones, in drawing order: see
/// [`Shape::Scene`]. What a frame drawn in full would make of them, as each
/// view around the patched one paints what it painted. Moves the operations
/// rather than copying them, into room kept from frame to frame.
fn rebuild_scene(window: &mut Window) {
    let scene = &mut window.rendered_frame.scene;
    let mut operations = std::mem::take(&mut window.retained_state.patch.operations);
    operations.clear();
    std::mem::swap(&mut operations, &mut scene.paint_operations);
    let layers = std::mem::take(&mut scene.layers.frames);
    scene.clear();
    scene.layers.frames = layers;
    let insert = |scene: &mut crate::Scene, operation: PaintOperation| match operation {
        PaintOperation::Primitive(primitive) => scene.insert_primitive(primitive),
        PaintOperation::StartLayer(bounds) => scene.push_layer(bounds),
        PaintOperation::EndLayer => scene.pop_layer(),
        PaintOperation::FastRoundedClip(clip) => crate::fast::rounded_clip::record(scene, clip),
        PaintOperation::Quads(run) => scene.insert_quads(run),
    };
    for operation in operations.drain(..) {
        insert(scene, operation);
    }
    scene.finish();
    window.retained_state.patch.operations = operations;
}

fn order(primitive: &Primitive) -> crate::DrawOrder {
    match primitive {
        Primitive::Shadow(shadow) => shadow.order,
        Primitive::Quad(quad) => quad.order,
        Primitive::Path(path) => path.order,
        Primitive::Underline(underline) => underline.order,
        Primitive::MonochromeSprite(sprite) => sprite.order,
        Primitive::SubpixelSprite(sprite) => sprite.order,
        Primitive::PolychromeSprite(sprite) => sprite.order,
        Primitive::Surface(surface) => surface.order,
    }
}

fn set_order(primitive: &mut Primitive, order: crate::DrawOrder) {
    match primitive {
        Primitive::Shadow(shadow) => shadow.order = order,
        Primitive::Quad(quad) => quad.order = order,
        Primitive::Path(path) => path.order = order,
        Primitive::Underline(underline) => underline.order = order,
        Primitive::MonochromeSprite(sprite) => sprite.order = order,
        Primitive::SubpixelSprite(sprite) => sprite.order = order,
        Primitive::PolychromeSprite(sprite) => sprite.order = order,
        Primitive::Surface(surface) => surface.order = order,
    }
}

/// Puts `primitive` at `slot` of its kind's list in `scene`.
fn place(scene: &mut crate::Scene, slot: usize, primitive: &Primitive) {
    match primitive {
        Primitive::Shadow(shadow) => scene.shadows[slot] = *shadow,
        Primitive::Quad(quad) => scene.quads[slot] = *quad,
        Primitive::Path(path) => scene.paths[slot] = path.clone(),
        Primitive::Underline(underline) => scene.underlines[slot] = *underline,
        Primitive::MonochromeSprite(sprite) => scene.monochrome_sprites[slot] = *sprite,
        Primitive::SubpixelSprite(sprite) => scene.subpixel_sprites[slot] = *sprite,
        Primitive::PolychromeSprite(sprite) => scene.polychrome_sprites[slot] = *sprite,
        Primitive::Surface(surface) => scene.surfaces[slot] = surface.clone(),
    }
}
