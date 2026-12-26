//! The windowed rows of a [`List`](super::List): an element that draws the rows in view with the
//! list's own row renderer and scrolls through GPUI's [`ScrollHandle`].
//!
//! [`guiraffe_layout::VirtualList`] keeps a cached view per row and draws one only when told it
//! changed. A list's rows come from its delegate, which any render of the list may have changed,
//! and a select menu is as tall as its rows on its first frame, so the list draws its rows in its
//! own frame instead. Both window through [`Extents`].

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId,
    Hitbox, InspectorElementId, InteractiveElement, IntoElement, LayoutId, Pixels, ScrollHandle,
    ScrollStrategy, Size, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    div, point, px, size,
};
use guiraffe_geometry::extent::Extents;
pub(super) use guiraffe_gpui as gpui;
use guiraffe_gpui::InteractiveElementExt as _;

/// Where the rows are scrolled to, kept between frames.
#[derive(Clone, Default)]
pub(super) struct RowsScroll {
    pub(super) handle: ScrollHandle,
    pending: Rc<RefCell<Pending>>,
}

#[derive(Default)]
struct Pending {
    /// The row to bring into view at the next prepaint.
    row: Option<(usize, ScrollStrategy)>,
    /// The width the rows had in the last frame.
    width: Option<Pixels>,
}

impl RowsScroll {
    pub(super) fn scroll_to_row(&self, row: usize, strategy: ScrollStrategy) {
        self.pending.borrow_mut().row = Some((row, strategy));
    }
}

type RenderRows = Box<dyn Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>;

pub(super) struct Rows {
    id: ElementId,
    base: Stateful<Div>,
    scroll: RowsScroll,
    extents: Rc<Extents>,
    render: RenderRows,
    fit_rows: bool,
    measured_row: usize,
}

impl Rows {
    pub(super) fn new(
        id: impl Into<ElementId>,
        scroll: &RowsScroll,
        extents: Rc<Extents>,
        render: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        let id = id.into();
        Self {
            base: div()
                .id(id.clone())
                .size_full()
                .overflow_scroll()
                .lock_scroll_axis()
                .track_scroll(&scroll.handle),
            id,
            scroll: scroll.clone(),
            extents,
            render: Box::new(render),
            fit_rows: false,
            measured_row: 0,
        }
    }

    /// Be as tall as the rows where the parent leaves the height open.
    pub(super) fn fit_rows(mut self, fit: bool) -> Self {
        self.fit_rows = fit;
        self
    }

    /// The row whose width is the width of the content.
    pub(super) fn measured_row(mut self, row: usize) -> Self {
        self.measured_row = row;
        self
    }

    fn measure_width(&self, window: &mut Window, cx: &mut App) -> Pixels {
        let Some(last) = self.extents.len().checked_sub(1) else {
            return px(0.);
        };
        let row = self.measured_row.min(last);
        let Some(mut row) = (self.render)(row..row + 1, window, cx).pop() else {
            return px(0.);
        };
        // Measure at the last known width so relative widths and text truncation resolve as in
        // the drawn rows; an open width would turn one long line into a horizontal scroll range.
        let width = self
            .scroll
            .pending
            .borrow()
            .width
            .filter(|width| *width > px(0.));
        let available = size(
            width.map_or(AvailableSpace::MinContent, AvailableSpace::Definite),
            AvailableSpace::MinContent,
        );
        row.layout_as_root(available, window, cx).width
    }
}

impl Styled for Rows {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

/// The rows that cross `viewport`, plus one past its end.
fn rows_in(extents: &Extents, viewport: Range<f64>) -> Range<usize> {
    let len = extents.len();
    let first = extents.index_at(viewport.start.max(0.)).unwrap_or(len);
    let end = extents
        .index_at(viewport.end)
        .map_or(len, |row| (row + 2).min(len));
    first..end.max(first)
}

/// The scroll offset (zero or negative) that brings `row` into a viewport of `height`.
fn offset_showing(
    extents: &Extents,
    row: usize,
    strategy: ScrollStrategy,
    height: Pixels,
    offset: Pixels,
) -> Pixels {
    if row >= extents.len() {
        return offset;
    }
    let start = px(extents.start(row) as f32);
    let row_height = px(extents.size(row));
    match strategy {
        ScrollStrategy::Center => (height - row_height) / 2. - start,
        _ if start + offset < px(0.) => -start,
        _ if start + row_height + offset > height => height - start - row_height,
        _ => offset,
    }
}

pub(super) struct RowsLayout {
    rows: Vec<AnyElement>,
    content: Size<Pixels>,
}

impl IntoElement for Rows {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Rows {
    type RequestLayoutState = RowsLayout;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, RowsLayout) {
        let content = size(
            self.measure_width(window, cx),
            px(self.extents.total() as f32),
        );
        let fit_rows = self.fit_rows;
        let layout_id = self.base.interactivity().request_layout(
            global_id,
            inspector_id,
            window,
            cx,
            |style, window, cx| {
                window.with_text_style(style.text_style().cloned(), |window| {
                    if !fit_rows {
                        return window.request_layout(style, None, cx);
                    }
                    window.request_measured_layout(style, move |known, available, _, _| {
                        let fit = |known: Option<Pixels>, available, content| {
                            known.unwrap_or(match available {
                                AvailableSpace::Definite(length) => length,
                                AvailableSpace::MinContent | AvailableSpace::MaxContent => content,
                            })
                        };
                        size(
                            fit(known.width, available.width, content.width),
                            fit(known.height, available.height, content.height),
                        )
                    })
                })
            },
        );
        (
            layout_id,
            RowsLayout {
                rows: Vec::new(),
                content,
            },
        )
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut RowsLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        let style = self
            .base
            .interactivity()
            .compute_style(global_id, None, window, cx);
        let border = style.border_widths.to_pixels(window.rem_size());
        let padding = style
            .padding
            .to_pixels(bounds.size.into(), window.rem_size());
        let inner = Bounds::from_corners(
            bounds.origin + point(border.left + padding.left, border.top + padding.top),
            bounds.bottom_right()
                - point(border.right + padding.right, border.bottom + padding.bottom),
        );

        let handle = self.scroll.handle.clone();
        let mut offset = handle.offset();
        {
            let mut pending = self.scroll.pending.borrow_mut();
            pending.width = Some(inner.size.width);
            if let Some((row, strategy)) = pending.row.take() {
                offset.y =
                    offset_showing(&self.extents, row, strategy, inner.size.height, offset.y);
            }
        }
        offset = offset
            .max(&point(
                inner.size.width - layout.content.width,
                inner.size.height - layout.content.height,
            ))
            .min(&point(px(0.), px(0.)));
        if offset != handle.offset() {
            handle.set_offset(offset);
        }

        let (extents, render, rows) = (&self.extents, &self.render, &mut layout.rows);
        self.base.interactivity().prepaint(
            global_id,
            inspector_id,
            bounds,
            layout.content,
            window,
            cx,
            |_, _, hitbox, window, cx| {
                if extents.is_empty() {
                    return hitbox;
                }
                // A row under the leading padding is still in view.
                let top = f64::from(-offset.y);
                let viewport = top - f64::from(padding.top)..top + f64::from(inner.size.height);
                let visible = rows_in(extents, viewport);
                let built = render(visible.clone(), window, cx);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for (mut row, ix) in built.into_iter().zip(visible) {
                        let available = size(
                            AvailableSpace::Definite(inner.size.width),
                            AvailableSpace::Definite(px(extents.size(ix))),
                        );
                        row.layout_as_root(available, window, cx);
                        let top = px(extents.start(ix) as f32) + offset.y;
                        row.prepaint_at(inner.origin + point(offset.x, top), window, cx);
                        rows.push(row);
                    }
                });
                hitbox
            },
        )
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut RowsLayout,
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.base.interactivity().paint(
            global_id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |_, window, cx| {
                for row in &mut layout.rows {
                    row.paint(window, cx);
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::gpui::{
        self, Context, ParentElement as _, Render, TestAppContext, prelude::FluentBuilder as _,
    };
    use super::*;

    #[test]
    fn the_rows_in_view_are_drawn_with_one_past_the_end() {
        let rows = Extents::uniform(10, 20.);
        assert_eq!(rows_in(&rows, 0.0..60.0), 0..5);
        assert_eq!(rows_in(&rows, 50.0..110.0), 2..7);
        assert_eq!(rows_in(&rows, -4.0..60.0), 0..5);
        assert_eq!(rows_in(&rows, 150.0..210.0), 7..10);
        assert_eq!(rows_in(&rows, 0.0..500.0), 0..10);
        assert!(rows_in(&rows, 300.0..360.0).is_empty());
        assert!(rows_in(&Extents::default(), 0.0..60.0).is_empty());
        let uneven = Extents::new([10., 30., 5., 50.]);
        assert_eq!(rows_in(&uneven, 12.0..44.0), 1..4);
        assert_eq!(rows_in(&uneven, 45.0..50.0), 3..4);
    }

    #[test]
    fn a_row_is_brought_into_view_by_the_smallest_scroll_or_centred() {
        let rows = Extents::uniform(10, 20.);
        let show =
            |row, strategy, offset| offset_showing(&rows, row, strategy, px(60.), px(offset));
        assert_eq!(show(1, ScrollStrategy::Top, 0.), px(0.));
        assert_eq!(show(5, ScrollStrategy::Top, 0.), px(-60.));
        assert_eq!(show(1, ScrollStrategy::Top, -100.), px(-20.));
        assert_eq!(show(5, ScrollStrategy::Center, 0.), px(-80.));
        assert_eq!(show(99, ScrollStrategy::Top, -40.), px(-40.));
    }

    struct Fixture {
        scroll: RowsScroll,
        count: usize,
        fit: bool,
        drawn: Rc<RefCell<Range<usize>>>,
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let drawn = self.drawn.clone();
            div()
                .flex()
                .flex_col()
                .items_start()
                .w(px(60.))
                .child(
                    Rows::new(
                        "rows",
                        &self.scroll,
                        Rc::new(Extents::uniform(self.count, 20.)),
                        move |rows, _, _| {
                            *drawn.borrow_mut() = rows.clone();
                            rows.map(|_| div().w(px(30.)).h(px(20.)).into_any_element())
                                .collect()
                        },
                    )
                    .fit_rows(self.fit)
                    .w(px(60.))
                    .map(|rows| match self.fit {
                        true => rows.h_auto().max_h(px(60.)),
                        false => rows.h(px(60.)),
                    }),
                )
                .child(div().size(px(1.)).debug_selector(|| "after".into()))
        }
    }

    fn fixture(count: usize, fit: bool) -> Fixture {
        Fixture {
            scroll: RowsScroll::default(),
            count,
            fit,
            drawn: Rc::default(),
        }
    }

    #[gpui::test]
    fn a_pending_row_is_scrolled_to_and_drawn(cx: &mut TestAppContext) {
        let fixture = fixture(20, false);
        let (scroll, drawn) = (fixture.scroll.clone(), fixture.drawn.clone());
        let (_, cx) = cx.add_window_view(|_, _| fixture);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(*drawn.borrow(), 0..5);
        scroll.scroll_to_row(12, ScrollStrategy::Top);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert!(drawn.borrow().contains(&12));
        assert_eq!(scroll.handle.offset().y, px(-200.));
    }

    #[gpui::test]
    fn fitted_rows_are_as_tall_as_their_content_up_to_the_limit(cx: &mut TestAppContext) {
        for (count, height) in [(2, 40.), (20, 60.)] {
            let (_, cx) = cx.add_window_view(|_, _| fixture(count, true));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let after = cx.debug_bounds("after").expect("drawn below the rows");
            assert_eq!(after.top(), px(height));
        }
    }

    #[gpui::test]
    fn no_rows_are_asked_for_when_there_are_none(cx: &mut TestAppContext) {
        let fixture = fixture(0, false);
        let drawn = fixture.drawn.clone();
        *drawn.borrow_mut() = 7..9;
        let (_, cx) = cx.add_window_view(|_, _| fixture);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(*drawn.borrow(), 7..9);
    }
}
