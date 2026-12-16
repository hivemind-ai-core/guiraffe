//! Virtualised containers and scrollers (#242): [`VirtualList`] (1-D,
//! variable sizes, either orientation), [`VirtualGrid`] (rows x columns,
//! frozen headers), [`ScrollSync`] (scroll shared between panes, wheel and
//! kinetic) and [`Overview`] (a minimap window). The windowing model is
//! [`Extents`](guiraffe_geometry::extent::Extents). See
//! `docs/design/blocks/virtualisation.md`.
//!
//! A container is a decoupled region: a scroll renders the container alone
//! (never the view around it), builds only the items that came into view,
//! and moves the built ones without rendering them. Each item is a cached
//! view, so notifying the view an item's builder reads re-renders that item
//! alone.

pub(crate) mod list;
mod overview;
mod sync;
mod view;

pub use overview::Overview;
pub use sync::{ScrollChange, ScrollState, ScrollSync, Source};
pub use view::VirtualStats;

use crate::compose::region;
use guiraffe_core::Orientation;
use guiraffe_geometry::extent::Extents;
use guiraffe_gpui::Refineable as _;
use guiraffe_gpui::{
    AnyElement, App, AppContext as _, ElementId, Entity, IntoElement, RenderOnce, StyleRefinement,
    Styled, Window,
};
use std::rc::Rc;
use view::{BuildFn, Config, KeyFn, VirtualView};

const DEFAULT_OVERSCAN: usize = 2;

/// The container entity for `id` under the current element, created or
/// reconfigured. Not observed by the host: notifying it never renders the
/// host.
fn mount(id: ElementId, config: Config, window: &mut Window, cx: &mut App) -> Entity<VirtualView> {
    window.with_global_id(id, |global_id, window| {
        window.with_element_state(global_id, |state: Option<Entity<VirtualView>>, _| {
            let view = match state {
                Some(view) => {
                    view.update(cx, |v, cx| v.configure(config, cx));
                    view
                }
                None => cx.new(|cx| VirtualView::new(config, cx)),
            };
            (view.clone(), view)
        })
    })
}

/// A 1-D virtualised list of variable-size items along an orientation
/// (vertical by default): rows of a track list, columns of a mixer.
///
/// Only the items in view (plus [`overscan`](Self::overscan) each side) are
/// built, each as a cached view. Scrolling renders the list alone: built
/// items move without rendering, and only items that come into view are
/// built. The host is never rendered for a scroll.
///
/// The builder is called for an item when it comes into view, or for every
/// built item when [`revision`](Self::revision) changes. To update one item,
/// notify an entity its builder reads (put that item's state in a view and
/// return `region(&view)`), or bump the revision.
///
/// ```ignore
/// let scroll = ScrollSync::new(cx);
/// let rows = Rc::new(Extents::new(tracks.iter().map(|t| t.height)));
/// h_flex()
///     .child(VirtualList::new("headers", &scroll, rows.clone()).item(header))
///     .child(VirtualList::new("lanes", &scroll, rows).item(lane))
/// ```
#[derive(guiraffe_gpui::IntoElement)]
pub struct VirtualList {
    id: ElementId,
    sync: ScrollSync,
    extents: Rc<Extents>,
    orientation: Orientation,
    overscan: usize,
    build: Option<BuildFn>,
    key: Option<Rc<dyn Fn(usize) -> u64>>,
    revision: u64,
    probe: Option<VirtualProbe>,
    style: StyleRefinement,
}

impl VirtualList {
    /// A list scrolled by `scroll`, one item per entry of `extents`. `id`
    /// must be unique among siblings and stable across renders.
    pub fn new(id: impl Into<ElementId>, scroll: &ScrollSync, extents: Rc<Extents>) -> Self {
        Self {
            id: id.into(),
            sync: scroll.clone(),
            extents,
            orientation: Orientation::Vertical,
            overscan: DEFAULT_OVERSCAN,
            build: None,
            key: None,
            revision: 0,
            probe: None,
            style: StyleRefinement::default(),
        }
    }

    /// The axis items are laid out along. Default vertical.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Items built past each edge of the view. Default 2.
    pub fn overscan(mut self, items: usize) -> Self {
        self.overscan = items;
        self
    }

    /// Builds item `i`, filling the bounds the list gives it. Called only for
    /// items newly in view, or all built ones on a new revision.
    pub fn item(
        mut self,
        f: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.build = Some(Rc::new(move |i, _, window, cx| f(i, window, cx)));
        self
    }

    /// A stable key per index, so a reorder keeps built items. Default: the
    /// index.
    pub fn key(mut self, f: impl Fn(usize) -> u64 + 'static) -> Self {
        self.key = Some(Rc::new(f));
        self
    }

    /// Rebuilds every built item when this changes (the data they show
    /// changed without their keys changing).
    pub fn revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    /// Reports the list's counters to `probe`.
    pub fn probe(mut self, probe: &VirtualProbe) -> Self {
        self.probe = Some(probe.clone());
        self
    }
}

impl Styled for VirtualList {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn empty_build() -> BuildFn {
    Rc::new(|_, _, _, _| guiraffe_gpui::Empty.into_any_element())
}

impl RenderOnce for VirtualList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (rows, cols) = match self.orientation {
            Orientation::Vertical => (Some(self.extents), None),
            Orientation::Horizontal => (None, Some(self.extents)),
        };
        let vertical = self.orientation == Orientation::Vertical;
        let key: KeyFn = match self.key {
            Some(k) => Rc::new(move |r, c| k(if vertical { r } else { c })),
            None => Rc::new(move |r, c| (if vertical { r } else { c }) as u64),
        };
        let build: BuildFn = match self.build {
            Some(b) => Rc::new(move |r, c, w, cx| b(if vertical { r } else { c }, 0, w, cx)),
            None => empty_build(),
        };
        let config = Config {
            sync: self.sync,
            rows,
            cols,
            frozen: (0, 0),
            overscan: self.overscan,
            build,
            key,
            revision: self.revision,
            probe: self.probe,
        };
        let view = mount(self.id, config, window, cx);
        let mut element = region(&view).size_full();
        element.style().refine(&self.style);
        element
    }
}

/// A 2-D virtualised grid: rows x columns, variable sizes on both, with
/// frozen leading rows and columns (headers) that scroll on one axis only.
/// The same rules as [`VirtualList`]: a scroll renders the grid alone and
/// builds only the cells that came into view. Frozen cells are drawn over the
/// body, so give them a background.
#[derive(guiraffe_gpui::IntoElement)]
pub struct VirtualGrid {
    id: ElementId,
    sync: ScrollSync,
    rows: Rc<Extents>,
    cols: Rc<Extents>,
    frozen: (usize, usize),
    overscan: usize,
    build: Option<BuildFn>,
    key: Option<KeyFn>,
    revision: u64,
    probe: Option<VirtualProbe>,
    style: StyleRefinement,
}

impl VirtualGrid {
    /// A grid scrolled by `scroll` on both axes.
    pub fn new(
        id: impl Into<ElementId>,
        scroll: &ScrollSync,
        rows: Rc<Extents>,
        cols: Rc<Extents>,
    ) -> Self {
        Self {
            id: id.into(),
            sync: scroll.clone(),
            rows,
            cols,
            frozen: (0, 0),
            overscan: DEFAULT_OVERSCAN,
            build: None,
            key: None,
            revision: 0,
            probe: None,
            style: StyleRefinement::default(),
        }
    }

    /// Builds the cell at `(row, col)`, filling its bounds.
    pub fn cell(
        mut self,
        f: impl Fn(usize, usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.build = Some(Rc::new(f));
        self
    }

    /// Leading rows that do not scroll vertically and columns that do not
    /// scroll horizontally.
    pub fn frozen(mut self, rows: usize, cols: usize) -> Self {
        self.frozen = (rows, cols);
        self
    }

    /// Rows and columns built past each edge of the view. Default 2.
    pub fn overscan(mut self, items: usize) -> Self {
        self.overscan = items;
        self
    }

    /// A stable key per cell. Default: `row << 32 | col`.
    pub fn key(mut self, f: impl Fn(usize, usize) -> u64 + 'static) -> Self {
        self.key = Some(Rc::new(f));
        self
    }

    /// Rebuilds every built cell when this changes.
    pub fn revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    /// Reports the grid's counters to `probe`.
    pub fn probe(mut self, probe: &VirtualProbe) -> Self {
        self.probe = Some(probe.clone());
        self
    }
}

impl Styled for VirtualGrid {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for VirtualGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let config = Config {
            sync: self.sync,
            rows: Some(self.rows),
            cols: Some(self.cols),
            frozen: self.frozen,
            overscan: self.overscan,
            build: self.build.unwrap_or_else(empty_build),
            key: self
                .key
                .unwrap_or_else(|| Rc::new(|r, c| ((r as u64) << 32) | (c as u64 & 0xffff_ffff))),
            revision: self.revision,
            probe: self.probe,
        };
        let view = mount(self.id, config, window, cx);
        let mut element = region(&view).size_full();
        element.style().refine(&self.style);
        element
    }
}

/// Reads a container's counters (renders, items built, items live), for
/// tests and benches: pass it to [`VirtualList::probe`] or
/// [`VirtualGrid::probe`].
#[derive(Clone, Default)]
pub struct VirtualProbe(Rc<std::cell::Cell<VirtualStats>>);

impl VirtualProbe {
    /// A probe reading zeros until attached.
    pub fn new() -> Self {
        Self::default()
    }

    /// The counters as of the container's last render.
    pub fn get(&self) -> VirtualStats {
        self.0.get()
    }

    pub(crate) fn set(&self, stats: VirtualStats) {
        self.0.set(stats);
    }
}
