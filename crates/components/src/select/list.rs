use super::{
    SelectState, SelectValue,
    options::{Options, Section, index_at, path_of},
    row::SelectRow,
    state::pick,
};
use crate::drawn_size::{DrawnSize, FieldSized as _};
use crate::icon::Icon;
use crate::icon::IconName;
use crate::list::{ListDelegate, ListState};
use guiraffe_core::props::Disableable as _;
use guiraffe_core::protocol::Source;
use guiraffe_core::{ActiveTheme as _, IndexPath};
use guiraffe_gpui::h_flex;
use guiraffe_gpui::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Styled as _, Task, WeakEntity,
    Window, div, px,
};
use std::rc::Rc;

pub(super) type Empty = Rc<dyn Fn(&mut Window, &App) -> AnyElement>;

/// The open menu's rows: the options the query leaves, and the highlighted one.
pub(super) struct OptionList<T: SelectValue> {
    select: WeakEntity<SelectState<T>>,
    options: Rc<Options<T>>,
    sections: Vec<Section>,
    query: String,
    /// The option with the check mark.
    selected: Option<usize>,
    highlighted: Option<IndexPath>,
    pub(super) size: DrawnSize,
    pub(super) empty: Option<Empty>,
}

impl<T: SelectValue> OptionList<T> {
    pub(super) fn new(
        select: WeakEntity<SelectState<T>>,
        options: Rc<Options<T>>,
        selected: Option<usize>,
    ) -> Self {
        Self {
            select,
            sections: options.matching(""),
            options,
            query: String::new(),
            selected,
            highlighted: None,
            size: DrawnSize::inherited(),
            empty: None,
        }
    }

    /// Take the select's options and selection, and return the row to highlight: the
    /// selected one, or after the options changed the one that was highlighted.
    pub(super) fn sync(
        &mut self,
        options: &Rc<Options<T>>,
        selected: Option<usize>,
    ) -> Option<IndexPath> {
        self.selected = selected;
        if Rc::ptr_eq(options, &self.options) {
            return self.selected_path();
        }
        let highlighted = self
            .highlighted
            .and_then(|path| index_at(&self.sections, path))
            .and_then(|index| self.options.get(index))
            .and_then(|option| options.position(&option.value));
        self.options = options.clone();
        self.sections = options.matching(&self.query);
        highlighted.and_then(|index| path_of(&self.sections, index))
    }

    pub(super) fn selected_path(&self) -> Option<IndexPath> {
        path_of(&self.sections, self.selected?)
    }
}

impl<T: SelectValue> ListDelegate for OptionList<T> {
    type Item = SelectRow;

    fn sections_count(&self, _: &App) -> usize {
        self.sections.len()
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.sections
            .get(section)
            .map_or(0, |section| section.rows.len())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let title = self.sections.get(section)?.title.clone()?;
        Some(
            div()
                .py_0p5()
                .px_2()
                .field_row(self.size, cx)
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
    }

    fn render_item(
        &mut self,
        path: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<SelectRow> {
        let index = index_at(&self.sections, path)?;
        let option = self.options.get(index)?;
        let content = match &option.row {
            Some(row) => row(window, cx),
            None => option.label.clone().into_any_element(),
        };
        Some(
            SelectRow::new(path.row, self.size)
                .checked(self.selected == Some(index))
                .disabled(option.disabled)
                .child(div().min_w_0().truncate().child(content)),
        )
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(index) = self
            .highlighted
            .and_then(|path| index_at(&self.sections, path))
        else {
            return;
        };
        if self.options.get(index).is_none_or(|option| option.disabled) {
            return;
        }
        let source = if window.last_input_was_keyboard() {
            Source::Keyboard
        } else {
            Source::Pointer
        };
        // The list is being updated here, and closing the menu updates it again.
        let select = self.select.clone();
        window.defer(cx, move |window, cx| {
            pick(&select, Some(index), source, window, cx);
            select
                .update(cx, |select, cx| {
                    select.set_open(false, window, cx);
                    select.focus(window, cx);
                })
                .ok();
        });
    }

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_owned();
        self.sections = self.options.matching(query);
        Task::ready(())
    }

    fn set_selected_index(
        &mut self,
        path: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.highlighted = path;
    }

    fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        match &self.empty {
            Some(empty) => empty(window, cx),
            None => h_flex()
                .justify_center()
                .py_6()
                .text_color(cx.theme().muted_foreground.opacity(0.6))
                .child(Icon::new(IconName::Inbox).size(px(28.)))
                .into_any_element(),
        }
    }
}
