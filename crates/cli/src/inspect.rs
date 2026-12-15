//! `guiraffe mcp` and `guiraffe test --script`: the inspect and drive API of a
//! running app, over MCP or a local socket.
//!
//! The app runs headless (the snapshot renderer), so the tools work without a
//! display server.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{Context, Entity, HeadlessAppContext, Render, Window, div, px, size};
use guiraffe_test::drive::Driver;
use guiraffe_test::inspect::{EventSink, HeadlessTarget, InspectTarget};
use guiraffe_test::replay::Script;
use guiraffe_test::transport::Server;
use guiraffe_ui::{DataUi, Document, NoLogic, Registry};

/// Serves the API as MCP tools over stdio.
///
/// The app is the document given, or an empty screen.
pub fn mcp(document: Option<&Path>) -> Result<()> {
    with_app(document, |server| {
        let stdin = std::io::stdin();
        let mut stdout = std::io::stdout();
        let mut reader = stdin.lock();
        let mut line = String::new();
        while guiraffe_test::transport::read_request(&mut reader, &mut line)
            .context("read a request")?
        {
            if line.trim().is_empty() {
                continue;
            }
            if let Some(answer) = guiraffe_test::transport::mcp(&line, server) {
                writeln!(stdout, "{answer}")?;
                stdout.flush()?;
            }
        }
        Ok(())
    })
}

/// Runs a recorded script again and answers with the failures.
///
/// The answer is `true` when every assertion held.
pub fn script(path: &Path, document: Option<&Path>) -> Result<bool> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let script = Script::from_json(&text).context("the script is not a script")?;
    with_app(document, |server| {
        let result = guiraffe_test::replay::run(server.driver_mut(), &script);
        for step in &result.steps {
            for failure in &step.failures {
                println!("{}: {failure}", step.action);
            }
        }
        Ok(result.ok())
    })
}

/// Runs the app headless and hands the server to `f`.
///
/// The app runs in the headless context, which has the renderer of the
/// snapshots: a capture of the window is a picture, and the app needs no
/// display server.
fn with_app<R>(
    document: Option<&Path>,
    f: impl FnOnce(&mut Server<'_, HeadlessTarget<'_>>) -> Result<R>,
) -> Result<R> {
    let text = document
        .map(std::fs::read_to_string)
        .transpose()
        .with_context(|| "reading the document")?;
    let doc = text
        .as_deref()
        .and_then(|text| Document::from_json(text).ok());
    let events = EventSink::new();
    let app_events = events.clone();
    let assets = Arc::new(guiraffe_icons::GuiraffeAssets::default());
    let mut cx = HeadlessAppContext::with_platform(
        guiraffe_gpui::platform::current_platform(true).text_system(),
        assets,
        guiraffe_gpui::platform::current_headless_renderer,
    );
    let window = cx
        .open_window(size(px(1280.), px(800.)), move |window, app| {
            crate::preview::init_document_widgets(app);
            let view = app.new(|cx| AppRoot {
                ui: doc.and_then(|doc| {
                    DataUi::new(&doc, Arc::new(Registry::for_app(cx)), NoLogic, cx).ok()
                }),
                events: app_events,
            });
            guiraffe_overlays::root(view, window, app)
        })
        .context("open the headless window")?;
    let mut target = HeadlessTarget::new(&mut cx, window.into());
    target.park();
    let driver = Driver::new(&mut target, events);
    let mut server = Server::new(driver);
    f(&mut server)
}

/// The root of the headless app: the document, when there is one.
struct AppRoot {
    ui: Option<Entity<DataUi>>,
    events: EventSink,
}

impl Render for AppRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl guiraffe_gpui::IntoElement {
        let _ = &self.events;
        match &self.ui {
            Some(ui) => div().size_full().child(ui.clone()),
            None => div().size_full(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_app;
    use guiraffe_test::inspect::NodeId;

    #[test]
    fn headless_inspection_uses_the_native_document_registry() -> anyhow::Result<()> {
        let document = tempfile::NamedTempFile::new()?;
        std::fs::write(
            document.path(),
            r#"{"version":1,"root":{"kind":"center","props":{"min-height":240},
                "children":[{"kind":"button","id":"document-button",
                "props":{"label":"Inspect me"}}]}}"#,
        )?;
        with_app(Some(document.path()), |server| {
            let layout = server
                .driver_mut()
                .layout(Some(&NodeId::from("document-button")));
            let node = layout
                .nodes
                .first()
                .expect("the document button is painted");
            assert!(node.layout.bounds.y > 72., "{node:?}");
            Ok(())
        })
    }
}
