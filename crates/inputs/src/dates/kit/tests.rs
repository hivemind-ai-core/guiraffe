mod common {
    //! Fixtures use the production window entry point with deterministic test bounds.
    use guiraffe_components::kit::base::Root;
    use guiraffe_gpui::{
        App, Bounds, Entity, Pixels, Point, Render, Size, TestAppContext, Window, WindowBounds,
        WindowHandle, WindowOptions,
    };

    pub fn open_window<V: Render>(
        cx: &mut TestAppContext,
        size: Option<Size<Pixels>>,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    ) -> (WindowHandle<Root>, Entity<V>) {
        cx.update(|cx| {
            let bounds = size
                .map(|size| Bounds {
                    origin: Point::default(),
                    size,
                })
                .unwrap_or_else(|| Bounds::maximized(None, cx));
            let (window, content) = guiraffe_components::kit::base::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                build,
            )
            .expect("open test window");
            (window.downcast::<Root>().expect("Base Root"), content)
        })
    }
}
use super::{
    date_picker::{DatePicker, DatePickerEvent, DatePickerState, DateRangePreset, DateTime},
    time_field::{HourCycle, TimePrecision},
};
use guiraffe_components::kit::Disableable;
use guiraffe_gpui::test::{TestAppContextExt, TestWindowExt};
use guiraffe_gpui::{
    AppContext, Context, ElementId, Entity, TestAppContext, Window, div, prelude::*, px, size,
};
use std::time::Duration;
struct Schedule {
    date: Entity<DatePickerState>,
    disabled: bool,
}
impl Render for Schedule {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(
            DatePicker::new(&self.date)
                .cleanable(true)
                .disabled(self.disabled)
                .presets(vec![DateRangePreset::single(
                    "Release day",
                    "2026-09-15".parse().unwrap(),
                )]),
        )
    }
}
#[guiraffe_gpui::test]
async fn date_picker_opens_selects_preset_clears_and_cancels(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut id: Option<ElementId> = None;
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(600.))), |window, cx| {
        cx.new(|cx| {
            let date = cx.new(|cx| DatePickerState::new(window, cx));
            id = Some(("date-picker", date.entity_id()).into());
            Schedule {
                date,
                disabled: false,
            }
        })
    });
    let id = id.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).expanded(), Some(false));
        window.click(id.clone(), cx);
        assert_eq!(window.find(id.clone()).expanded(), Some(true));
        let preset = window.find(("preset", 0usize)).bounds();
        assert!(preset.top() >= window.find(id.clone()).bounds().bottom());
        window.click(("preset", 0usize), cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.find(id.clone()).expanded() == Some(false)
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/15"));
        window.click(id.clone(), cx);
        window.click("calendar-next", cx);
        assert!(window.try_find("calendar-2026-09-16-0-2").is_none());
        window.click("calendar-prev", cx);
        assert_eq!(
            window.find("calendar-2026-09-16-0-2").label(),
            Some("2026-09-16")
        );
        window.click("calendar-2026-09-16-0-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/16"));
        // The clear action exists only when a date is actually selected.
        assert!(window.find("clean").visible());
        window.click("clean", cx);
        assert!(window.try_find("clean").is_none());
        assert_eq!(window.find(id.clone()).value(), None);
        window.click(id.clone(), cx);
        window.press("escape", cx);
        assert_eq!(window.find(id.clone()).expanded(), Some(false));
    })
    .unwrap();
}
#[guiraffe_gpui::test]
fn disabled_date_picker_does_not_open(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut id: Option<ElementId> = None;
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(600.))), |window, cx| {
        cx.new(|cx| {
            let date = cx.new(|cx| DatePickerState::new(window, cx));
            id = Some(("date-picker", date.entity_id()).into());
            Schedule {
                date,
                disabled: true,
            }
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id.clone().unwrap(), cx);
        assert_eq!(window.find(id.clone().unwrap()).expanded(), Some(false));
        assert!(window.try_find(("preset", 0usize)).is_none());
    })
    .unwrap();
}

struct TimedSchedule {
    date: Entity<DatePickerState>,
    changes: Vec<DateTime>,
    _subscription: guiraffe_gpui::Subscription,
}
impl TimedSchedule {
    fn new(date: Entity<DatePickerState>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.subscribe(&date, |this, _, event, _| match event {
            DatePickerEvent::Change(value) => this.changes.push(*value),
        });
        Self {
            date,
            changes: vec![],
            _subscription,
        }
    }
}
impl Render for TimedSchedule {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_4()
            .child(DatePicker::new(&self.date).number_of_months(2))
    }
}

fn at(value: &str) -> chrono::NaiveDateTime {
    chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").unwrap()
}

#[guiraffe_gpui::test]
fn date_time_picker_reports_each_edit_and_stays_open(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut id: Option<ElementId> = None;
    let (handle, view) = common::open_window(cx, Some(size(px(800.), px(600.))), |window, cx| {
        cx.new(|cx| {
            let date = cx.new(|cx| {
                let mut state =
                    DatePickerState::new(window, cx).time_precision(TimePrecision::Second);
                state.set_date_time(at("2026-09-15 08:00:00"), window, cx);
                state
            });
            id = Some(("date-picker", date.entity_id()).into());
            TimedSchedule::new(date, cx)
        })
    });
    let id = id.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/15 08:00:00"));
        window.click(id.clone(), cx);
        window.click("calendar-2026-09-16-0-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Picking a date keeps the popup open so the time can be edited next.
        assert_eq!(window.find(id.clone()).expanded(), Some(true));
        window.within("time").click("minute", cx);
        window.press("4", cx);
        window.press("5", cx);
        // The minute is complete, so the seconds segment is selected next.
        window.press("up", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/16 08:45:01"));
        // Clicking the selected day again confirms it and closes the popup.
        window.click("calendar-2026-09-16-0-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).expanded(), Some(false));
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.changes,
            [
                "2026-09-16 08:00:00",
                "2026-09-16 08:04:00",
                "2026-09-16 08:45:00",
                "2026-09-16 08:45:01",
            ]
            .map(|value| DateTime::Single(Some(at(value))))
        );
    });
}

#[guiraffe_gpui::test]
fn twelve_hour_picker_types_the_period(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut id: Option<ElementId> = None;
    let (handle, view) = common::open_window(cx, Some(size(px(800.), px(600.))), |window, cx| {
        cx.new(|cx| {
            let date = cx.new(|cx| {
                let mut state = DatePickerState::new(window, cx)
                    .time_precision(TimePrecision::Minute)
                    .hour_cycle(HourCycle::H12);
                state.set_date_time(at("2026-09-15 00:00:00"), window, cx);
                state
            });
            id = Some(("date-picker", date.entity_id()).into());
            TimedSchedule::new(date, cx)
        })
    });
    let id = id.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Midnight reads as 12 AM.
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/15 12:00 AM"));
        window.click(id.clone(), cx);
        window.within("time").click("hour", cx);
        for key in ["0", "9", "3", "0", "p"] {
            window.press(key, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id.clone()).value(), Some("2026/09/15 09:30 PM"));
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.changes.last(),
            Some(&DateTime::Single(Some(at("2026-09-15 21:30:00"))))
        );
    });
}

#[guiraffe_gpui::test]
fn range_picker_edits_dates_only(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut id: Option<ElementId> = None;
    let (handle, view) = common::open_window(cx, Some(size(px(800.), px(600.))), |window, cx| {
        cx.new(|cx| {
            let date = cx.new(|cx| {
                let mut state =
                    DatePickerState::range(window, cx).time_precision(TimePrecision::Minute);
                state.set_date_time(
                    (at("2026-09-15 09:00:00"), at("2026-09-15 18:00:00")),
                    window,
                    cx,
                );
                state
            });
            id = Some(("date-picker", date.entity_id()).into());
            TimedSchedule::new(date, cx)
        })
    });
    let id = id.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(id.clone()).value(),
            Some("2026/09/15 - 2026/09/15")
        );
        window.click(id.clone(), cx);
        assert!(window.try_find("time").is_none());
        window.click("calendar-2026-09-16-0-2", cx);
        window.click("calendar-2026-09-18-0-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // A complete range closes the popup, as in any date-only picker.
        assert_eq!(window.find(id.clone()).expanded(), Some(false));
    })
    .unwrap();
    view.read_with(cx, |view, _| {
        // The times set by the owner are kept.
        assert_eq!(
            view.changes,
            [DateTime::Range(
                Some(at("2026-09-16 09:00:00")),
                Some(at("2026-09-18 18:00:00"))
            )]
        );
    });
}

#[test]
fn ui_macro_uses_native_date_and_time_builder_methods() {
    use super::{
        date_picker::{DatePicker, DatePickerState},
        time_field::{TimeField, TimeFieldState},
    };
    use guiraffe_components::kit::Sizable;
    use guiraffe_macros::ui;

    fn example(date: &Entity<DatePickerState>, time: &Entity<TimeFieldState>) -> impl IntoElement {
        ui! {
            div {
                DatePicker(date) { placeholder: "Choose"; cleanable: true; appearance: false; number_of_months: 2; disabled: false }
                TimeField(time) { invalid: true; disabled: false; with_size: px(32.) }
            }
        }
    }
    let _ = example;
}
