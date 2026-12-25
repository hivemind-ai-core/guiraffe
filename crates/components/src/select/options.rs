use guiraffe_core::IndexPath;
use guiraffe_gpui::{AnyElement, App, IntoElement, SharedString, Window};
use std::{ops::Range, rc::Rc};

/// Bounds on a select's value: a store enum or any comparable value.
pub trait SelectValue: Clone + PartialEq + 'static {}
impl<T: Clone + PartialEq + 'static> SelectValue for T {}

type Content = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// One choice of a select: a value and the label that names it.
///
/// A label converts to an option whose value is the label, and a `(value, label)` pair to
/// an option with that value.
#[derive(Clone)]
pub struct SelectOption<T = SharedString> {
    pub(super) value: T,
    pub(super) label: SharedString,
    pub(super) disabled: bool,
    pub(super) row: Option<Content>,
    pub(super) title: Option<Content>,
}

impl<T> SelectOption<T> {
    /// The label is what the row and trigger show, what a search matches and what a screen
    /// reader reads.
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            disabled: false,
            row: None,
            title: None,
        }
    }

    /// Show the option greyed out; it cannot be picked.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draw the menu row's content instead of the plain label. Every row must keep the same
    /// height.
    pub fn row<E: IntoElement>(
        mut self,
        content: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.row = Some(Rc::new(move |window, cx| {
            content(window, cx).into_any_element()
        }));
        self
    }

    /// Draw the trigger's content while this option is selected, instead of the label.
    /// The label stays the accessible value.
    pub fn title<E: IntoElement>(
        mut self,
        content: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.title = Some(Rc::new(move |window, cx| {
            content(window, cx).into_any_element()
        }));
        self
    }
}

impl From<SharedString> for SelectOption<SharedString> {
    fn from(label: SharedString) -> Self {
        Self::new(label.clone(), label)
    }
}
impl From<&'static str> for SelectOption<SharedString> {
    fn from(label: &'static str) -> Self {
        SharedString::from(label).into()
    }
}
impl From<String> for SelectOption<SharedString> {
    fn from(label: String) -> Self {
        SharedString::from(label).into()
    }
}
impl<T, L: Into<SharedString>> From<(T, L)> for SelectOption<T> {
    fn from((value, label): (T, L)) -> Self {
        Self::new(value, label)
    }
}

/// A titled run of options in the menu.
#[derive(Clone)]
pub struct SelectGroup<T = SharedString> {
    title: SharedString,
    options: Vec<SelectOption<T>>,
}

impl<T> SelectGroup<T> {
    pub fn new(
        title: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SelectOption<T>>>,
    ) -> Self {
        Self {
            title: title.into(),
            options: options.into_iter().map(Into::into).collect(),
        }
    }
}

/// The options of a select, numbered from 0 across every group.
pub(super) struct Options<T> {
    items: Vec<SelectOption<T>>,
    /// Each group's title and its options. Ungrouped options are one group with no title.
    groups: Vec<(Option<SharedString>, Range<usize>)>,
}

impl<T> Default for Options<T> {
    fn default() -> Self {
        Self::flat(Vec::new())
    }
}

/// A menu section: the options of one group that match the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Section {
    pub(super) title: Option<SharedString>,
    pub(super) rows: Vec<usize>,
}

impl<T> Options<T> {
    pub(super) fn flat(items: Vec<SelectOption<T>>) -> Self {
        let all = 0..items.len();
        Self {
            items,
            groups: vec![(None, all)],
        }
    }

    pub(super) fn grouped(groups: impl IntoIterator<Item = SelectGroup<T>>) -> Self {
        let mut items = Vec::new();
        let groups = groups
            .into_iter()
            .map(|group| {
                let start = items.len();
                items.extend(group.options);
                (Some(group.title), start..items.len())
            })
            .collect();
        Self { items, groups }
    }

    pub(super) fn get(&self, index: usize) -> Option<&SelectOption<T>> {
        self.items.get(index)
    }

    /// The sections left by `query`: options whose label contains it, whatever the case.
    pub(super) fn matching(&self, query: &str) -> Vec<Section> {
        let query = query.to_lowercase();
        self.groups
            .iter()
            .map(|(title, range)| Section {
                title: title.clone(),
                rows: range
                    .clone()
                    .filter(|&ix| {
                        query.is_empty()
                            || self
                                .items
                                .get(ix)
                                .is_some_and(|item| item.label.to_lowercase().contains(&query))
                    })
                    .collect(),
            })
            .filter(|section| !section.rows.is_empty())
            .collect()
    }
}

impl<T: PartialEq> Options<T> {
    pub(super) fn position(&self, value: &T) -> Option<usize> {
        self.items.iter().position(|item| item.value == *value)
    }
}

/// Where the option numbered `index` is shown, if the query left it.
pub(super) fn path_of(sections: &[Section], index: usize) -> Option<IndexPath> {
    sections.iter().enumerate().find_map(|(section, shown)| {
        let row = shown.rows.iter().position(|&ix| ix == index)?;
        Some(IndexPath::new(row).section(section))
    })
}

/// The number of the option shown at `path`.
pub(super) fn index_at(sections: &[Section], path: IndexPath) -> Option<usize> {
    sections.get(path.section)?.rows.get(path.row).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(sections: &[Section]) -> Vec<Vec<usize>> {
        sections
            .iter()
            .map(|section| section.rows.clone())
            .collect()
    }

    #[test]
    fn a_query_keeps_option_numbers() {
        let options = Options::flat(["Rust", "Go", "Ruby"].map(SelectOption::from).to_vec());
        let shown = options.matching("ru");
        assert_eq!(rows(&shown), [[0, 2]]);
        assert_eq!(index_at(&shown, IndexPath::new(1)), Some(2));
        assert_eq!(path_of(&shown, 2), Some(IndexPath::new(1)));
        assert_eq!(path_of(&shown, 1), None);
        assert_eq!(index_at(&shown, IndexPath::new(2)), None);
        assert_eq!(rows(&options.matching("")), [[0, 1, 2]]);
        assert!(options.matching("zig").is_empty());
    }

    #[test]
    fn groups_number_their_options_in_one_run() {
        let options = Options::grouped([
            SelectGroup::<SharedString>::new("Fruits", ["Apple", "Banana"]),
            SelectGroup::new("Berries", ["Blueberry", "Cranberry"]),
            SelectGroup::new("Nuts", ["Almond"]),
        ]);
        assert_eq!(options.position(&"Cranberry".into()), Some(3));

        let shown = options.matching("CRAN");
        assert_eq!(rows(&shown), [[3]]);
        assert_eq!(shown[0].title.as_deref(), Some("Berries"));
        assert_eq!(path_of(&shown, 3), Some(IndexPath::new(0)));

        let shown = options.matching("b");
        assert_eq!(rows(&shown), [vec![1], vec![2, 3]]);
        assert_eq!(path_of(&shown, 3), Some(IndexPath::new(1).section(1)));
        assert_eq!(index_at(&shown, IndexPath::new(1).section(1)), Some(3));
    }
}
