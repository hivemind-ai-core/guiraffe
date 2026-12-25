//! A `HoverCard` inside a text view's inline element: built only on hover, centred under
//! its mention, and the mention still copies atomically. (Moved out of guiraffe-text in #299,
//! which no longer depends on Base.)
// Kit tests as they moved (plan #299 R3).
#![allow(clippy::unwrap_used)]

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, TestAppContext, Window, div, point, px,
};
use guiraffe_components::HoverCard;
use guiraffe_components::kit::base::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, SelectionFormat, TextSelectionLayer, TextView, TextViewState,
};
use markdown::mdast;

struct Mention {
    builds: Arc<AtomicUsize>,
}

impl MarkdownPlugin for Mention {
    fn name(&self) -> &str {
        "mention"
    }

    fn parse(&self, node: &mdast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let mdast::Node::Link(link) = node else {
            return None;
        };
        let handle = link.url.strip_prefix("mention:")?;
        Some(MarkdownNode::new("mention", ()).text(format!("@{handle}")))
    }

    fn render_inline(
        &self,
        _: &MarkdownNode,
        _: &InlineRenderContext,
        _: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let builds = self.builds.clone();
        Some(InlineElement::new(
            HoverCard::new("mention-hover")
                .anchor(gpui::Anchor::TopCenter)
                .appearance(false)
                .trigger(
                    div()
                        .debug_selector(|| "mention-trigger".into())
                        .child("@member"),
                )
                .content(move |_, _, cx| {
                    builds.fetch_add(1, Ordering::Relaxed);
                    div().id("hover-content").child(cx.new(|_| Card))
                }),
        ))
    }
}

struct Card;

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "inline-test-card".into())
            .w(px(120.))
            .h(px(40.))
            .child("Member profile")
    }
}

struct Host {
    view: Entity<TextViewState>,
    extensions: MarkdownExtensions,
    format: SelectionFormat,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pl(px(150.))
            .w(px(300.))
            .text_size(px(16.))
            .child(TextSelectionLayer)
            .child(
                TextView::new(&self.view)
                    .selection_format(self.format)
                    .markdown_extensions(self.extensions.clone()),
            )
    }
}

#[gpui::test]
fn inline_hover_card_is_lazy_and_retains_atomic_copy(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::kit::base::init);
    let builds = Arc::new(AtomicUsize::new(0));
    let source = "[@member](mention:member)";
    let extensions = MarkdownExtensions::default().plugin(Mention {
        builds: builds.clone(),
    });
    let (root, cx) = cx.add_window_view(|_, cx| Host {
        view: cx.new(|cx| TextViewState::markdown(source, cx)),
        extensions,
        format: SelectionFormat::Plain,
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        builds.load(Ordering::Relaxed),
        0,
        "the card is built lazily"
    );
    let bounds = cx
        .debug_bounds("mention-trigger")
        .expect("the mention is painted");
    cx.update(|window, cx| {
        window.simulate_mouse_move(point(bounds.right() - px(1.), bounds.center().y), cx)
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        builds.load(Ordering::Relaxed) > 0,
        "hover did not build the card"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let card = cx
        .debug_bounds("inline-test-card")
        .expect("hover card should be painted");
    assert!(
        (card.center().x - bounds.center().x).abs() < px(1.),
        "card {card:?} must be centered on mention {bounds:?}"
    );
    assert!(
        card.top() >= bounds.bottom(),
        "card should be below the mention"
    );
    let view = root.read_with(cx, |root, _| root.view.clone());
    for (format, expected) in [
        (SelectionFormat::Plain, "@member"),
        (SelectionFormat::Source, source),
    ] {
        root.update(cx, |root, cx| {
            root.format = format;
            cx.notify();
        });
        view.update(cx, |view, cx| {
            view.set_selection_format(format, cx);
            view.select_all(cx);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            view.read_with(cx, |view, _| view.selected_text()).trim(),
            expected
        );
    }
}
