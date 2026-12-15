//! The view behind [`VirtualList`](super::VirtualList) and
//! [`VirtualGrid`](super::VirtualGrid): one entity per container, one cached
//! view per built item.

use super::sync::{ScrollChange, ScrollSync, Source};
use crate::compose::region;
use guiraffe_gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, Styled as _, Subscription, Window, canvas,
    div, px, relative,
};
use guiraffe_core::Orientation;
use guiraffe_geometry::extent::{Extents, Scroll};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

pub(crate) type BuildFn = Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> AnyElement>;
pub(crate) type KeyFn = Rc<dyn Fn(usize, usize) -> u64>;

/// What a container shows; replaced on every render of its host.
pub(crate) struct Config {
    pub sync: ScrollSync,
    /// `None`: one item spans the axis (a vertical list has no columns).
    pub rows: Option<Rc<Extents>>,
    pub cols: Option<Rc<Extents>>,
    pub frozen: (usize, usize),
    pub overscan: usize,
    pub build: BuildFn,
    pub key: KeyFn,
    pub revision: u64,
    pub probe: Option<super::VirtualProbe>,
}

/// Version stamps of a config: a change re-renders the container.
#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    rows: Option<u64>,
    cols: Option<u64>,
    frozen: (usize, usize),
    overscan: usize,
    sync: guiraffe_gpui::EntityId,
}

impl Config {
    fn stamp(&self) -> Stamp {
        Stamp {
            rows: self.rows.as_ref().map(|e| e.version()),
            cols: self.cols.as_ref().map(|e| e.version()),
            frozen: self.frozen,
            overscan: self.overscan,
            sync: self.sync.entity().entity_id(),
        }
    }
}

/// One built item: renders by calling the container's current builder.
pub(crate) struct ItemView {
    cell: Rc<Cell<(usize, usize)>>,
    build: Rc<RefCell<BuildFn>>,
}

impl Render for ItemView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let build = self.build.borrow().clone();
        let (row, col) = self.cell.get();
        build(row, col, window, cx)
    }
}

struct Built {
    view: Entity<ItemView>,
    cell: Rc<Cell<(usize, usize)>>,
}

/// Counts for tests and benches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VirtualStats {
    /// Times the container rendered.
    pub renders: u64,
    /// Items built (newly revealed, or rebuilt for a new revision).
    pub items_built: u64,
    /// Items currently built.
    pub items_live: usize,
}

pub(crate) struct VirtualView {
    config: Config,
    stamp: Stamp,
    build: Rc<RefCell<BuildFn>>,
    items: HashMap<u64, Built>,
    /// Keys wanted this render; reused.
    wanted: Vec<u64>,
    /// The container's size, measured at prepaint.
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Body rows and columns built last render.
    built: (Range<usize>, Range<usize>),
    stats: VirtualStats,
    _scroll: Subscription,
}

fn listen(sync: &ScrollSync, cx: &mut Context<VirtualView>) -> Subscription {
    cx.subscribe(sync.entity(), |this, _, change: &ScrollChange, cx| {
        let reads_x = this.config.cols.is_some();
        let reads_y = this.config.rows.is_some();
        if (reads_x && change.moved_x) || (reads_y && change.moved_y) {
            cx.notify();
        }
    })
}

impl VirtualView {
    pub(crate) fn new(config: Config, cx: &mut Context<Self>) -> Self {
        let sub = listen(&config.sync, cx);
        Self {
            stamp: config.stamp(),
            build: Rc::new(RefCell::new(config.build.clone())),
            config,
            items: HashMap::new(),
            wanted: Vec::new(),
            measured: Rc::new(Cell::new(None)),
            built: (0..0, 0..0),
            stats: VirtualStats::default(),
            _scroll: sub,
        }
    }

    fn report(&self) {
        if let Some(probe) = &self.config.probe {
            probe.set(VirtualStats {
                items_live: self.items.len(),
                ..self.stats
            });
        }
    }

    /// Takes a new config from the host. Re-renders when what is shown
    /// changed; a new builder alone reaches built items without rebuilding
    /// them.
    pub(crate) fn configure(&mut self, config: Config, cx: &mut Context<Self>) {
        let stamp = config.stamp();
        if stamp.sync != self.stamp.sync {
            self._scroll = listen(&config.sync, cx);
        }
        let rebuild = config.revision != self.config.revision;
        *self.build.borrow_mut() = config.build.clone();
        self.config = config;
        if rebuild {
            for item in self.items.values() {
                item.view.update(cx, |_, cx| cx.notify());
            }
            self.stats.items_built += self.items.len() as u64;
        }
        if rebuild || stamp != self.stamp {
            self.stamp = stamp;
            self.built = (0..0, 0..0);
            cx.notify();
        }
        self.report();
    }

    fn span(&self, orientation: Orientation, window: &Window) -> f64 {
        let size = self
            .measured
            .get()
            .map_or_else(|| window.viewport_size(), |b| b.size);
        f64::from(match orientation {
            Orientation::Horizontal => size.width,
            Orientation::Vertical => size.height,
        })
    }
}

/// Body items of `extents` along an axis scrolled to `offset` over a span,
/// past `frozen` leading items: `(frozen items, body items)`. The body keeps
/// `built` while the visible items stay inside it, so scrolling within the
/// overscan builds nothing; otherwise it is the visible items widened by
/// `overscan`.
pub(crate) fn axis_ranges(
    extents: &Extents,
    frozen: usize,
    offset: f64,
    span: f64,
    overscan: usize,
    built: &Range<usize>,
) -> (Range<usize>, Range<usize>) {
    let frozen = frozen.min(extents.len());
    let head = extents.start(frozen);
    let visible = extents.range_in(offset + head, span - head, 0);
    let visible = visible.start.max(frozen)..visible.end.max(frozen);
    let inside = !built.is_empty()
        && built.start <= visible.start
        && visible.end <= built.end
        && built.end <= extents.len()
        // Not left over from a larger view (the first frame guesses the window).
        && built.start + 2 * overscan >= visible.start
        && built.end <= visible.end + 2 * overscan;
    if inside {
        return (0..frozen, built.clone());
    }
    let start = visible.start.saturating_sub(overscan).max(frozen);
    let end = visible
        .end
        .saturating_add(overscan)
        .min(extents.len())
        .max(start);
    (0..frozen, start..end)
}

impl Render for VirtualView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.stats.renders += 1;
        let sync = self.config.sync.clone();
        let (sx, sy) = (sync.x(cx), sync.y(cx));
        let overscan = self.config.overscan;
        let (fr, fc) = self.config.frozen;
        let span_x = self.span(Orientation::Horizontal, window);
        let span_y = self.span(Orientation::Vertical, window);
        let rows = self.config.rows.clone();
        let cols = self.config.cols.clone();
        let (frozen_rows, body_rows) = match &rows {
            Some(e) => axis_ranges(e, fr, sy.offset, span_y, overscan, &self.built.0),
            None => (0..0, 0..1),
        };
        let (frozen_cols, body_cols) = match &cols {
            Some(e) => axis_ranges(e, fc, sx.offset, span_x, overscan, &self.built.1),
            None => (0..0, 0..1),
        };

        self.built = (body_rows.clone(), body_cols.clone());
        // Paint order: body, frozen rows, frozen columns, the corner.
        let groups = [
            (body_rows.clone(), body_cols.clone()),
            (frozen_rows.clone(), body_cols),
            (body_rows, frozen_cols.clone()),
            (frozen_rows, frozen_cols),
        ];

        self.wanted.clear();
        let key = self.config.key.clone();
        for (rs, cs) in &groups {
            for r in rs.clone() {
                for c in cs.clone() {
                    self.wanted.push(key(r, c));
                }
            }
        }
        self.wanted.sort_unstable();
        let wanted = &self.wanted;
        self.items.retain(|k, _| wanted.binary_search(k).is_ok());

        let mut children: Vec<AnyElement> = Vec::with_capacity(self.wanted.len() + 1);
        let measured = self.measured.clone();
        let entity = cx.entity().downgrade();
        let (reads_x, reads_y) = (cols.is_some(), rows.is_some());
        let totals = (
            cols.as_ref().map_or(0.0, |e| e.total()),
            rows.as_ref().map_or(0.0, |e| e.total()),
        );
        let used = (span_x, span_y);
        let resize_sync = sync.clone();
        children.push(
            canvas(
                move |bounds, _, cx| {
                    let before = measured.replace(Some(bounds));
                    let size = (f64::from(bounds.size.width), f64::from(bounds.size.height));
                    let stale = (reads_x && size.0 != used.0) || (reads_y && size.1 != used.1);
                    let known = |s: Scroll, v: f64, t: f64| s.viewport == v && s.total == t;
                    let synced = (!reads_x || known(resize_sync.x(cx), size.0, totals.0))
                        && (!reads_y || known(resize_sync.y(cx), size.1, totals.1));
                    if before == Some(bounds) && !stale && synced {
                        return;
                    }
                    let sync = resize_sync.clone();
                    let entity = entity.clone();
                    cx.defer(move |cx| {
                        if reads_x {
                            sync.resize_axis(Orientation::Horizontal, size.0, totals.0, cx);
                        }
                        if reads_y {
                            sync.resize_axis(Orientation::Vertical, size.1, totals.1, cx);
                        }
                        if stale {
                            let _ = entity.update(cx, |_, cx| cx.notify());
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
            .into_any_element(),
        );

        let scale = f64::from(window.scale_factor());
        for (rs, cs) in groups {
            for r in rs {
                for c in cs.clone() {
                    let k = key(r, c);
                    let built = match self.items.get(&k) {
                        Some(b) => {
                            b.cell.set((r, c));
                            &b.view
                        }
                        None => {
                            let cell = Rc::new(Cell::new((r, c)));
                            let build = self.build.clone();
                            let view = cx.new(|_| ItemView {
                                cell: cell.clone(),
                                build,
                            });
                            self.stats.items_built += 1;
                            &self.items.entry(k).or_insert(Built { view, cell }).view
                        }
                    };
                    let mut item = region(built).movable().absolute();
                    match &rows {
                        Some(e) => {
                            let scrolled = if r < fr { 0.0 } else { sy.offset };
                            item = item
                                .top(px(snap(e.start(r) - scrolled, scale)))
                                .h(px(e.size(r)));
                        }
                        None => item = item.top_0().h(relative(1.)),
                    }
                    match &cols {
                        Some(e) => {
                            let scrolled = if c < fc { 0.0 } else { sx.offset };
                            item = item
                                .left(px(snap(e.start(c) - scrolled, scale)))
                                .w(px(e.size(c)));
                        }
                        None => item = item.left_0().w(relative(1.)),
                    }
                    children.push(item.into_any_element());
                }
            }
        }

        self.report();
        let wheel_sync = sync;
        div()
            .id("virtual")
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll(move |event, _, cx| {
                let line = wheel_sync.physics(cx).line;
                let d = event.delta.pixel_delta(px(line as f32));
                let dx = if reads_x { -f64::from(d.x) } else { 0.0 };
                let dy = if reads_y { -f64::from(d.y) } else { 0.0 };
                if wheel_sync.scroll_by(dx, dy, Source::Wheel, cx) {
                    cx.stop_propagation();
                }
            })
            .children(children)
    }
}

/// `at` rounded to whole device pixels, so a moved item is drawn from its
/// copy (a fractional move builds it again).
fn snap(at: f64, scale: f64) -> f32 {
    if scale > 0.0 {
        ((at * scale).round() / scale) as f32
    } else {
        at as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_range_holds_while_the_view_stays_inside_it() {
        let e = Extents::uniform(1000, 10.0);
        let (_, first) = axis_ranges(&e, 0, 0.0, 100.0, 2, &(0..0));
        assert_eq!(first, 0..12);
        let (_, held) = axis_ranges(&e, 0, 15.0, 100.0, 2, &first);
        assert_eq!(held, first, "scrolling inside the overscan keeps it");
        let (_, moved) = axis_ranges(&e, 0, 25.0, 100.0, 2, &first);
        assert_eq!(moved, 0..15);
        let (frozen, body) = axis_ranges(&e, 1, 0.0, 100.0, 0, &(0..0));
        assert_eq!((frozen, body), (0..1, 1..10));
        let (_, shrunk) = axis_ranges(&e, 0, 0.0, 100.0, 2, &(0..200));
        assert_eq!(shrunk, 0..12, "a range built for a larger view is dropped");
    }
}
