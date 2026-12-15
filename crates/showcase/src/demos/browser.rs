//! A DAW-style browser panel: a sample library tree whose rows drag onto a track timeline,
//! with a ghost clip at the drop position, status icons per row and a host filter.

use std::rc::Rc;

use guiraffe_components::{SegmentedControl, SegmentedEvent};
use guiraffe_core::{ColorName, GuiraffeTheme, Size};
use guiraffe_gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{
    NoteThumbnail, ThumbNote, Track, TracksView, WaveformThumbnail,
    tracks_model::{SetTracks, TrackUpdate},
};
use guiraffe_tree::{Children, NodeId, RowFilter, TreeData, TreeList, TreeSource};

use crate::{catalog::Entry, events::EventLog};

pub fn entries() -> [Entry; 2] {
    [
        Entry {
            krate: "tree",
            name: "Browser panel",
            summary: "Drag a sample from the library onto a track: a ghost clip shows where it lands. Enter or double-click opens a row; right-click, Shift+F10 or the Menu key asks for its menu.",
            covers: &["TreeView"],
            demo: browser,
        },
        Entry {
            krate: "timeline",
            name: "Row thumbnails",
            summary: "Waveform and note previews for browser rows and clip lists, fitted to any size.",
            covers: &["WaveformThumbnail", "NoteThumbnail"],
            demo: thumbnails,
        },
    ]
}

/// A decaying test tone's peaks: `count` pairs, louder for a longer sample.
fn peaks(seed: f64, count: usize) -> Vec<(f32, f32)> {
    (0..count)
        .map(|i| {
            let t = i as f64 / count as f64;
            let level = ((t * seed * 7.0).sin().abs() * (1.0 - t).powf(1.5)) as f32;
            (-level * 0.9, level)
        })
        .collect()
}

fn melody() -> Vec<ThumbNote> {
    [
        (0.0, 60),
        (0.5, 64),
        (1.0, 67),
        (1.5, 72),
        (2.0, 67),
        (3.0, 64),
    ]
    .into_iter()
    .map(|(start, pitch)| ThumbNote {
        start,
        len: 0.45,
        pitch,
    })
    .collect()
}

fn thumbnails(_: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| crate::catalog::Stateless(thumbnail_rows)).into()
}

fn thumbnail_rows(_: &mut Window, _: &mut App) -> AnyElement {
    let row = |label: &'static str, preview: AnyElement| {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(120.)).child(label))
            .child(preview)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(row(
            "kick.wav",
            WaveformThumbnail::new(peaks(1.0, 256)).into_any_element(),
        ))
        .child(row(
            "pad.wav (teal, 160 × 32)",
            WaveformThumbnail::new(peaks(4.0, 64))
                .color(ColorName::Teal)
                .w(px(160.))
                .h(px(32.))
                .into_any_element(),
        ))
        .child(row(
            "lead.mid",
            NoteThumbnail::new(melody()).into_any_element(),
        ))
        .child(row(
            "lead.mid in a 4 s clip",
            NoteThumbnail::new(melody())
                .span(0.0..4.0)
                .color(ColorName::Grape)
                .w(px(160.))
                .h(px(32.))
                .into_any_element(),
        ))
        .into_any_element()
}

/// Folders 0 and 1; samples 2.. with their length in seconds.
const SAMPLES: [(&str, f64, bool); 5] = [
    ("kick.wav", 0.5, false),
    ("snare.wav", 0.5, false),
    ("pad.wav", 4.0, false),
    ("riser.wav", 2.0, true),
    ("vox.wav", 3.0, false),
];

struct Library;
impl TreeSource for Library {
    fn roots(&self) -> &[NodeId] {
        &[0, 1]
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        match id {
            0 => Children::Ready(&[2, 3]),
            1 => Children::Ready(&[4, 5, 6]),
            _ => Children::Ready(&[]),
        }
    }
    fn label(&self, id: NodeId) -> &str {
        match id {
            0 => "Drums",
            1 => "Textures",
            _ => sample(id).map_or("", |s| s.0),
        }
    }
}

fn sample(id: NodeId) -> Option<(&'static str, f64, bool)> {
    SAMPLES
        .get(usize::try_from(id).ok()?.checked_sub(2)?)
        .copied()
}

impl TreeData for Library {
    fn badge(&self, id: NodeId) -> Option<&str> {
        sample(id).map(|_| "wav")
    }
    fn trailing_element(&self, id: NodeId) -> Option<AnyElement> {
        // A waveform preview and a "missing file" marker; a real browser shows several
        // status icons here.
        let (_, length, missing) = sample(id)?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    WaveformThumbnail::new(peaks(length, 64))
                        .w(px(48.))
                        .h(px(16.)),
                )
                .children(missing.then(|| div().child("⚠")))
                .into_any_element(),
        )
    }
}

/// The dragged payload: a sample's length.
struct Sample(f64);

struct Browser {
    tree: Entity<TreeList>,
    tracks: Entity<TracksView>,
    filter: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    _subscription: guiraffe_gpui::Subscription,
}

fn browser(_: &mut Window, cx: &mut App) -> AnyView {
    let tree = cx.new(|cx| {
        let mut tree = TreeList::new(Rc::new(Library), cx)
            .focusable(true)
            .row_drag(|id, _| sample(id).map(|(_, length, _)| Sample(length)));
        tree.set_expanded(0, true, cx);
        tree.set_expanded(1, true, cx);
        tree
    });
    let tracks = TracksView::new(
        vec![
            ("Drums".into(), Track::default()),
            ("Pads".into(), Track::default()),
        ],
        TimeFormat::Seconds,
        16.0,
        cx,
    );
    let status = tree.read(cx).row_drag_status();
    let target = tracks.downgrade();
    tracks.update(cx, |view, cx| {
        view.set_snap(guiraffe_geometry::snap::Snap::every(0.5));
        view.set_external_drop::<Sample>(
            move |sample, at, _| {
                if let Some(status) = &status {
                    status.set(
                        format!("Add at {:.1} s", at.start),
                        guiraffe_dnd::GhostTone::Neutral,
                    );
                }
                Some(sample.0)
            },
            move |_, at, length, _, cx| {
                let Some(view) = target.upgrade() else {
                    return;
                };
                let store = view.read(cx).store().clone();
                let rows: Vec<TrackUpdate> = view
                    .read(cx)
                    .tracks(cx)
                    .iter()
                    .map(|row| {
                        let mut track = row.track.clone();
                        if row.id == at.track {
                            track.insert(at.start, length);
                        }
                        TrackUpdate::new(row.id, row.name.clone(), track)
                    })
                    .collect();
                store.dispatch_now(SetTracks(rows), cx);
            },
            cx,
        );
    });
    let filter = SegmentedControl::new(["All", "Drums only", "Long"], cx);
    filter.update(cx, |c, cx| c.update_style(|s| s.size = Some(Size::Xs), cx));
    let log = EventLog::new(cx);
    EventLog::watch(&log, &tree, cx);
    cx.new(|cx| {
        let target = tree.clone();
        let subscription = cx.subscribe(&filter, move |_, _, event, cx| {
            let SegmentedEvent::Selected { index: choice, .. } = event else {
                return;
            };
            let rows: Option<RowFilter> = match choice {
                1 => Some(Rc::new(|id| matches!(id, 2 | 3))),
                2 => Some(Rc::new(|id| sample(id).is_some_and(|s| s.1 >= 2.0))),
                _ => None,
            };
            target.update(cx, |tree, cx| tree.set_filter(rows, true, cx));
        });
        Browser {
            tree,
            tracks,
            filter,
            log,
            _subscription: subscription,
        }
    })
    .into()
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = GuiraffeTheme::global(cx).surfaces().border.to_hsla();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.filter.clone())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .h(px(300.))
                    .child(
                        div()
                            .w(px(240.))
                            .flex_none()
                            .border_1()
                            .border_color(border)
                            .child(self.tree.clone()),
                    )
                    .child(div().flex_1().child(self.tracks.clone())),
            )
            .child(self.log.clone())
    }
}
