//! GPUI Controls (gpui-kit's `component` layer), themed by GUIraffe's bridge
//! (`guiraffe_core::apply`). These are Kit types, so the coverage scanner skips `kit` entries.

use guiraffe_components::AvatarGroup;
use guiraffe_components::avatar::Avatar;
use guiraffe_components::badge::Badge;
use guiraffe_components::button::{Button, ButtonGroup, DropdownButton};
use guiraffe_components::checkbox::Checkbox;
use guiraffe_components::icon::Icon;
use guiraffe_components::input::{
    Editor, EditorState, Input, InputGroup, InputGroupAddon, InputGroupButton, InputGroupText,
    InputState, Textarea, TextareaState,
};
use guiraffe_components::kbd::Kbd;
use guiraffe_components::menu::{DropdownMenu, PopupMenuItem};
use guiraffe_components::progress::Progress;
use guiraffe_components::select::{Select, SelectState};
use guiraffe_components::switch::Switch;
use guiraffe_core::props::{Disableable, Selectable, Sizable};
use guiraffe_gpui::{
    AnyElement, AnyView, App, AppContext, Context, Entity, IntoElement, Keystroke, ParentElement,
    Styled, Window, div, px,
};
use guiraffe_icons::IconName;

use super::{column, example};
use crate::{
    catalog::{Entry, stateless},
    knobs::{Knob, KnobValues, Preview, playground_with},
};

fn entry(
    name: &'static str,
    summary: &'static str,
    demo: fn(&mut Window, &mut App) -> AnyView,
) -> Entry {
    Entry {
        krate: "kit",
        name,
        summary,
        covers: &[],
        demo,
    }
}

pub fn entries() -> Vec<Entry> {
    vec![
        Entry {
            covers: &[
                "components::Button",
                "components::ButtonGroup",
                "components::ButtonIcon",
                "components::DropdownButton",
            ],
            ..entry(
                "Kit Button",
                "Controls' Button: variants, sizes, icons, loading, disabled, groups and dropdowns. The primary color and radius come from the GUIraffe theme.",
                buttons,
            )
        },
        Entry {
            covers: &[
                "components::Input",
                "components::Textarea",
                "components::InputGroup",
                "components::InputGroupAddon",
                "components::InputGroupText",
                "components::InputGroupButton",
                "components::Editor",
            ],
            ..entry(
                "Kit Text input",
                "Input, password with reveal toggle and textarea.",
                inputs,
            )
        },
        Entry {
            covers: &["components::Select", "components::SelectState"],
            ..entry(
                "Kit Select",
                "Single choice from a list, optionally searchable and clearable.",
                select,
            )
        },
        Entry {
            covers: &[
                "components::Checkbox",
                "components::Switch",
                "components::CheckboxIndicator",
                "components::SwitchTrack",
                "components::SwitchThumb",
            ],
            ..entry(
                "Kit Checkbox & Switch",
                "Boolean controls; click to toggle.",
                toggles,
            )
        },
        Entry {
            covers: &["components::PopupMenu", "components::DropdownMenuPopover"],
            ..entry(
                "Kit Dropdown menu",
                "A button that opens a popup menu.",
                menu,
            )
        },
        Entry {
            covers: &["components::Badge"],
            ..entry("Kit Badge", "Count, dot and icon badges.", badges)
        },
        Entry {
            covers: &["components::Progress"],
            ..entry("Kit Progress & loading", "Progress bars.", progress)
        },
        Entry {
            covers: &[
                "components::Avatar",
                "components::AvatarImage",
                "components::AvatarFallback",
                "components::Kbd",
            ],
            ..entry(
                "Kit Avatar & Kbd",
                "Initials avatars, groups and keyboard shortcuts.",
                avatars,
            )
        },
    ]
}

fn row() -> guiraffe_gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(10.))
}

// ---- Buttons ----------------------------------------------------------------------------

const BUTTON_VARIANTS: &[&str] = &[
    "primary",
    "secondary",
    "danger",
    "success",
    "warning",
    "info",
    "ghost",
    "link",
    "outline",
];

fn styled_button(b: Button, variant: usize) -> Button {
    match variant {
        0 => b.variant(guiraffe_components::button::Variant::Filled),
        2 => b
            .variant(guiraffe_components::button::Variant::Filled)
            .color(guiraffe_components::button::ColorName::Red),
        3 => b
            .variant(guiraffe_components::button::Variant::Filled)
            .color(guiraffe_components::button::ColorName::Green),
        4 => b
            .variant(guiraffe_components::button::Variant::Filled)
            .color(guiraffe_components::button::ColorName::Orange),
        5 => b
            .variant(guiraffe_components::button::Variant::Filled)
            .color(guiraffe_components::button::ColorName::Blue),
        6 => b.variant(guiraffe_components::button::Variant::Subtle),
        7 => b
            .variant(guiraffe_components::button::Variant::Transparent)
            .role(guiraffe_gpui::Role::Link),
        8 => b.outline(),
        _ => b,
    }
}

fn buttons(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Button",
        &[
            Knob::new("Variant", BUTTON_VARIANTS),
            Knob::new("Size", &["xs", "sm", "md", "lg"]).default(2),
            Knob::toggle("Icon"),
            Knob::toggle("Loading"),
            Knob::toggle("Disabled"),
        ],
        |_, _| (),
        |_: &(), v: &KnobValues, _, _| {
            let size = guiraffe_core::props::Size::from(v.size(1));
            let make = |id: &'static str, label: &'static str| {
                let b = Button::new(id)
                    .label(label)
                    .with_size(size)
                    .loading(v.on(3))
                    .disabled(v.on(4));
                let b = if v.on(2) {
                    b.icon(Icon::new(IconName::Plus))
                } else {
                    b
                };
                styled_button(b, v.index(0))
            };
            column([
                row()
                    .child(make("b-save", "Save changes"))
                    .child(if v.on(2) {
                        DropdownButton::new("split")
                            .button(make("b-new", "New project"))
                            .dropdown_menu(|m, _, _| m.item(PopupMenuItem::new("From template")))
                            .into_any_element()
                    } else {
                        make("b-new", "New project").into_any_element()
                    })
                    .into_any_element(),
                example(
                    "All variants at this size",
                    row().children(BUTTON_VARIANTS.iter().enumerate().map(|(i, name)| {
                        styled_button(Button::new(("v", i)).label(*name).with_size(size), i)
                    })),
                ),
                example(
                    "Group, icon-only and dropdown",
                    row()
                        .child(
                            ButtonGroup::new("align")
                                .outline()
                                .with_size(size)
                                .child(Button::new("l").label("Left").selected(true))
                                .child(Button::new("c").label("Center"))
                                .child(Button::new("r").label("Right")),
                        )
                        .child(
                            Button::new("ico")
                                .icon(Icon::new(IconName::Settings))
                                .variant(guiraffe_components::button::Variant::Subtle)
                                .with_size(size)
                                .tooltip("Settings"),
                        )
                        .child(
                            Button::new("more")
                                .label("More")
                                .dropdown_caret(true)
                                .with_size(size)
                                .dropdown_menu(|m, _, _| {
                                    m.item(PopupMenuItem::new("Rename"))
                                        .item(PopupMenuItem::new("Duplicate"))
                                        .separator()
                                        .item(PopupMenuItem::new("Delete"))
                                }),
                        ),
                ),
            ])
        },
        window,
        cx,
    )
}

// ---- Inputs -----------------------------------------------------------------------------

struct InputDemo {
    text: Entity<InputState>,
    search: Entity<InputState>,
    password: Entity<InputState>,
    area: Entity<TextareaState>,
    editor: Entity<EditorState>,
    email: Entity<InputState>,
}

fn inputs(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Inputs",
        &[
            Knob::new("Size", &["xs", "sm", "md", "lg"]).default(2),
            Knob::toggle("Disabled"),
            Knob::toggle("Cleanable").default(1),
            Knob::new("Validation", &["none", "required", "error", "read-only"]).default(2),
        ],
        |window, cx| InputDemo {
            text: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Your name")
                    .default_value("Ada Lovelace")
            }),
            // Each field owns its state: sharing one InputState shares focus and text.
            search: cx.new(|cx| InputState::new(window, cx).placeholder("Search components")),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value("hunter2")
            }),
            editor: cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("json")
                    .default_value(r#"{"readonly": true}"#)
            }),
            area: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .default_value("Multi-line text grows with its content.\nSecond line.")
            }),
            email: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("you@company.com")
                    .default_value("ada@")
            }),
        },
        |s: &InputDemo, v: &KnobValues, _, _| {
            let size = guiraffe_core::props::Size::from(v.size(0));
            let off = v.on(1);
            let field = |label: &'static str, el: AnyElement| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .w(px(300.))
                    .child(guiraffe_components::Text::new(label).size(guiraffe_core::Size::Sm))
                    .child(el)
            };
            div()
                .flex()
                .flex_wrap()
                .gap(px(16.))
                .child(field(
                    "Text",
                    Input::new(&s.text)
                        .with_size(size)
                        .cleanable(v.on(2))
                        .disabled(off)
                        .into_any_element(),
                ))
                .child(field(
                    "Password",
                    Input::new(&s.password)
                        .with_size(size)
                        .mask_toggle()
                        .disabled(off)
                        .into_any_element(),
                ))
                .child(field(
                    "Search with prefix",
                    Input::new(&s.search)
                        .with_size(size)
                        .prefix(Icon::new(IconName::Search))
                        .disabled(off)
                        .into_any_element(),
                ))
                .child(field(
                    "Textarea",
                    Textarea::new(&s.area).disabled(off).into_any_element(),
                ))
                .child(div().w(px(300.)).child({
                    let mode = v.index(3);
                    let group = InputGroup::new("email-group")
                        .input(Input::new(&s.email).with_size(size))
                        .invalid(mode == 2)
                        .readonly(mode == 3)
                        .disabled(off);
                    if mode == 3 {
                        let email = s.email.clone();
                        group.addon(
                            InputGroupAddon::new("copy-address")
                                .child(InputGroupText::new().child("Email"))
                                .child(InputGroupButton::new("copy").label("Copy").on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(
                                            guiraffe_gpui::ClipboardItem::new_string(
                                                email.read(cx).value().to_string(),
                                            ),
                                        );
                                    },
                                )),
                        )
                    } else {
                        group
                    }
                }))
                .children((v.index(3) == 3).then(|| {
                    field(
                        "Read-only editor",
                        Editor::new(&s.editor)
                            .readonly(true)
                            .disabled(off)
                            .h(px(100.))
                            .into_any_element(),
                    )
                }))
                .into_any_element()
        },
        window,
        cx,
    )
}

// ---- Select -----------------------------------------------------------------------------

struct SelectDemo {
    fruit: Entity<SelectState>,
    city: Entity<SelectState>,
}

fn select(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Select",
        &[
            Knob::new("Size", &["xs", "sm", "md", "lg"]).default(2),
            Knob::toggle("Cleanable"),
            Knob::toggle("Disabled"),
        ],
        |window, cx| SelectDemo {
            fruit: SelectState::builder()
                .options(["Apple", "Banana", "Cherry", "Mango"])
                .selected(1)
                .build(window, cx),
            city: SelectState::builder()
                .options(["Berlin", "Lagos", "Lima", "Osaka", "Oslo", "Perth"])
                .searchable(true)
                .build(window, cx),
        },
        |s: &SelectDemo, v: &KnobValues, _, _| {
            let size = guiraffe_core::props::Size::from(v.size(0));
            row()
                .child(
                    div().w(px(220.)).child(
                        Select::new(&s.fruit)
                            .with_size(size)
                            .cleanable(v.on(1))
                            .disabled(v.on(2)),
                    ),
                )
                .child(
                    div().w(px(220.)).child(
                        Select::new(&s.city)
                            .with_size(size)
                            .placeholder("Searchable city…")
                            .cleanable(v.on(1))
                            .disabled(v.on(2)),
                    ),
                )
                .into_any_element()
        },
        window,
        cx,
    )
}

// ---- Toggles ----------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ToggleState {
    terms: bool,
    news: bool,
    wifi: bool,
    bluetooth: bool,
}

fn toggles(window: &mut Window, cx: &mut App) -> AnyView {
    playground_with(
        "Toggles",
        &[
            Knob::new("Size", &["xs", "sm", "md", "lg"]).default(2),
            Knob::toggle("Disabled"),
        ],
        |_, _| ToggleState {
            terms: true,
            news: false,
            wifi: true,
            bluetooth: false,
        },
        |st: &ToggleState, v: &KnobValues, _, cx: &mut Context<Preview<ToggleState>>| {
            let size = guiraffe_core::props::Size::from(v.size(0));
            let off = v.on(1);
            let st = *st;
            let s = &cx.entity();
            let set = |s: &Entity<Preview<ToggleState>>, f: fn(&mut ToggleState, bool)| {
                let s = s.clone();
                move |on: &bool, _: &mut Window, cx: &mut App| {
                    s.update(cx, |p, cx| {
                        f(&mut p.state, *on);
                        cx.notify();
                    })
                }
            };
            column([
                example(
                    "Checkbox",
                    row()
                        .gap(px(20.))
                        .child(
                            Checkbox::new("terms")
                                .label("Accept terms")
                                .checked(st.terms)
                                .with_size(size)
                                .disabled(off)
                                .on_click(set(s, |s, on| s.terms = on)),
                        )
                        .child(
                            Checkbox::new("news")
                                .label("Send me news")
                                .checked(st.news)
                                .with_size(size)
                                .disabled(off)
                                .on_click(set(s, |s, on| s.news = on)),
                        ),
                ),
                example(
                    "Switch",
                    row()
                        .gap(px(20.))
                        .child(
                            Switch::new("wifi")
                                .label("Wi-Fi")
                                .checked(st.wifi)
                                .with_size(size)
                                .disabled(off)
                                .on_click(set(s, |s, on| s.wifi = on)),
                        )
                        .child(
                            Switch::new("bt")
                                .label("Bluetooth")
                                .checked(st.bluetooth)
                                .with_size(size)
                                .disabled(off)
                                .on_click(set(s, |s, on| s.bluetooth = on)),
                        ),
                ),
            ])
        },
        window,
        cx,
    )
}

// ---- Sliders ----------------------------------------------------------------------------

// ---- Dates ------------------------------------------------------------------------------

// ---- Tabs -------------------------------------------------------------------------------

// ---- Accordion --------------------------------------------------------------------------

// ---- Stateless families -----------------------------------------------------------------

fn menu(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            example(
                "Click to open",
                row()
                    .child(
                        Button::new("file")
                            .with_size(guiraffe_core::props::Size::Medium)
                            .label("File")
                            .dropdown_caret(true)
                            .dropdown_menu(|m, _, _| {
                                m.label("Document")
                                    .item(PopupMenuItem::new("New"))
                                    .item(PopupMenuItem::new("Open…"))
                                    .separator()
                                    .item(PopupMenuItem::new("Export as PDF"))
                            }),
                    )
                    .child(
                        Button::new("acct")
                            .with_size(guiraffe_core::props::Size::Medium)
                            .icon(Icon::new(IconName::Settings))
                            .variant(guiraffe_components::button::Variant::Subtle)
                            .dropdown_menu(|m, _, _| {
                                m.item(PopupMenuItem::new("Profile"))
                                    .item(PopupMenuItem::new("Sign out"))
                            }),
                    ),
            )
        },
        cx,
    )
}

fn badges(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            column([example(
                "Badge on a button",
                row()
                    .gap(px(24.))
                    .child(
                        Badge::new().count(3).child(
                            Button::new("inbox")
                                .with_size(guiraffe_core::props::Size::Medium)
                                .label("Inbox"),
                        ),
                    )
                    .child(
                        Badge::new().count(120).max(99).child(
                            Button::new("n")
                                .with_size(guiraffe_core::props::Size::Medium)
                                .label("Notifications"),
                        ),
                    )
                    .child(
                        Badge::new().dot().child(
                            Button::new("d")
                                .with_size(guiraffe_core::props::Size::Medium)
                                .icon(Icon::new(IconName::Bell))
                                .variant(guiraffe_components::button::Variant::Subtle),
                        ),
                    ),
            )])
        },
        cx,
    )
}

fn progress(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            column([example(
                "Progress bars",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w(px(360.))
                    .child(Progress::new("p1").value(25.))
                    .child(Progress::new("p2").value(60.))
                    .child(Progress::new("p3").value(90.).small()),
            )])
        },
        cx,
    )
}

fn avatars(_: &mut Window, cx: &mut App) -> AnyView {
    stateless(
        |_, _| {
            let people = [
                "Ada Lovelace",
                "Alan Turing",
                "Grace Hopper",
                "Edsger Dijkstra",
                "Barbara Liskov",
            ];
            column([
                example(
                    "Initials at each size",
                    row()
                        .child(Avatar::new().name("Ada Lovelace").xsmall())
                        .child(Avatar::new().name("Alan Turing").small())
                        .child(Avatar::new().name("Grace Hopper"))
                        .child(Avatar::new().name("Linus Torvalds").large())
                        .child(Avatar::new().placeholder(Icon::new(IconName::User))),
                ),
                example(
                    "Group, limited to 3",
                    div().flex().child(
                        AvatarGroup::from_avatars(people.map(|p| Avatar::new().name(p)))
                            .size(guiraffe_core::Size::Md)
                            .limit(3)
                            .ellipsis(),
                    ),
                ),
                example(
                    "Keyboard shortcuts",
                    row().children(
                        ["ctrl-k", "ctrl-shift-p", "escape", "alt-enter"]
                            .into_iter()
                            .filter_map(|k| Keystroke::parse(k).ok())
                            .map(Kbd::new),
                    ),
                ),
            ])
        },
        cx,
    )
}
