//! Drops from other views: a `guiraffe_dnd` payload dragged over a lane shows a ghost clip
//! at the snapped drop position, and the host adds the clip when it is dropped (see
//! [`TracksView::set_external_drop`]).

use std::rc::Rc;

use guiraffe_dnd::{DropHover, DropTarget};
use guiraffe_gpui::{App, Bounds, Context, Div, Pixels, Point, Stateful, WeakEntity, Window};

use super::{TracksView, clip_rect};
use crate::{clips::Clip, tracks_model::TrackId};

/// Where an external drop would land.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalDropAt {
    pub track: TrackId,
    /// The row's display position.
    pub row: usize,
    /// The time under the pointer.
    pub time: f64,
    /// Where the clip would start: the time, snapped like a clip edit.
    pub start: f64,
}

/// The external drag over the lanes now, as [`TracksView::external_drop_preview`] reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalDropPreview {
    pub at: ExternalDropAt,
    /// The ghost clip's length in seconds, or `None` when the host refuses the drop here.
    pub length: Option<f64>,
}

/// The transfer a clip drag would drop, as [`TracksView::transfer_preview`] reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransferPreview<'a> {
    /// Where each dragged clip lands, sorted by target row, then start.
    pub targets: &'a [crate::tracks_model::TransferTarget],
    /// Whether the drop copies (Alt or Ctrl held) rather than moves.
    pub copy: bool,
}

/// A pending clip edge trim, as [`TracksView::trim_preview`] reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrimPreview {
    /// The clip being trimmed.
    pub clip: crate::tracks_model::ClipRef,
    /// The edge being dragged.
    pub edge: crate::clips::Edge,
    /// The clip's pending start, in seconds.
    pub start: f64,
    /// The clip's pending length, in seconds.
    pub len: f64,
}

/// The lanes element.
type Lanes = guiraffe_components::kit::base::ObservedElement<Stateful<Div>>;
type Attach = dyn Fn(Lanes, &WeakEntity<TracksView>) -> Lanes;

/// The view's external drop: the erased drop target and the live preview.
#[derive(Default)]
pub(super) struct External {
    attach: Option<Rc<Attach>>,
    hover: DropHover,
    preview: Option<ExternalDropPreview>,
}

impl External {
    /// Make the lanes' element a drop target, when an external drop is set.
    pub(super) fn attach(&self, element: Lanes, view: &WeakEntity<TracksView>) -> Lanes {
        match &self.attach {
            Some(attach) => attach(element, view),
            None => element,
        }
    }
}

/// The smallest ghost clip drawn, in seconds (a zero-length payload still shows).
const MIN_GHOST: f64 = 1e-6;

impl TracksView {
    /// Accept `guiraffe_dnd` payloads of type `T` dragged from other views (a browser row, a
    /// file) over a lane. `accept` is the drop filter: it gets the payload and where it would
    /// land, and returns the ghost clip's length in seconds, or `None` to refuse the drop
    /// there; it runs on every pointer move, so keep it cheap. While accepted, a dashed ghost
    /// clip shows at the snapped start in the lane under the pointer. On release `drop` gets
    /// the payload, the landing point and the length; the host adds the clip with its own
    /// store event. Replaces any earlier external drop.
    pub fn set_external_drop<T: 'static>(
        &mut self,
        accept: impl Fn(&T, &ExternalDropAt, &App) -> Option<f64> + 'static,
        drop: impl Fn(&T, &ExternalDropAt, f64, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let accept = Rc::new(accept);
        let drop = Rc::new(drop);
        let hover = self.external.hover.clone();
        self.external.attach = Some(Rc::new(move |element, view| {
            let (filter, hovering, dropping) = (view.clone(), view.clone(), view.clone());
            let (accept_hover, accept_drop) = (accept.clone(), accept.clone());
            let drop = drop.clone();
            DropTarget::attach_with_move(
                element,
                &hover,
                // Any row takes the hover, so a refused drop still previews; the host's
                // verdict is asked again on the drop.
                move |_: &T, position, cx| {
                    filter
                        .upgrade()
                        .and_then(|view| view.read(cx).external_drop_at(position, cx))
                        .is_some()
                },
                |style, _, _| style,
                move |hovered, cx| {
                    let Some(view) = hovering.upgrade() else {
                        return;
                    };
                    let next = hovered.and_then(|(payload, position)| {
                        let at = view.read(cx).external_drop_at(position, cx)?;
                        let length = accept_hover(payload, &at, cx).map(|l| l.max(MIN_GHOST));
                        Some(ExternalDropPreview { at, length })
                    });
                    if view.read(cx).external.preview != next {
                        view.update(cx, |this, cx| {
                            this.external.preview = next;
                            cx.notify();
                        });
                    }
                },
                move |payload, position, window, cx| {
                    let Some(at) = dropping
                        .upgrade()
                        .and_then(|view| view.read(cx).external_drop_at(position, cx))
                    else {
                        return;
                    };
                    if let Some(length) = accept_drop(payload, &at, cx) {
                        drop(payload, &at, length.max(MIN_GHOST), window, cx);
                    }
                },
            )
        }));
        cx.notify();
    }

    /// Stop accepting external drops.
    pub fn clear_external_drop(&mut self, cx: &mut Context<Self>) {
        if self.external.attach.take().is_some() || self.external.preview.take().is_some() {
            cx.notify();
        }
    }

    /// The external drag over the lanes now, if any (refused drops included).
    pub fn external_drop_preview(&self) -> Option<ExternalDropPreview> {
        self.external.preview
    }

    /// Where a drop at window position `position` would land: the row and time under it,
    /// with the start snapped. `None` outside the rows.
    pub fn external_drop_at(&self, position: Point<Pixels>, cx: &App) -> Option<ExternalDropAt> {
        let hit = self.hit_test(position, cx)?;
        Some(ExternalDropAt {
            track: hit.track,
            row: hit.row,
            time: hit.time,
            start: self.snapped(hit.time),
        })
    }

    /// The accepted ghost clip's rectangle (body origin `origin`, scrolled by `scroll`).
    pub(super) fn external_ghost(
        &self,
        origin: Point<Pixels>,
        scroll: f32,
    ) -> Option<Bounds<Pixels>> {
        let ExternalDropPreview { at, length } = self.external.preview?;
        let span = Clip {
            id: 0,
            start: at.start,
            len: length?,
            source_offset: 0.0,
        };
        Some(clip_rect(
            origin,
            &self.surface.axis,
            &span,
            self.layout.start(at.row) as f32 - scroll,
            self.layout.size(at.row),
        ))
    }
}
