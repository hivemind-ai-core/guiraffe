//! A disabled control marks its accessibility node disabled.
#![allow(clippy::unwrap_used, reason = "test assertions")]
use std::sync::{Arc, Mutex};

use gpui::{Context, IntoElement, Render, RenderOnce, TestAppContext, canvas};

use crate::button::ButtonFrame as Button;
use crate::{checkbox::base::Checkbox, switch::base::Switch};
use gpui::{Element, Window, accesskit};

/// The accessibility node a rendered control writes.
fn node_of(element: impl IntoElement) -> accesskit::Node {
    let element = element.into_element();
    let mut node = accesskit::Node::new(element.a11y_role().unwrap_or(gpui::Role::Unknown));
    element.write_a11y_info(&mut node);
    node
}

type Captured = Arc<Mutex<Vec<(&'static str, bool, accesskit::Node)>>>;

struct Probe {
    captured: Captured,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let captured = self.captured.clone();
        canvas(
            move |_, window, cx| {
                let mut nodes = captured.lock().unwrap();
                nodes.clear();
                for disabled in [false, true] {
                    nodes.push((
                        "button",
                        disabled,
                        node_of(Button::new("button").disabled(disabled).render(window, cx)),
                    ));
                    nodes.push((
                        "switch",
                        disabled,
                        node_of(Switch::new("switch").disabled(disabled).render(window, cx)),
                    ));
                    nodes.push((
                        "checkbox",
                        disabled,
                        node_of(
                            Checkbox::new("checkbox")
                                .disabled(disabled)
                                .render(window, cx),
                        ),
                    ));
                }
            },
            |_, _, _, _| {},
        )
    }
}

#[gpui::test]
fn a_disabled_control_marks_its_node_disabled(cx: &mut TestAppContext) {
    let captured: Captured = Arc::default();
    let (_, cx) = cx.add_window_view({
        let captured = captured.clone();
        move |_, _| Probe { captured }
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let nodes = captured.lock().unwrap();
    assert_eq!(nodes.len(), 6);
    for (name, disabled, node) in nodes.iter() {
        assert_ne!(node.role(), gpui::Role::Unknown, "{name} wrote no node");
        assert_eq!(node.is_disabled(), *disabled, "{name}, disabled {disabled}");
    }
}

struct Observed {
    disabled: bool,
}

impl Render for Observed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Switch::new("switch").disabled(self.disabled)
    }
}

#[gpui::test]
fn the_test_support_snapshot_sees_the_flag(cx: &mut TestAppContext) {
    for disabled in [false, true] {
        let (_, cx) = cx.add_window_view(move |_, _| Observed { disabled });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let snapshot = guiraffe_gpui::test_support::find(window, &[], &"switch".into())
                .expect("switch is observed");
            assert_eq!(snapshot.disabled(), disabled.then_some(true));
        });
    }
}
