//! A DAW-style browser panel: a sample library tree whose rows drag onto a track timeline,
//! with a ghost clip at the drop position, status icons per row and a host filter.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, Context, Entity, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use guiraffe_components::{SegmentedControl, SegmentedEvent};
use guiraffe_core::{GuiraffeTheme, Size};
use guiraffe_timeline::{
    TimeFormat, Track, TracksView,
    tracks_model::{SetTracks, TrackUpdate},
};
use guiraffe_tree::{Children, NodeId, RowFilter, TreeData, TreeList, TreeSource};

use crate::{catalog::Entry, events::EventLog};

pub fn entries() -> [Entry; 1] {
    [Entry {
        krate: "tree",
        name: "Browser panel",
        summary: "Drag a sample from the library onto a track: a ghost clip shows where it lands. Enter or double-click opens a row, right-click asks for its menu.",
        covers: &["TreeView"],
        demo: browser,
    }]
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
        // A "missing file" marker; a real browser shows several status icons here.
        let (_, _, missing) = sample(id)?;
        missing.then(|| div().child("⚠").into_any_element())
    }
}

/// The dragged payload: a sample's length.
struct Sample(f64);

struct Browser {
    tree: Entity<TreeList>,
    tracks: Entity<TracksView>,
    filter: Entity<SegmentedControl>,
    log: Entity<EventLog>,
    _subscription: gpui_kit::Subscription,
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
        view.set_snap(Some(0.5));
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
    filter.update(cx, |c, cx| c.set_size(Some(Size::Xs), cx));
    let log = EventLog::new(cx);
    EventLog::watch(&log, &tree, cx);
    cx.new(|cx| {
        let target = tree.clone();
        let subscription = cx.subscribe(&filter, move |_, _, event, cx| {
            let SegmentedEvent::Changed(choice) = event;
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
