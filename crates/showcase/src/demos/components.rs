//! guiraffe-components: typography, surfaces, icons, feedback.

use gpui_kit::{
    AnyView, App, AppContext, Entity, FontWeight, IntoElement, ParentElement, Styled, Window,
    assets::IconName, div, px,
};
use guiraffe_components::*;
use guiraffe_core::{ColorName, Size, Variant};

use super::{column, example};
use crate::catalog::{Entry, stateless};
use crate::events::EventLog;
use crate::knobs::{
    Knob, KnobValues, SIZE_NAMES, playground_with, playground_with_update, with_knobs,
};
use gpui_kit::AnyElement;

const VARIANTS: [Variant; 5] = [
    Variant::Filled,
    Variant::Light,
    Variant::Outline,
    Variant::Subtle,
    Variant::Default,
];

pub fn entries() -> Vec<Entry> {
    vec![
        Entry {
            krate: "components",
            name: "Accordion",
            summary: "Disclosure panels with configurable surfaces and chevrons.",
            covers: &["Disclosure"],
            demo: accordion,
        },
        Entry {
            krate: "components",
            name: "ExpandingList",
            summary: "Elevated cards open in place with spring motion.",
            covers: &["Disclosure"],
            demo: expanding_list,
        },
        Entry {
            krate: "components",
            name: "SpeedDial",
            summary: "Staggered actions in linear and radial arrangements.",
            covers: &["SpeedDial"],
            demo: speed_dial,
        },
        Entry {
            krate: "components",
            name: "Typography",
            summary: "Text and Title follow the theme's type scale; sizes come from context unless overridden.",
            covers: &["Text", "Title"],
            demo: typography,
        },
        Entry {
            krate: "components",
            name: "Highlight & Mark",
            summary: "Highlight search terms inside text; Mark a span.",
            covers: &["Highlight", "Mark"],
            demo: highlight,
        },
        Entry {
            krate: "components",
            name: "Paper & Card",
            summary: "Surfaces with theme shadows, radius and borders; Card sections bleed to the edge.",
            covers: &["Paper", "Card", "CardSection"],
            demo: surfaces,
        },
        Entry {
            krate: "components",
            name: "Blockquote",
            summary: "Quoted text with an accent bar and optional citation.",
            covers: &["Blockquote"],
            demo: blockquote,
        },
        Entry {
            krate: "components",
            name: "ThemeIcon & ActionIcon",
            summary: "Icon tiles and icon buttons in every variant and color.",
            covers: &["ThemeIcon", "ActionIcon"],
            demo: icons,
        },
        Entry {
            krate: "components",
            name: "Indicator & Pill",
            summary: "Badges pinned to a corner; removable pills.",
            covers: &["Indicator", "Pill"],
            demo: indicator,
        },
        Entry {
            krate: "components",
            name: "StepGrid",
            summary: "Step sequencer cells: levels, accents, probability, ratchets, polymeter rows.",
            covers: &["StepGrid"],
            demo: step_grid,
        },
        Entry {
            krate: "components",
            name: "Meter",
            summary: "Peak, RMS, hold and clip latch; gain reduction; stereo; LUFS; MeterBank with a shared dB scale and its placed cells for mixers.",
            covers: &["MeterBank", "MeterScale"],
            demo: meter,
        },
        Entry {
            krate: "components",
            name: "Overflow toolbar",
            summary: "A toolbar row that moves buttons that don't fit into a trailing \"…\" menu; resize-only changes re-render nothing.",
            covers: &["Strip"],
            demo: overflow_toolbar,
        },
        Entry {
            krate: "components",
            name: "RingProgress",
            summary: "Multi-section ring with a center label.",
            covers: &["RingProgress"],
            demo: ring,
        },
        Entry {
            krate: "components",
            name: "Panel controls",
            summary: "Workstation panels on the bus: grid resolution cycle, icon and latched buttons, M / S / R toggle chips, a vertical fader, meters that fill their container.",
            covers: &["ToggleControl", "CycleControl"],
            demo: panel_controls,
        },
        Entry {
            krate: "components",
            name: "Knob & NumberField",
            summary: "Parameter controls over a shared value mapping: log Hz, bipolar pan, modulation range, typed entry with units.",
            covers: &["ValueControl"],
            demo: knobs_demo,
        },
        Entry {
            krate: "components",
            name: "XyPad",
            summary: "Two-axis puck control: grid snap, Shift for fine, double-click reset, arrow nudges, per-axis bind targets, modulation region and live trail.",
            covers: &["XyPadControl"],
            demo: xy_pad_demo,
        },
        Entry {
            krate: "components",
            name: "SegmentedControl",
            summary: "One selection strip for tabs, segmented controls and single-select chips: a preset switcher over one SegmentedStyle; icons, badges, closable items, vertical strips.",
            covers: &["SegmentedControl"],
            demo: segmented,
        },
    ]
}

fn typography(window: &mut Window, cx: &mut App) -> AnyView {
    with_knobs(
        "Live Text",
        &[
            Knob::size(),
            Knob::color(),
            Knob::new("Weight", &["normal", "medium", "bold"]),
            Knob::toggle("Dimmed"),
            Knob::toggle("Truncate"),
        ],
        typography_live,
        |_, _| {
            column([
                example(
                    "Title orders 1–6",
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .children((1..=6).map(|o| Title::new(format!("Title order {o}")).order(o))),
                ),
                example(
                    "Text sizes, color, dimmed",
                    div().flex().flex_col().gap(px(4.)).children(
                        [Size::Xs, Size::Sm, Size::Md, Size::Lg, Size::Xl]
                            .map(|s| Text::new(format!("{s:?}: the quick brown giraffe")).size(s)),
                    ),
                ),
            ])
        },
        window,
        cx,
    )
}

fn typography_live(v: &KnobValues, _: &mut Window, _: &mut App) -> AnyElement {
    let weight = v
        .pick(
            2,
            &[FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::BOLD],
        )
        .unwrap_or_default();
    let mut text = Text::new("Release 0.1 ships native charts, flow graphs and a data grid.")
        .size(v.size(0))
        .fw(weight)
        .dimmed(v.on(3))
        .truncate(v.on(4));
    if let Some(c) = v.color(1) {
        text = text.color(c);
    }
    div().w(px(360.)).child(text).into_any_element()
}

fn highlight(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            column([
                example(
                    "Highlight terms",
                    Highlight::new("Fast, fluid and beautiful native interfaces")
                        .term("fluid")
                        .term("native"),
                ),
                example(
                    "Mark",
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(Text::new("Press"))
                        .child(Mark::new("Ctrl+K"))
                        .child(Text::new("to search")),
                ),
            ])
        },
        cx,
    )
}

fn surfaces(window: &mut Window, cx: &mut App) -> AnyView {
    with_knobs(
        "Live Paper",
        &[
            Knob::new("Shadow", SIZE_NAMES).default(2),
            Knob::radius(),
            Knob::new("Padding", SIZE_NAMES).default(3),
            Knob::toggle("Border"),
        ],
        surfaces_live,
        |_, _| {
            column([
                example(
                    "Paper shadows",
                    div().flex().gap(px(16.)).children(
                        [Size::Xs, Size::Sm, Size::Md, Size::Lg, Size::Xl].map(|s| {
                            Paper::new()
                                .shadow(s)
                                .p(Size::Md)
                                .child(Text::new(format!("{s:?}")).size(Size::Sm))
                        }),
                    ),
                ),
                example(
                    "Surface ladder: body, raised and a sunken well (Paper::surface)",
                    div().flex().gap(px(16.)).children(
                        [
                            (guiraffe_core::SurfaceKind::Body, "Body"),
                            (guiraffe_core::SurfaceKind::Raised, "Raised"),
                            (guiraffe_core::SurfaceKind::Sunken, "Sunken well"),
                        ]
                        .map(|(kind, label)| {
                            Paper::new()
                                .surface(kind)
                                .with_border(kind == guiraffe_core::SurfaceKind::Body)
                                .p(Size::Md)
                                .child(Text::new(label).size(Size::Sm))
                        }),
                    ),
                ),
                example(
                    "Paper p_0: flush content",
                    div().w(px(320.)).child(
                        Paper::new()
                            .with_border(true)
                            .p_0()
                            .child(div().h(px(56.)).bg(ColorName::Teal.shade(1).to_hsla())),
                    ),
                ),
                example(
                    "Card with sections",
                    div().w(px(320.)).child(
                        Card::new()
                            .with_border(true)
                            .section(
                                CardSection::new()
                                    .with_border(true)
                                    .child(div().h(px(80.)).bg(ColorName::Blue.shade(1).to_hsla())),
                            )
                            .child(Title::new("Norway fjord adventures").order(4))
                            .child(
                                Text::new("Explore the fjords with a guided tour.")
                                    .size(Size::Sm)
                                    .dimmed(true),
                            ),
                    ),
                ),
            ])
        },
        window,
        cx,
    )
}

fn surfaces_live(v: &KnobValues, _: &mut Window, _: &mut App) -> AnyElement {
    div()
        .w(px(360.))
        .child(
            Paper::new()
                .shadow(v.size(0))
                .radius(v.size(1))
                .p(v.size(2))
                .with_border(v.on(3))
                .child(Title::new("Quarterly report").order(4))
                .child(
                    Text::new("Revenue grew 14% on strong renewals.")
                        .size(Size::Sm)
                        .dimmed(true),
                ),
        )
        .into_any_element()
}

fn blockquote(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            column([example(
                "With citation",
                Blockquote::new().color(ColorName::Indigo).cite("– Antoine de Saint-Exupéry").child(Text::new("Perfection is achieved not when there is nothing more to add, but when there is nothing left to take away.")),
            )])
        },
        cx,
    )
}

fn icons(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Live ThemeIcon & ActionIcon",
        &[
            Knob::variant(),
            Knob::color(),
            Knob::size(),
            Knob::radius(),
            Knob::toggle("Disabled"),
            Knob::toggle("Loading"),
        ],
        |_, cx| EventLog::new(cx),
        |log, v, window, cx| {
            column([
                icons_live(v, log, window, cx),
                example(
                    "Variants",
                    div()
                        .flex()
                        .gap(px(12.))
                        .children(VARIANTS.iter().enumerate().map(|(i, v)| {
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(
                                    ThemeIcon::new(IconName::Sparkles)
                                        .variant(*v)
                                        .color(ColorName::Indigo),
                                )
                                .child(
                                    ActionIcon::new(("act", i), IconName::Heart)
                                        .variant(*v)
                                        .color(ColorName::Pink),
                                )
                        })),
                ),
                example(
                    "Sizes",
                    div().flex().items_center().gap(px(12.)).children(
                        [Size::Xs, Size::Sm, Size::Md, Size::Lg, Size::Xl].map(|s| {
                            ThemeIcon::new(IconName::Star)
                                .size(s)
                                .color(ColorName::Yellow)
                        }),
                    ),
                ),
                example("Close button", close_button("close")),
            ])
        },
        window,
        cx,
    )
}

fn icons_live(v: &KnobValues, log: &Entity<EventLog>, _: &mut Window, _: &mut App) -> AnyElement {
    let (l1, l2) = (log.clone(), log.clone());
    let color = v.color(1).unwrap_or(ColorName::Blue);
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            ThemeIcon::new(IconName::Sparkles)
                .variant(v.variant(0))
                .color(color)
                .size(v.size(2))
                .radius(v.size(3)),
        )
        .child(
            ActionIcon::new("live-act", IconName::Heart)
                .variant(v.variant(0))
                .color(color)
                .size(v.size(2))
                .label("Like")
                .disabled(v.on(4))
                .loading(v.on(5))
                .on_click(move |_, _, cx| EventLog::log(&l1, "Like · on_click", cx)),
        )
        .child(
            ActionIcon::new("live-act-focus", IconName::Bookmark)
                .variant(v.variant(0))
                .color(color)
                .size(v.size(2))
                .label("Save (focusable: Tab reaches it)")
                .focusable(true)
                .on_click(move |_, _, cx| EventLog::log(&l2, "Save · on_click", cx)),
        )
        .child(div().ml(px(16.)).child(log.clone()))
        .into_any_element()
}

fn indicator(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Live Indicator & Pill",
        &[
            Knob::color().default(4),
            Knob::new("Label", &["dot", "3", "99+"]).default(1),
        ],
        |_, cx| EventLog::new(cx),
        |log, v, _, _| {
            let mut ind = Indicator::new(ThemeIcon::new(IconName::Inbox).variant(Variant::Light))
                .color(v.color(0).unwrap_or(ColorName::Blue));
            if let Some(Some(l)) = v.pick(1, &[None, Some("3"), Some("99+")]) {
                ind = ind.label(l);
            }
            let pill = |id: &'static str, label: &'static str| {
                let log = log.clone();
                Pill::new(id, label).on_remove(move |id, _, cx| {
                    EventLog::log(&log, format!("on_remove {id:?}"), cx)
                })
            };
            column([
                div()
                    .flex()
                    .items_center()
                    .gap(px(32.))
                    .child(ind)
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(pill("rust", "Rust"))
                            .child(pill("gpui", "GPUI"))
                            .child(Pill::new("native", "Native (not removable)")),
                    )
                    .into_any_element(),
                example("Events", log.clone()),
            ])
        },
        window,
        cx,
    )
}

/// A drum pattern: click to toggle, drag to paint, Alt-drag for level, arrows and Space.
struct StepDemo(Entity<StepGrid>);

impl gpui_kit::Render for StepDemo {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        column([example(
            "Click toggles, drag paints, Alt-drag sets the level, Shift-click cycles accent and ghost, Ctrl-drag nudges; Hat repeats every 6 steps, Clap is muted, the dashed Snare cells are a draft",
            self.0.clone(),
        )])
    }
}

fn step_grid(_: &mut Window, cx: &mut App) -> AnyView {
    use guiraffe_components::step_grid::{RulerLabel, SetGhosts, StepDoc, step_store};
    let mut clap = StepRow::new(4, "Clap (muted)", 16)
        .with_color(ColorName::Grape)
        .with_cell(14, StepCell::on().with_ratchet(4));
    clap.muted = true;
    let rows = vec![
        StepRow::new(1, "Kick", 16)
            .with_color(ColorName::Red)
            .with_cell(0, StepCell::on())
            .with_cell(4, StepCell::on().with_level(0.7))
            .with_cell(8, StepCell::on().flagged())
            .with_cell(12, StepCell::on().with_ratchet(2)),
        StepRow::new(2, "Snare", 16)
            .with_color(ColorName::Blue)
            .with_cell(4, StepCell::on().with_flam())
            .with_cell(7, StepCell::on().ghost_note().with_level(0.6))
            .with_cell(12, StepCell::on().with_offset(0.25))
            .with_cell(15, StepCell::on().with_probability(0.4)),
        StepRow::new(3, "Hat", 6)
            .with_color(ColorName::Yellow)
            .with_cell(0, StepCell::on().with_level(0.5))
            .with_cell(2, StepCell::on())
            .with_cell(4, StepCell::on().with_level(0.3)),
        clap,
    ];
    let store = step_store(StepDoc::new(16, 4, rows), 100, cx);
    // A proposed Snare pattern, drawn dashed until applied (`apply_ghosts` on the bus).
    store.dispatch(
        SetGhosts {
            row: guiraffe_components::RowId(2),
            cells: Some(
                (0..16)
                    .map(|c| {
                        if c % 8 == 6 {
                            StepCell::on()
                        } else {
                            StepCell::default()
                        }
                    })
                    .collect(),
            ),
        },
        cx,
    );
    let options = StepGridOptions {
        group_gap: 6.,
        // Bold bar numbers, step-in-bar numbers between.
        ruler_label: Some(std::rc::Rc::new(|c| {
            Some(RulerLabel {
                text: if c % 4 == 0 { c / 4 + 1 } else { c % 4 + 1 }
                    .to_string()
                    .into(),
                strong: c % 4 == 0,
            })
        })),
        // Mouse-first: a click edits without taking focus; Tab reaches the keyboard cursor.
        focus: guiraffe_core::FocusPolicy::MOUSE_FIRST,
        ..StepGridOptions::default()
    };
    let grid = StepGrid::new(store, options, cx);
    grid.read(cx).playhead().set(Some(6));
    cx.new(|_| StepDemo(grid)).into()
}

/// Meters with fixed levels (a host feeds them every frame; see `MeterFeed`).
struct MeterDemo {
    meters: Vec<Entity<MeterBank>>,
    bank: Entity<MeterBank>,
    strips: Vec<Entity<CellStrip>>,
    placed: Entity<MeterBank>,
}

/// A mixer strip holding one of a bank's cells: it renders once, and the bank paints the
/// meter there each frame.
struct CellStrip {
    name: &'static str,
    cell: usize,
    cells: MeterCells,
}

impl gpui_kit::Render for CellStrip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        let s = guiraffe_core::GuiraffeTheme::global(cx).surfaces();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .p(px(8.))
            .w(px(64.))
            .rounded(px(4.))
            .border_1()
            .border_color(s.border.to_hsla())
            .child(div().text_size(px(11.)).child(self.name))
            .child(self.cells.cell(self.cell as guiraffe_components::MeterKey))
    }
}

impl gpui_kit::Render for MeterDemo {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        column([
            example(
                "Mono, stereo, clipped, gain reduction, horizontal with LUFS",
                div()
                    .flex()
                    .gap(px(24.))
                    .items_start()
                    .children(self.meters.iter().cloned()),
            ),
            example(
                "MeterBank cells: one bank's meters placed in four separate strips",
                div()
                    .flex()
                    .gap(px(8.))
                    .children(self.strips.iter().cloned())
                    // The bank's one view, after the strips: it paints every cell.
                    .child(self.placed.clone()),
            ),
            example(
                "MeterBank: eight stereo channels in one view, a shared dB scale on the left",
                self.bank.clone(),
            ),
        ])
    }
}

fn meter(_: &mut Window, cx: &mut App) -> AnyView {
    // Single meters are banks of one.
    let end = guiraffe_components::ScaleSide::End;
    let meters = vec![
        MeterBank::new(1, MeterOptions::default().with_scale(end), cx),
        MeterBank::new(1, MeterOptions::stereo().with_scale(end), cx),
        MeterBank::new(1, MeterOptions::stereo().with_scale(end), cx),
        MeterBank::new(
            1,
            MeterOptions::default().gain_reduction(20.).with_scale(end),
            cx,
        ),
        MeterBank::new(
            1,
            MeterOptions::stereo()
                .horizontal()
                .with_lufs()
                .with_scale(end),
            cx,
        ),
    ];
    let feeds: Vec<_> = meters.iter().filter_map(|m| m.read(cx).feed(0)).collect();
    feeds[0].set(0, Level::new(-18., -24.));
    feeds[1].set_stereo(Level::new(-8., -14.), Level::new(-4., -10.));
    feeds[2].set_stereo(Level::new(0.8, -4.), Level::new(-2., -6.));
    feeds[3].set_gain_reduction(7.);
    feeds[4].set_stereo(Level::new(-12., -20.), Level::new(-6., -12.));
    feeds[4].set_lufs(Some(-14.2), cx);
    let bank = MeterBank::new(
        8,
        MeterOptions {
            length: 120.,
            thickness: 6.,
            ..MeterOptions::stereo().with_scale(guiraffe_components::ScaleSide::Start)
        },
        cx,
    );
    for (i, feed) in MeterBank::feeds(&bank, cx).iter().enumerate() {
        let level = -40. + (i as f32 * 4.7) % 36.;
        feed.set_stereo(
            Level::new(level, level - 6.),
            Level::new(level - 2., level - 8.),
        );
    }
    let placed = MeterBank::new(
        4,
        MeterOptions {
            length: 100.,
            thickness: 6.,
            ticks: Vec::new(),
            ..MeterOptions::stereo()
        },
        cx,
    );
    for (i, feed) in MeterBank::feeds(&placed, cx).iter().enumerate() {
        let level = -30. + i as f32 * 8.;
        feed.set_stereo(
            Level::new(level, level - 6.),
            Level::new(level - 3., level - 9.),
        );
    }
    let cells = MeterBank::cells(&placed, cx);
    let strips = ["Drums", "Bass", "Keys", "Vox"]
        .into_iter()
        .enumerate()
        .map(|(cell, name)| {
            let cells = cells.clone();
            cx.new(|_| CellStrip { name, cell, cells })
        })
        .collect();
    cx.new(|_| MeterDemo {
        meters,
        bank,
        strips,
        placed,
    })
    .into()
}

struct PanelDemo {
    transport: Vec<AnyView>,
    chips: Vec<AnyView>,
    fader: AnyView,
    meter: Entity<MeterBank>,
    bank: Entity<MeterBank>,
}

impl gpui_kit::Render for PanelDemo {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        column([
            example(
                "Transport: icon buttons with tooltips, latched Rec (on) and Arm (off)",
                div().flex().gap(px(4.)).children(self.transport.clone()),
            ),
            example(
                "Track header: M / S / R toggle chips",
                div().flex().gap(px(2.)).children(self.chips.clone()),
            ),
            example(
                "Mixer strip: a vertical fader and a meter filling a 140 px strip, a filling bank",
                div()
                    .flex()
                    .gap(px(16.))
                    .h(px(140.))
                    .child(self.fader.clone())
                    .child(self.meter.clone())
                    .child(self.bank.clone()),
            ),
        ])
    }
}

fn panel_controls(window: &mut Window, cx: &mut App) -> AnyView {
    use gpui_kit::component::IconName;
    use guiraffe_components::controls::{
        ButtonControl, ButtonVariant, ControlSize, CycleControl, CycleOption, ToggleControl,
        ToggleStyle, ValueControl, ValueStyle,
    };
    let button = |b: guiraffe_components::controls::ButtonBuilder,
                  window: &mut Window,
                  cx: &mut App| { AnyView::from(b.small().build(window, cx)) };
    let latched = |b: guiraffe_components::controls::ToggleBuilder,
                   window: &mut Window,
                   cx: &mut App| { AnyView::from(b.build(window, cx)) };
    let record = ToggleStyle {
        on_variant: ButtonVariant::Danger,
        size: Some(ControlSize::Small),
        ..ToggleStyle::LATCHED
    };
    let transport = vec![
        CycleControl::new()
            .options(
                [("4", "1/4"), ("8", "1/8"), ("16", "1/16")]
                    .map(|(value, label)| CycleOption::new(value, label)),
            )
            .value("8")
            .small()
            .variant(ButtonVariant::Ghost)
            .tooltip("Click for next, right-click for previous")
            .build(window, cx)
            .into(),
        button(
            ButtonControl::new().icon(IconName::Play).tooltip("Play"),
            window,
            cx,
        ),
        button(
            ButtonControl::new().icon(IconName::Pause).tooltip("Pause"),
            window,
            cx,
        ),
        latched(
            ToggleControl::new(record).label("Rec").checked(true),
            window,
            cx,
        ),
        latched(
            ToggleControl::new(record).label("Arm").checked(false),
            window,
            cx,
        ),
        button(
            ButtonControl::new().icon(IconName::Undo).tooltip("Undo"),
            window,
            cx,
        ),
        button(
            ButtonControl::new().icon(IconName::Redo).tooltip("Redo"),
            window,
            cx,
        ),
    ];
    let chips = [
        ("M", "Mute", true, ButtonVariant::Warning),
        ("S", "Solo", false, ButtonVariant::Primary),
        ("R", "Record arm", true, ButtonVariant::Danger),
    ]
    .into_iter()
    .map(|(label, tooltip, on, variant)| {
        ToggleControl::new(ToggleStyle {
            on_variant: variant,
            ..ToggleStyle::CHIP
        })
        .label(label)
        .tooltip(tooltip)
        .checked(on)
        .build(window, cx)
        .into()
    })
    .collect();
    let fader = ValueControl::new()
        .style(ValueStyle {
            length: Some(140.),
            ..ValueStyle::FADER
        })
        .mapping(guiraffe_components::mapping::ValueMap::new(0.0, 1.0).step(0.01))
        .value(0.7)
        .label("Volume")
        .build(window, cx)
        .into();
    let meter = MeterBank::new(
        1,
        MeterOptions::stereo()
            .fill()
            .with_scale(guiraffe_components::ScaleSide::End),
        cx,
    );
    if let Some(feed) = meter.read(cx).feed(0) {
        feed.set_stereo(Level::new(-9., -15.), Level::new(-4., -11.));
    }
    let bank = MeterBank::new(
        4,
        MeterOptions {
            thickness: 6.,
            ticks: Vec::new(),
            ..MeterOptions::default().fill()
        },
        cx,
    );
    for (i, feed) in MeterBank::feeds(&bank, cx).iter().enumerate() {
        feed.set(0, Level::new(-30. + i as f32 * 8., -36. + i as f32 * 8.));
    }
    cx.new(|_| PanelDemo {
        transport,
        chips,
        fader,
        meter,
        bank,
    })
    .into()
}

/// Ten editing tools in rows of three widths: what doesn't fit moves into the "…" menu.
fn overflow_toolbar(_: &mut Window, cx: &mut App) -> AnyView {
    use gpui_kit::component::{Sizable, button::Button};
    const TOOLS: [&str; 10] = [
        "Select",
        "Draw",
        "Erase",
        "Split",
        "Glue",
        "Mute",
        "Quantize",
        "Legato",
        "Transpose",
        "Humanize",
    ];
    fn toolbar(id: &'static str) -> Strip {
        Strip::new(id)
            .overflow(true)
            .items(TOOLS.iter().enumerate().map(|(i, label)| {
                StripItem::new(
                    *label,
                    Button::new((id, i)).label(*label).small().tab_stop(false),
                )
            }))
    }
    stateless(
        |_, _| {
            column([
                example(
                    "720 px wide",
                    div().w(px(720.)).child(toolbar("overflow-wide")),
                ),
                example(
                    "420 px: the tools that don't fit move into the \"…\" menu",
                    div().w(px(420.)).child(toolbar("overflow-mid")),
                ),
                example(
                    "200 px: two tools and the menu",
                    div().w(px(200.)).child(toolbar("overflow-narrow")),
                ),
            ])
        },
        cx,
    )
}

fn ring(window: &mut Window, cx: &mut App) -> AnyView {
    with_knobs(
        "Live RingProgress",
        &[
            Knob::new("Value", &["10%", "40%", "75%", "100%"]).default(2),
            Knob::size(),
            Knob::new("Thickness", &["thin", "normal", "thick"]).default(1),
            Knob::color(),
        ],
        ring_live,
        |_, _| {
            column([example(
                "Sections and label",
                div()
                    .flex()
                    .gap(px(24.))
                    .child(
                        RingProgress::new()
                            .diameter(110.)
                            .section(30., ColorName::Cyan)
                            .section(25., ColorName::Pink)
                            .section(15., ColorName::Orange)
                            .label("70%"),
                    )
                    .child(
                        RingProgress::new()
                            .diameter(80.)
                            .thickness(6.)
                            .section(92., ColorName::Teal)
                            .label("92%"),
                    ),
            )])
        },
        window,
        cx,
    )
}

fn ring_live(v: &KnobValues, _: &mut Window, _: &mut App) -> AnyElement {
    let value = v.pick(0, &[10., 40., 75., 100.]).unwrap_or(75.);
    let diameter = v.pick(1, &[60., 80., 110., 140., 180.]).unwrap_or(110.);
    let thickness = v.pick(2, &[4., 10., 18.]).unwrap_or(10.);
    RingProgress::new()
        .diameter(diameter)
        .thickness(thickness)
        .section(value, v.color(3).unwrap_or(ColorName::Blue))
        .label(format!("{value:.0}%"))
        .into_any_element()
}

/// The presets the showcase switches between, by knob position.
const SEGMENTED_PRESETS: [&str; 5] = ["Tabs", "Tabs vertical", "Pill tabs", "Segmented", "Chips"];

fn segmented(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with_update(
        "Live SegmentedControl",
        &[
            Knob::new("Preset", &SEGMENTED_PRESETS).default(3),
            Knob::size(),
            Knob::new("Orientation", &["Preset", "Horizontal", "Vertical"]),
            Knob::new("Indicator", &["Preset", "None", "Static", "Spring"]),
            Knob::new("Overflow", &["Preset", "Clip", "Scroll", "Wrap", "Menu"]),
            Knob::toggle("Full width"),
            Knob::toggle("Disabled"),
            Knob::toggle("Mixed (no selection)"),
            Knob::toggle("Erase disabled"),
        ],
        |_, cx| {
            // Every item feature, in every style: icons, a badge, closable, a tooltip.
            let editor = SegmentedControl::new(
                [
                    SegmentedItem::new("Arrange").icon(IconName::PanelLeft),
                    SegmentedItem::new("Mixer")
                        .icon(IconName::Settings)
                        .badge("3"),
                    SegmentedItem::new("Piano roll").closable(),
                    SegmentedItem::new("Browser")
                        .icon(IconName::Folder)
                        .closable(),
                    SegmentedItem::new("Locked").disabled(true),
                ],
                cx,
            );
            // Icon segments: icon only with a shortcut tooltip, icon plus label, disabled.
            let tools = SegmentedControl::new(
                [
                    SegmentedItem::new("Select")
                        .icon(IconName::MousePointer)
                        .icon_only()
                        .tooltip("Select (V)"),
                    SegmentedItem::new("Draw")
                        .icon(IconName::Pencil)
                        .icon_only()
                        .tooltip("Draw (P)"),
                    SegmentedItem::new("Erase")
                        .icon(IconName::Eraser)
                        .icon_only()
                        .tooltip("Erase (E)"),
                    SegmentedItem::new("Linear").icon(IconName::Spline),
                ],
                cx,
            );
            // A mixer's density switch (Passage): a vertical radio group of icon segments.
            let strip = SegmentedControl::new(
                [
                    SegmentedItem::new("Compact")
                        .icon(IconName::Minus)
                        .icon_only()
                        .tooltip("Compact strips"),
                    SegmentedItem::new("Normal")
                        .icon(IconName::Menu)
                        .icon_only()
                        .tooltip("Normal strips"),
                    SegmentedItem::new("Wide")
                        .icon(IconName::PanelLeft)
                        .icon_only()
                        .tooltip("Wide strips"),
                ],
                cx,
            );
            strip.update(cx, |c, cx| {
                c.set_style(
                    SegmentedStyle {
                        orientation: Orientation::Vertical,
                        ..SegmentedStyle::SEGMENTED
                    },
                    cx,
                )
            });
            let log = EventLog::new(cx);
            for c in [&editor, &tools, &strip] {
                EventLog::watch::<SegmentedEvent, _>(&log, c, cx);
            }
            (editor, tools, strip, log)
        },
        |(editor, tools, _, _), v, cx| {
            let preset = SegmentedStyle::PRESETS
                .get(v.index(0))
                .map_or(SegmentedStyle::SEGMENTED, |(_, s)| *s);
            let style = SegmentedStyle {
                size: Some(v.size(1)),
                orientation: v
                    .pick(
                        2,
                        &[
                            None,
                            Some(Orientation::Horizontal),
                            Some(Orientation::Vertical),
                        ],
                    )
                    .flatten()
                    .unwrap_or(preset.orientation),
                indicator: v
                    .pick(
                        3,
                        &[
                            None,
                            Some(SegmentedIndicator::None),
                            Some(SegmentedIndicator::Static),
                            Some(SegmentedIndicator::Spring),
                        ],
                    )
                    .flatten()
                    .unwrap_or(preset.indicator),
                overflow: v
                    .pick(
                        4,
                        &[
                            None,
                            Some(SegmentedOverflow::Clip),
                            Some(SegmentedOverflow::Scroll),
                            Some(SegmentedOverflow::Wrap),
                            Some(SegmentedOverflow::Menu),
                        ],
                    )
                    .flatten()
                    .unwrap_or(preset.overflow),
                full_width: v.on(5),
                ..preset
            };
            let (disabled, mixed, erase_off) = (v.on(6), v.on(7), v.on(8));
            for c in [editor, tools] {
                c.update(cx, |c, cx| {
                    c.set_style(style, cx);
                    c.set_disabled(disabled, cx);
                    if mixed {
                        c.set_selected_index(None, cx);
                    } else if c.selected_index(cx).is_none() {
                        c.set_selected_index(Some(0), cx);
                    }
                });
            }
            tools.update(cx, |c, cx| c.set_item_disabled(SegmentId(2), erase_off, cx));
        },
        |(editor, tools, strip, log), _, _, _| {
            column([
                div()
                    .w(px(520.))
                    .h(px(160.))
                    .flex()
                    .items_start()
                    .child(editor.clone())
                    .into_any_element(),
                example(
                    "Icon segments",
                    div().w(px(420.)).flex().items_start().child(tools.clone()),
                ),
                example(
                    "Vertical segmented: a radio group, Up/Down, icon-only with tooltips",
                    div().flex().child(strip.clone()),
                ),
                example("Events", log.clone()),
            ])
        },
        window,
        cx,
    )
}

fn disclosure_items() -> Vec<DisclosureItem> {
    [
        (
            "Workspace invitations",
            "Invite teammates from the workspace settings.",
        ),
        (
            "Notification preferences",
            "Choose which updates to receive in your inbox.",
        ),
        (
            "Export your data",
            "Download an archive of your workspace from settings.",
        ),
    ]
    .into_iter()
    .map(|(title, body)| DisclosureItem::new(title, move || Text::new(body).into_any_element()))
    .collect()
}

fn accordion(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with_update(
        "Accordion",
        &[
            Knob::new("Variant", &["Contained", "Separated", "Filled"]),
            Knob::new("Chevron", &["End", "Start"]),
            Knob::toggle("Multiple"),
        ],
        |_, cx| {
            let control =
                Disclosure::new(disclosure_items(), DisclosureStyle::ACCORDION, vec![0], cx);
            let log = EventLog::new(cx);
            EventLog::watch::<DisclosureChange, _>(&log, &control, cx);
            (control, log)
        },
        |(control, _), v, cx| {
            let variant = v
                .pick(
                    0,
                    &[
                        DisclosureVariant::Contained,
                        DisclosureVariant::Separated,
                        DisclosureVariant::Filled,
                    ],
                )
                .unwrap_or_default();
            let chevron = v
                .pick(1, &[ChevronPosition::End, ChevronPosition::Start])
                .unwrap_or_default();
            control.update(cx, |control, cx| {
                control.set_style(
                    DisclosureStyle {
                        variant,
                        chevron,
                        multiple: v.on(2),
                        focusable: Some(true),
                        ..DisclosureStyle::ACCORDION
                    },
                    cx,
                )
            });
        },
        |(control, log), _, _, _| {
            column([
                div().w(px(420.)).child(control.clone()).into_any_element(),
                example("Events", log.clone()),
            ])
        },
        window,
        cx,
    )
}

fn expanding_list(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with_update(
        "ExpandingList",
        &[Knob::toggle("Keyboard navigation")],
        |_, cx| {
            let control = Disclosure::new(
                disclosure_items(),
                DisclosureStyle {
                    body: BodyHeight::Reserved(72.),
                    ..DisclosureStyle::EXPANDING_LIST
                },
                Vec::new(),
                cx,
            );
            let log = EventLog::new(cx);
            EventLog::watch::<DisclosureChange, _>(&log, &control, cx);
            (control, log)
        },
        |(control, _), v, cx| {
            control.update(cx, |control, cx| {
                control.update_style(|style| style.focusable = Some(v.on(0)), cx)
            });
        },
        |(control, log), _, _, _| {
            column([
                div().w(px(420.)).child(control.clone()).into_any_element(),
                example("Events", log.clone()),
            ])
        },
        window,
        cx,
    )
}

fn speed_dial(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with_update(
        "SpeedDial",
        &[
            Knob::new(
                "Layout",
                &["Vertical", "Horizontal", "Quarter circle", "Half circle"],
            ),
            Knob::new("Radius", &["80 px", "120 px"]),
            Knob::toggle("Show labels"),
        ],
        |_, cx| {
            let actions = [
                (IconName::Search, "Search"),
                (IconName::Heart, "Favorite"),
                (IconName::Check, "Done"),
            ]
            .into_iter()
            .map(|(icon, label)| DialAction {
                icon,
                label: label.into(),
            })
            .collect();
            let control = SpeedDial::new(
                IconName::Plus,
                "Quick actions",
                actions,
                DialLayout::Vertical { spacing: 48. },
                cx,
            );
            let log = EventLog::new(cx);
            EventLog::watch::<SpeedDialEvent, _>(&log, &control, cx);
            (control, log)
        },
        |(control, _), v, cx| {
            let radius = v.pick(1, &[80., 120.]).unwrap_or(80.);
            let layout = match v.index(0) {
                1 => DialLayout::Horizontal { spacing: 48. },
                2 => DialLayout::Radial {
                    radius,
                    start_degrees: -90.,
                    arc: DialArc::Quarter,
                    clockwise: true,
                },
                3 => DialLayout::Radial {
                    radius,
                    start_degrees: -180.,
                    arc: DialArc::Half,
                    clockwise: true,
                },
                _ => DialLayout::Vertical { spacing: 48. },
            };
            control.update(cx, |control, cx| {
                control.set_focusable(Some(true), cx);
                control.set_layout(layout, cx);
                control.set_show_labels(v.on(2), cx);
            });
        },
        |(control, log), _, _, _| {
            column([
                div()
                    .w(px(410.))
                    .h(px(190.))
                    .flex()
                    .items_end()
                    .pl(px(128.))
                    .pb_2()
                    .child(control.clone())
                    .into_any_element(),
                example("Events", log.clone()),
            ])
        },
        window,
        cx,
    )
}

fn knobs_demo(window: &mut Window, cx: &mut App) -> AnyView {
    use guiraffe_components::controls::{ModArc, ValueControl, ValueEvent, ValueStyle};
    use guiraffe_components::mapping::{Curve, Unit, ValueMap};
    playground_with_update(
        "Live Knob & NumberField",
        &[Knob::toggle("Disabled")],
        |window, cx| {
            let hz = ValueMap::new(20.0, 20_000.0)
                .curve(Curve::Log)
                .unit(Unit::Hertz)
                .default_to(1_000.0);
            let knob = ValueStyle {
                length: Some(48.),
                ..ValueStyle::KNOB
            };
            let cutoff = ValueControl::new()
                .mapping(hz)
                .label("Cutoff")
                .style(knob)
                .build(window, cx);
            let pan = ValueControl::new()
                .mapping(ValueMap::new(-1.0, 1.0).bipolar(true).decimals(2))
                .label("Pan")
                .style(knob)
                .build(window, cx);
            let depth = ValueControl::new()
                .mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent))
                .value(0.5)
                .modulation(Some((0.3, 0.8)))
                .label("Depth")
                .style(knob)
                .build(window, cx);
            // Per-route arcs in each source's colour: Alt/Ctrl-drag an arc for its depth,
            // right-click it for its menu; the dot is the live (modulated) value.
            let theme = guiraffe_core::GuiraffeTheme::global(cx).clone();
            let ink = |c| {
                theme
                    .variant(Some(c), guiraffe_core::Variant::Filled)
                    .background
                    .to_hsla()
            };
            let routed = ValueControl::new()
                .mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent))
                .value(0.45)
                .label("Routed")
                .style(knob)
                .modulation_arcs(vec![
                    ModArc::new(0.45, 0.8, ink(guiraffe_core::ColorName::Orange))
                        .id("env-2")
                        .tooltip("Envelope 2 → depth 0.35"),
                    ModArc::new(0.2, 0.45, ink(guiraffe_core::ColorName::Teal))
                        .id("lfo-1")
                        .tooltip("LFO 1 → depth 0.25"),
                ])
                .build(window, cx);
            routed.update(cx, |k, cx| k.set_live(Some(0.6), cx));
            let field = ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(hz)
                .label("Cutoff")
                .build(window, cx);
            let attack = ValueControl::new()
                .style(ValueStyle::NUMBER_FIELD)
                .mapping(
                    ValueMap::new(0.001, 10.0)
                        .curve(Curve::Log)
                        .unit(Unit::Seconds),
                )
                .value(0.01)
                .label("Attack")
                .build(window, cx);
            let log = EventLog::new(cx);
            for knob in [&cutoff, &pan, &depth, &routed] {
                EventLog::watch::<ValueEvent, _>(&log, knob, cx);
            }
            EventLog::watch::<ValueEvent, _>(&log, &field, cx);
            EventLog::watch::<ValueEvent, _>(&log, &attack, cx);
            ([cutoff, pan, depth, routed], [field, attack], log)
        },
        |(knobs, fields, _), v, cx| {
            let disabled = v.on(0);
            for knob in knobs {
                knob.update(cx, |k, cx| k.set_disabled(disabled, cx));
            }
            for field in fields {
                field.update(cx, |f, cx| f.set_disabled(disabled, cx));
            }
        },
        |(knobs, fields, log), _, _, _| {
            column([
                div()
                    .flex()
                    .gap(px(24.))
                    .children(knobs.iter().map(|k| k.clone().into_any_element()))
                    .into_any_element(),
                div()
                    .flex()
                    .gap(px(12.))
                    .children(fields.iter().map(|f| f.clone().into_any_element()))
                    .into_any_element(),
                example(
                    "Drag (Shift: fine), scroll, arrow keys; double-click a knob to reset; Alt-drag or right-click a coloured arc; double-click a field to type 2.5k or 250 ms",
                    log.clone(),
                ),
            ])
        },
        window,
        cx,
    )
}

fn xy_pad_demo(window: &mut Window, cx: &mut App) -> AnyView {
    use guiraffe_components::controls::{XyEvent, XyGrid, XyPadControl, XyRange};
    use guiraffe_components::mapping::{Curve, Unit, ValueMap};
    playground_with_update(
        "Live XyPad",
        &[Knob::toggle("Disabled"), Knob::toggle("Grid")],
        |window, cx| {
            let free = XyPadControl::new()
                .x_mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent).default_to(0.5))
                .y_mapping(ValueMap::new(0.0, 1.0).unit(Unit::Percent).default_to(0.5))
                .label("Vector")
                .modulation(Some(XyRange::new((0.3, 0.7), (0.4, 0.8))))
                .trail(24)
                .build(window, cx);
            free.update(cx, |p, cx| p.set_live(Some((0.6, 0.65)), cx));
            let filter = XyPadControl::new()
                .x_mapping(
                    ValueMap::new(20.0, 20_000.0)
                        .curve(Curve::Log)
                        .unit(Unit::Hertz)
                        .default_to(1_000.0),
                )
                .y_mapping(ValueMap::new(0.0, 1.0).decimals(2))
                .axis_labels("Cutoff", "Resonance")
                .label("Filter")
                .size(220.0, 140.0)
                .build(window, cx);
            let log = EventLog::new(cx);
            EventLog::watch::<XyEvent, _>(&log, &free, cx);
            EventLog::watch::<XyEvent, _>(&log, &filter, cx);
            ([free, filter], log)
        },
        |(pads, _), v, cx| {
            let (disabled, grid) = (v.on(0), v.on(1));
            for pad in pads {
                pad.update(cx, |p, cx| {
                    p.set_disabled(disabled, cx);
                    p.set_grid(grid.then(|| XyGrid::new(8, 8)), cx);
                });
            }
        },
        |(pads, log), _, _, _| {
            column([
                div()
                    .flex()
                    .gap(px(24.))
                    .children(pads.iter().map(|p| p.clone().into_any_element()))
                    .into_any_element(),
                example(
                    "Drag the puck (Shift: fine, no snap); arrow keys nudge; double-click resets",
                    log.clone(),
                ),
            ])
        },
        window,
        cx,
    )
}
