use super::*;
use guiraffe_core::protocol::{Action, ActionError, Drive as _, Outcome, Source, names};
use guiraffe_core::widget_value::Value;
use guiraffe_gpui::{
    App, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
    test::TestWindowExt as _,
};
use guiraffe_text::actions::Confirm;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Log<T> = Rc<RefCell<Vec<SelectEvent<T>>>>;

/// A page that reads the selection, counting its renders and the Confirms that reach it.
struct Page<T: SelectValue> {
    select: Entity<SelectState<T>>,
    props: SelectProps,
    renders: Rc<Cell<usize>>,
    confirms: Rc<Cell<usize>>,
}

impl<T: SelectValue> Render for Page<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let confirms = self.confirms.clone();
        div()
            .w(px(240.))
            .on_action(move |_: &Confirm, _, _| confirms.set(confirms.get() + 1))
            .child(
                Select::new(&self.select)
                    .id("select")
                    .props(self.props.clone()),
            )
            .child(format!("{:?}", self.select.read(cx).selected()))
    }
}

struct Mounted<'a, T: SelectValue> {
    select: Entity<SelectState<T>>,
    page: Entity<Page<T>>,
    log: Log<T>,
    cx: &'a mut VisualTestContext,
}

impl<T: SelectValue> Mounted<'_, T> {
    fn read<R>(&mut self, read: impl FnOnce(&SelectState<T>) -> R) -> R {
        let select = self.select.clone();
        self.cx.update(|_, cx| read(select.read(cx)))
    }
    fn update<R>(
        &mut self,
        update: impl FnOnce(&mut SelectState<T>, &mut Window, &mut Context<SelectState<T>>) -> R,
    ) -> R {
        let select = self.select.clone();
        let result = self
            .cx
            .update(|window, cx| select.update(cx, |select, cx| update(select, window, cx)));
        self.cx.run_until_parked();
        result
    }
    fn props(&mut self, props: SelectProps) {
        self.page.update(self.cx, |page, cx| {
            page.props = props;
            cx.notify();
        });
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.render_frame(cx));
    }
    fn focus(&mut self) {
        self.update(|select, window, cx| select.focus(window, cx));
    }
    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.run_until_parked();
            self.cx.update(|window, cx| window.render_frame(cx));
        }
    }
    fn is_open(&mut self) -> bool {
        self.read(SelectState::is_open)
    }
    /// Whether the trigger, rather than the menu, has the focus.
    fn trigger_focused(&mut self) -> bool {
        let select = self.select.clone();
        let open = self.is_open();
        self.cx
            .update(|window, cx| !open && select.focus_handle(cx).is_focused(window))
    }
    fn menu_focused(&mut self) -> bool {
        let select = self.select.clone();
        let open = self.is_open();
        self.cx
            .update(|window, cx| open && select.focus_handle(cx).is_focused(window))
    }
    fn events(&mut self) -> Vec<SelectEvent<T>> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

fn mount<T: SelectValue>(cx: &mut TestAppContext, builder: SelectBuilder<T>) -> Mounted<'_, T> {
    cx.update(crate::init);
    let log = Log::default();
    let mut built = None;
    let (page, cx) = cx.add_window_view(|window, cx| {
        let select = builder.build(window, cx);
        let log = log.clone();
        App::subscribe(cx, &select, move |_, event: &SelectEvent<T>, _| {
            log.borrow_mut().push(event.clone())
        })
        .detach();
        built = Some(select.clone());
        Page {
            select,
            props: SelectProps::default(),
            renders: Rc::default(),
            confirms: Rc::default(),
        }
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    Mounted {
        select: built.unwrap_or_else(|| unreachable!()),
        page,
        log,
        cx,
    }
}

fn languages() -> SelectBuilder {
    SelectState::builder().options(["Rust", "Go", "C++"])
}

fn changed(label: &'static str, source: Source) -> SelectEvent {
    SelectEvent::Changed(Some(label.into()), source)
}

const OPENED: SelectEvent = SelectEvent::OpenChanged(true);
const CLOSED: SelectEvent = SelectEvent::OpenChanged(false);

#[guiraffe_gpui::test]
fn every_opening_key_opens_and_focuses_the_menu(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages());
    m.focus();
    for key in ["up", "down", "enter", "space"] {
        assert!(m.trigger_focused());
        m.keys(key);
        assert!(m.menu_focused(), "{key}");
        assert_eq!(m.events(), [OPENED], "{key} opens without picking");
        m.keys("escape");
        assert!(m.trigger_focused(), "Escape returns the focus");
        assert_eq!(m.events(), [CLOSED]);
    }
    let confirms = m.cx.update(|_, cx| m.page.read(cx).confirms.get());
    assert_eq!(confirms, 0, "the select consumes Confirm");
}

#[guiraffe_gpui::test]
fn enter_and_space_pick_the_highlighted_option(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages().selected(0));
    m.focus();
    m.keys("enter down enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("Go", Source::Keyboard), CLOSED]
    );
    m.keys("space down space");
    assert_eq!(
        m.events(),
        [OPENED, changed("C++", Source::Keyboard), CLOSED]
    );
    assert!(m.trigger_focused());
    // Picking the selected option again only closes the menu.
    m.keys("enter enter");
    assert_eq!(m.events(), [OPENED, CLOSED]);
    assert_eq!(m.read(SelectState::selected), Some(2));
}

#[guiraffe_gpui::test]
fn a_click_on_a_row_picks_it(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages());
    m.cx.update(|window, cx| {
        window.click("input", cx);
        window.render_frame(cx);
        window.click(SharedString::from("list-item-0,1"), cx);
    });
    m.cx.run_until_parked();
    assert_eq!(m.events(), [OPENED, changed("Go", Source::Pointer), CLOSED]);
}

#[guiraffe_gpui::test]
fn space_in_the_search_field_is_text(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        SelectState::builder()
            .options(["Lima", "New York", "Oslo"])
            .searchable(true),
    );
    m.focus();
    m.keys("space");
    assert!(m.menu_focused());
    m.keys("n e w space y");
    assert!(m.is_open(), "a space in the query does not pick");
    m.keys("enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("New York", Source::Keyboard), CLOSED]
    );
    // The query is gone: every option is back and the highlight is on the selected one.
    m.keys("enter down enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("Oslo", Source::Keyboard), CLOSED]
    );
}

#[guiraffe_gpui::test]
fn a_disabled_select_does_not_open(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages());
    m.focus();
    m.props(SelectProps {
        disabled: true,
        ..SelectProps::default()
    });
    m.keys("down enter space");
    m.update(|select, window, cx| select.set_open(true, window, cx));
    m.cx.update(|window, cx| {
        window.click("input", cx);
        assert_eq!(window.find("select").disabled(), Some(true));
    });
    assert!(!m.is_open());
    // Enabled again by the element, it is still disabled by its state.
    m.props(SelectProps::default());
    m.update(|select, _, cx| select.set_disabled(true, cx));
    m.update(|select, window, cx| select.set_open(true, window, cx));
    assert!(!m.is_open());
    m.update(|select, _, cx| select.set_disabled(false, cx));
    m.update(|select, window, cx| select.set_open(true, window, cx));
    assert!(m.is_open());
    assert_eq!(m.events(), [OPENED]);
}

#[guiraffe_gpui::test]
fn disabled_options_cannot_be_picked(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        SelectState::builder().options([
            SelectOption::new(1, "Main"),
            SelectOption::new(2, "Remote").disabled(true),
        ]),
    );
    m.focus();
    m.keys("enter down down enter");
    assert_eq!(
        m.events(),
        [SelectEvent::OpenChanged(true)],
        "Enter on it leaves the menu open"
    );
    let picked = m.update(|select, window, cx| {
        select.apply(
            Some(1),
            &mut guiraffe_core::protocol::ActionContext::new(Source::Host, Some(window), cx),
        )
    });
    assert_eq!(picked, Err(ActionError::Disabled));
    assert_eq!(m.read(SelectState::selected), None);
}

#[guiraffe_gpui::test]
fn only_a_cleanable_select_can_be_cleared(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages().selected(1));
    let clear = Action {
        name: names::SELECT.into(),
        payload: Value::Null,
    };
    assert_eq!(SelectState::<SharedString>::decode(&clear), Ok(None));
    let refused = m.update(|select, window, cx| {
        select.apply(
            None,
            &mut guiraffe_core::protocol::ActionContext::new(Source::Host, Some(window), cx),
        )
    });
    assert!(matches!(refused, Err(ActionError::Invalid(_))));
    assert_eq!(m.read(SelectState::selected), Some(1));

    m.props(SelectProps {
        cleanable: true,
        ..SelectProps::default()
    });
    m.cx.update(|window, cx| window.click("clean", cx));
    m.cx.run_until_parked();
    assert_eq!(
        m.events(),
        [SelectEvent::Changed(None, Source::Pointer)],
        "the clear button does not open the menu"
    );
    assert_eq!(m.read(SelectState::selected), None);
    m.update(|select, _, cx| select.set_selected(Some(0), cx));
    let cleared = m.update(|select, window, cx| {
        select.apply(
            None,
            &mut guiraffe_core::protocol::ActionContext::new(Source::Host, Some(window), cx),
        )
    });
    assert_eq!(cleared, Ok(Outcome(Value::Null)));
    assert_eq!(m.events(), [SelectEvent::Changed(None, Source::Host)]);
}

#[guiraffe_gpui::test]
fn groups_count_their_options_in_one_run(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        SelectState::builder()
            .groups([
                SelectGroup::new("A", ["Apple", "Avocado"]),
                SelectGroup::new("B", ["Banana", "Blueberry", "Blackberry"]),
            ])
            .selected(3),
    );
    assert_eq!(
        m.read(|select| select.selected_label().cloned()).as_deref(),
        Some("Blueberry")
    );
    m.focus();
    m.keys("enter up up enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("Avocado", Source::Keyboard), CLOSED]
    );
    assert_eq!(m.read(SelectState::selected), Some(1));
}

#[guiraffe_gpui::test]
fn a_host_write_reaches_an_open_filtered_menu(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages().searchable(true));
    m.focus();
    m.keys("enter r u");
    // The query hides "Go"; it is still selected, and shown once the query is gone.
    assert!(m.update(|select, _, cx| select.set_selected_value(&"Go".into(), cx)));
    assert_eq!(m.read(SelectState::selected), Some(1));
    m.keys("escape");
    assert_eq!(m.events(), [OPENED, CLOSED], "a host write reports nothing");
    m.keys("enter down enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("C++", Source::Keyboard), CLOSED]
    );
    assert!(!m.update(|select, _, cx| select.set_selected_value(&"Zig".into(), cx)));
    assert_eq!(m.read(SelectState::selected), None);
}

#[guiraffe_gpui::test]
fn new_options_keep_the_selected_and_the_highlighted_value(cx: &mut TestAppContext) {
    let mut m = mount(
        cx,
        SelectState::builder()
            .options(["main", "topic", "release"])
            .selected(0),
    );
    m.focus();
    m.keys("enter down");
    m.update(|select, _, cx| select.set_options(["release", "main", "topic"], cx));
    m.cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(m.read(SelectState::selected), Some(1));
    m.keys("enter");
    assert_eq!(
        m.events(),
        [OPENED, changed("topic", Source::Keyboard), CLOSED],
        "the highlight stayed on the same option"
    );
    m.update(|select, _, cx| select.set_options(["replacement", "other"], cx));
    assert_eq!(m.read(SelectState::selected), None);
    assert!(m.events().is_empty());
}

#[guiraffe_gpui::test]
fn it_reads_out_its_value_and_name(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages().label("Language"));
    let read = |m: &mut Mounted<SharedString>| {
        m.cx.update(|window, _| {
            let select = window.find("select");
            (
                select.label().map(str::to_owned),
                select.value().map(str::to_owned),
                select.expanded(),
            )
        })
    };
    let says =
        |label: &str, value: &str, open| (Some(label.into()), Some(value.into()), Some(open));
    assert_eq!(read(&mut m), says("Language", "Please select", false));
    let props = SelectProps {
        placeholder: Some("Choose".into()),
        accessibility_label: Some("Programming language".into()),
        title_prefix: Some("Uses ".into()),
        ..SelectProps::default()
    };
    m.props(props);
    assert_eq!(read(&mut m), says("Programming language", "Choose", false));
    m.update(|select, _, cx| select.set_selected(Some(0), cx));
    m.update(|select, window, cx| select.set_open(true, window, cx));
    m.cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        read(&mut m),
        says("Programming language", "Uses Rust", true)
    );
}

/// Drawing a select again changes nothing in it: the page around it, which reads its
/// selection, is not built again for it.
#[guiraffe_gpui::test]
fn drawing_a_select_again_leaves_the_page_around_it_retained(cx: &mut TestAppContext) {
    let m = mount(cx, languages());
    m.cx.update(|window, cx| window.draw(cx).clear(cx));
    m.cx.update(|window, cx| window.draw(cx).clear(cx));
    let renders = m.cx.update(|_, cx| m.page.read(cx).renders.clone());
    let before = renders.get();
    for _ in 0..3 {
        m.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert_eq!(renders.get(), before, "the page was built again");
}

/// An app that never opens a select pays for no list and no search field.
#[guiraffe_gpui::test]
fn the_menu_is_made_when_it_first_opens(cx: &mut TestAppContext) {
    let mut m = mount(cx, languages());
    assert!(!m.read(SelectState::has_menu));
    m.update(|select, window, cx| select.set_open(true, window, cx));
    assert!(m.read(SelectState::has_menu));
}

/// A highlighted or hovered row passes its content `accent_foreground`, the colour the
/// theme pairs with its accent fill.
#[guiraffe_gpui::test]
fn a_row_on_the_accent_fill_uses_its_foreground(cx: &mut TestAppContext) {
    use super::row::SelectRow;
    use guiraffe_core::props::Selectable as _;
    use guiraffe_core::{ActiveTheme as _, Theme};
    use guiraffe_gpui::{Hsla, Modifiers, RenderOnce};

    #[derive(IntoElement)]
    struct Content(Rc<Cell<Option<Hsla>>>);
    impl RenderOnce for Content {
        fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
            self.0.set(Some(window.text_style().color));
            div().w(px(80.)).h(px(16.))
        }
    }
    struct Row(bool, Rc<Cell<Option<Hsla>>>);
    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            SelectRow::new(0, Default::default())
                .selected(self.0)
                .child(Content(self.1.clone()))
        }
    }

    cx.update(crate::init);
    let (page, accent) = cx.update(|cx| {
        cx.global_mut::<Theme>().colors.accent_foreground = guiraffe_gpui::red();
        (cx.theme().foreground, cx.theme().accent_foreground)
    });
    assert_ne!(page, accent);
    for (selected, hovered, expected) in [
        (true, false, accent),
        (false, false, page),
        (false, true, accent),
    ] {
        let color = Rc::new(Cell::new(None));
        let (_, cx) = cx.add_window_view(|_, _| Row(selected, color.clone()));
        cx.update(|window, cx| window.render_frame(cx));
        if hovered {
            let over = guiraffe_gpui::point(px(20.), px(10.));
            cx.simulate_mouse_move(over, None, Modifiers::none());
            cx.update(|window, cx| window.render_frame(cx));
        }
        assert_eq!(color.get(), Some(expected), "{selected} {hovered}");
    }
}
