use crate::*;
use guiraffe_core::root::Root;
use guiraffe_gpui::{
    App, AppContext, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, TestAppContext, Window, WindowBounds, WindowHandle, WindowOptions, div, point,
    px, size, test::TestWindowExt,
};
use std::{cell::Cell, rc::Rc};
struct Host {
    commands: Commands,
    focus: FocusHandle,
    context: &'static str,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        CommandScope::new(&self.commands).size_full().child(
            div()
                .size_full()
                .key_context(self.context)
                .track_focus(&self.focus)
                .child(Menu::new("command-menu", &self.commands)),
        )
    }
}
fn id(value: &str) -> CommandId {
    CommandId::parse(value).expect("valid id")
}
fn open(cx: &mut TestAppContext, context: &'static str) -> (WindowHandle<Root>, Commands) {
    cx.update(init);
    cx.update(|cx| {
        let commands = Commands::new(cx);
        let service = commands.clone();
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(600.), px(500.)),
                    ))),
                    ..Default::default()
                },
                |window, cx| {
                    let host = cx.new(|cx| {
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        Host {
                            commands: service,
                            focus,
                            context,
                        }
                    });
                    guiraffe_overlays::root(host, window, cx)
                },
            )
            .expect("window");
        (handle, commands)
    })
}
fn counted(
    id_text: &str,
    title: &str,
    counter: Rc<Cell<usize>>,
) -> Command<impl Fn(&Payload, &mut CommandContext<'_>)> {
    Command::new(
        id(id_text),
        title,
        move |_: &Payload, _: &mut CommandContext<'_>| counter.set(counter.get() + 1),
    )
}
#[guiraffe_gpui::test]
fn native_shortcut_runs_once_and_chords_wait_for_completion(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let single = Rc::new(Cell::new(0));
    let chord = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(
                counted("save", "Save", single.clone())
                    .keybinding(Keybinding::parse("CTRL+SHIFT+S").expect("binding")),
                cx,
            )
            .expect("register");
        commands
            .register(
                counted("settings", "Settings", chord.clone())
                    .keybinding(Keybinding::parse("ctrl+k ctrl+s").expect("chord")),
                cx,
            )
            .expect("register");
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-shift-s", cx);
        window.press("ctrl-k", cx);
        assert_eq!(chord.get(), 0);
        window.press("ctrl-s", cx);
    })
    .expect("keys");
    cx.run_until_parked();
    assert_eq!(single.get(), 1);
    assert_eq!(chord.get(), 1);
}
#[guiraffe_gpui::test]
fn native_focus_context_and_disabled_guard_block_execution(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let blocked = Rc::new(Cell::new(0));
    let allowed = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(
                counted("terminal", "Terminal", blocked.clone())
                    .keybinding(Keybinding::parse("ctrl+t").expect("binding"))
                    .when(When::parse("Terminal").expect("when")),
                cx,
            )
            .expect("register");
        commands
            .register(
                counted("disabled", "Disabled", blocked.clone())
                    .keybinding(Keybinding::parse("ctrl+d").expect("binding"))
                    .enabled(false),
                cx,
            )
            .expect("register");
        commands
            .register(
                counted("editor", "Editor", allowed.clone())
                    .keybinding(Keybinding::parse("alt+enter").expect("binding"))
                    .when(When::parse("GrCommand > Editor && !Readonly").expect("when")),
                cx,
            )
            .expect("register");
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-t", cx);
        window.press("ctrl-d", cx);
        window.press("alt-enter", cx);
    })
    .expect("keys");
    cx.run_until_parked();
    assert_eq!(blocked.get(), 0);
    assert_eq!(allowed.get(), 1);
}
#[guiraffe_gpui::test]
fn menu_click_runs_handler_and_disabled_entry_cannot_run(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let count = Rc::new(Cell::new(0));
    let disabled = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(
                counted("file.save", "Save", count.clone()).category("File"),
                cx,
            )
            .expect("register");
        commands
            .register(
                counted("file.close", "Close", disabled.clone())
                    .category("File")
                    .enabled(false),
                cx,
            )
            .expect("register");
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("file.save", cx);
        window.click("file.close", cx);
    })
    .expect("click");
    cx.run_until_parked();
    assert_eq!(count.get(), 1);
    assert_eq!(disabled.get(), 0);
}
#[guiraffe_gpui::test]
fn noop_and_failed_mutations_do_not_notify_registry(cx: &mut TestAppContext) {
    let (_, commands) = open(cx, "Editor");
    cx.update(|cx| commands.register(counted("save", "Save", Rc::default()), cx))
        .expect("register");
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let out = notifications.clone();
    let _subscription =
        cx.update(|cx| cx.observe(commands.entity(), move |_, _| out.set(out.get() + 1)));
    cx.update(|cx| {
        assert!(!commands.set_enabled(&id("save"), true, cx).expect("noop"));
        assert!(
            !commands
                .set_keybinding(&id("save"), None, cx)
                .expect("noop")
        );
        assert!(!commands.set_contexts(ContextStack::default(), cx));
        assert!(!commands.unregister(&id("missing"), cx));
        let stored = commands.lookup(&id("save"), cx).expect("stored");
        assert!(!commands.replace(stored, cx).expect("noop"));
        assert!(
            commands
                .register(counted("save", "Duplicate", Rc::default()), cx)
                .is_err()
        );
        assert!(commands.set_enabled(&id("missing"), false, cx).is_err());
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 0);
    cx.update(|cx| {
        assert!(
            commands
                .set_enabled(&id("save"), false, cx)
                .expect("changed")
        )
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 1);
    cx.update(|cx| assert!(!commands.set_enabled(&id("save"), false, cx).expect("noop")));
    cx.run_until_parked();
    assert_eq!(notifications.get(), 1);
}
#[guiraffe_gpui::test]
fn rebinding_unregister_and_conflict_fallback_resolve_current_catalog(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let a = Rc::new(Cell::new(0));
    let b = Rc::new(Cell::new(0));
    cx.update(|cx| {
        for command in [
            counted("a", "Alpha", a.clone()),
            counted("b", "Beta", b.clone()),
        ] {
            commands
                .register(
                    command.keybinding(Keybinding::parse("ctrl+s").expect("binding")),
                    cx,
                )
                .expect("register");
        }
        assert_eq!(
            commands
                .binding_conflicts(&ContextStack::default(), cx)
                .len(),
            1
        );
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("first");
    assert_eq!(a.get(), 1);
    assert_eq!(b.get(), 0);
    cx.update(|cx| {
        commands
            .set_enabled(&id("a"), false, cx)
            .expect("disable winner");
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("fallback");
    assert_eq!(b.get(), 1);
    cx.update(|cx| {
        commands
            .set_keybinding(
                &id("b"),
                Some(Keybinding::parse("ctrl+o").expect("binding")),
                cx,
            )
            .expect("rebind");
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-s", cx);
        window.press("ctrl-o", cx);
    })
    .expect("rebind keys");
    assert_eq!(b.get(), 2);
    cx.update(|cx| assert!(commands.unregister(&id("b"), cx)));
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-o", cx))
        .expect("stale route");
    assert_eq!(b.get(), 2);
}
#[guiraffe_gpui::test]
fn handlers_can_mutate_the_registry_reentrantly(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let service = commands.clone();
    let counter = Rc::new(Cell::new(0));
    let output = counter.clone();
    cx.update(|cx| {
        commands.register(
            Command::new(
                id("once"),
                "Once",
                move |payload: &Payload, cx: &mut CommandContext<'_>| {
                    assert_eq!(payload.source(), Source::Shortcut);
                    output.set(output.get() + 1);
                    assert!(service.unregister(payload.id(), cx));
                },
            )
            .keybinding(Keybinding::parse("ctrl+r").expect("binding")),
            cx,
        )
    })
    .expect("register");
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-r", cx);
        window.press("ctrl-r", cx);
    })
    .expect("reentrant handler");
    assert_eq!(counter.get(), 1);
}
#[guiraffe_gpui::test]
fn services_are_window_local_and_init_preserves_the_default(cx: &mut TestAppContext) {
    let (a, first) = open(cx, "Editor");
    let (b, second) = open(cx, "Editor");
    let one = Rc::new(Cell::new(0));
    let two = Rc::new(Cell::new(0));
    cx.update(|cx| {
        first
            .register(
                counted("save", "One", one.clone())
                    .keybinding(Keybinding::parse("ctrl+s").expect("binding")),
                cx,
            )
            .expect("first");
        second
            .register(
                counted("save", "Two", two.clone())
                    .keybinding(Keybinding::parse("ctrl+s").expect("binding")),
                cx,
            )
            .expect("second");
        let default = registry(cx).expect("default");
        init(cx);
        assert_eq!(
            default.entity(),
            registry(cx).expect("same default").entity()
        );
    });
    cx.update_window(a.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("first key");
    assert_eq!(one.get(), 1);
    assert_eq!(two.get(), 0);
    cx.update_window(b.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("second key");
    assert_eq!(two.get(), 1);
}
#[guiraffe_gpui::test]
fn spotlight_snapshot_uses_legacy_type_and_live_execution_guard(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let count = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands.register(
            counted("save", "Save", count.clone())
                .category("File")
                .keywords("write disk"),
            cx,
        )
    })
    .expect("register");
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-shift-p", cx);
        window.input("sav", cx);
        commands
            .set_enabled(&id("save"), false, cx)
            .expect("disable after opening");
        window.press("enter", cx);
    })
    .expect("palette");
    cx.run_until_parked();
    assert_eq!(count.get(), 0);
    cx.update(|cx| {
        let projected: Vec<guiraffe_overlays::search::Command> =
            commands.spotlight_commands(&ContextStack::default(), cx);
        let command = projected.first().expect("entry");
        assert_eq!(command.id, "save");
        assert_eq!(command.label, "Save");
        assert!(command.keywords.contains("disk"));
        assert!(command.disabled);
    });
}
#[guiraffe_gpui::test]
fn pure_predicates_agree_with_native_gpui_for_supported_contexts(cx: &mut TestAppContext) {
    let _ = cx;
    for frames in [
        vec!["Workspace", "Editor mode=vim"],
        vec!["Workspace Readonly", "Editor"],
        vec!["Terminal"],
        vec!["Workspace", "Pane", "Editor"],
    ] {
        let mut pure = ContextStack::default();
        let mut native = Vec::new();
        for frame in frames {
            pure.push(WhenContext::parse(frame).expect("pure frame"));
            native.push(guiraffe_gpui::KeyContext::parse(frame).expect("native frame"));
        }
        for query in [
            "Editor",
            "!Readonly",
            "Editor && !Readonly",
            "Workspace > Editor",
            "Workspace > Pane > Editor",
            "Editor || Terminal",
            "mode == vim",
            "mode != vim",
            "(Editor || Terminal) && !Readonly",
        ] {
            let expected = guiraffe_gpui::KeyBindingContextPredicate::parse(query)
                .expect("native predicate")
                .depth_of(&native)
                .is_some();
            assert_eq!(
                When::parse(query).expect("pure predicate").matches(&pure),
                expected,
                "{query}"
            );
        }
    }
}

struct Consumer {
    commands: Commands,
    renders: guiraffe_test::render::RenderCounter,
}
impl Render for Consumer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        Menu::new("probe-menu", &self.commands)
    }
}
struct Leaf(usize);
impl Render for Leaf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.0.to_string())
    }
}
struct Probe {
    consumer: guiraffe_gpui::Entity<Consumer>,
    leaf: guiraffe_gpui::Entity<Leaf>,
}
impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.consumer.clone())
            .child(self.leaf.clone())
    }
}
#[guiraffe_gpui::test]
fn noop_registry_writes_do_not_invalidate_consumers_on_unrelated_frames(cx: &mut TestAppContext) {
    let commands = cx.update(Commands::new);
    cx.update(|cx| commands.register(counted("save", "Save", Rc::default()), cx))
        .expect("register");
    let renders = guiraffe_test::render::RenderCounter::new();
    let counter = renders.clone();
    let (probe, vcx) = cx.add_window_view(|_, cx| Probe {
        consumer: cx.new(|_| Consumer {
            commands: commands.clone(),
            renders: counter,
        }),
        leaf: cx.new(|_| Leaf(0)),
    });
    vcx.run_until_parked();
    let before = renders.get();
    vcx.update(|_, cx| {
        assert!(!commands.set_enabled(&id("save"), true, cx).expect("noop"));
        let leaf = probe.read(cx).leaf.clone();
        leaf.update(cx, |leaf, cx| {
            leaf.0 += 1;
            cx.notify();
        });
    });
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    assert_eq!(
        renders.get(),
        before,
        "no write leaked to registry consumers"
    );
    vcx.update(|_, cx| {
        assert!(
            commands
                .set_enabled(&id("save"), false, cx)
                .expect("actual change")
        )
    });
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    assert!(renders.get() > before, "a changed command redraws its menu");
}

#[guiraffe_gpui::test]
fn native_predicate_precedence_and_ancestor_matching_exhaustive(cx: &mut TestAppContext) {
    let _ = cx;
    let queries = [
        "Root && A > Editor",
        "Root > Editor && A",
        "Root > A || B",
        "A > !B && Editor",
        "(Root > Pane) > Editor",
        "Root > (A || B) > Editor",
        "!(A || B)",
        "Root > (Editor && !A)",
        "Root > !A || B",
        "mode == vim && Editor",
        "A || B && C",
        "(A || B) && C",
    ];
    for bits in 0u16..512 {
        let mut pure = ContextStack::default();
        let mut native = Vec::new();
        for (i, name) in ["Root", "Pane", "Editor"].into_iter().enumerate() {
            let mut frame = WhenContext::new(name).expect("context");
            let mut text = name.to_owned();
            for (j, flag) in ["A", "B", "C"].into_iter().enumerate() {
                if bits & (1 << (i * 3 + j)) != 0 {
                    frame.insert(flag, None).expect("flag");
                    text.push(' ');
                    text.push_str(flag);
                }
            }
            if i == 2 {
                frame.insert("mode", Some("vim")).expect("mode");
                text.push_str(" mode=vim");
            }
            pure.push(frame);
            native.push(guiraffe_gpui::KeyContext::parse(&text).expect("native frame"));
        }
        for query in queries {
            let expression = When::parse(query).expect("pure query");
            let expected = guiraffe_gpui::KeyBindingContextPredicate::parse(query)
                .expect("native query")
                .depth_of(&native)
                .is_some();
            assert_eq!(expression.matches(&pure), expected, "{query}: {bits}");
            let canonical = guiraffe_gpui::KeyBindingContextPredicate::parse(expression.as_str())
                .expect("canonical native syntax");
            assert_eq!(canonical.depth_of(&native).is_some(), expected);
        }
    }
    for invalid in ["!A == B", "A == B == C", "(A && B) == C"] {
        assert!(When::parse(invalid).is_err());
        assert!(guiraffe_gpui::KeyBindingContextPredicate::parse(invalid).is_err());
    }
}

guiraffe_gpui::actions!(commands_test, [AppAction]);
/// A host with an application-owned action, to prove command routes never break app keys.
struct AppHost {
    commands: Commands,
    focus: FocusHandle,
    app: Rc<Cell<usize>>,
}
impl Render for AppHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        div()
            .size_full()
            .key_context("Workspace")
            .on_action(move |_: &AppAction, _, _| app.set(app.get() + 1))
            .child(
                CommandScope::new(&self.commands).size_full().child(
                    div()
                        .size_full()
                        .key_context("Editor")
                        .track_focus(&self.focus),
                ),
            )
    }
}
fn open_app(cx: &mut TestAppContext, app: Rc<Cell<usize>>) -> (WindowHandle<AppHost>, Commands) {
    cx.update(init);
    cx.update(|cx| {
        // A workspace-level application binding: shallower than the command scope, so a
        // command route is tried first and must propagate when it does not handle the key.
        let os = cx.platform_info().os;
        cx.bind_default_keys([guiraffe_gpui::KeyBinding::new(
            "ctrl-d",
            AppAction,
            Some("Workspace"),
            os,
        )]);
        let commands = Commands::new(cx);
        let service = commands.clone();
        let handle = cx
            .open_window(WindowOptions::default(), |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    AppHost {
                        commands: service,
                        focus,
                        app,
                    }
                })
            })
            .expect("window");
        (handle, commands)
    })
}
fn routes(cx: &App, binding: &str) -> usize {
    cx.key_bindings()
        .borrow()
        .bindings()
        .filter(|b| {
            b.action()
                .as_any()
                .downcast_ref::<crate::service::InvokeBinding>()
                .is_some_and(|r| r.binding == binding)
        })
        .count()
}
#[guiraffe_gpui::test]
fn most_specific_context_wins_and_disabled_winner_falls_through(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let global = Rc::new(Cell::new(0));
    let editor = Rc::new(Cell::new(0));
    cx.update(|cx| {
        // "a-global" is first in catalog order; the Editor-scoped command is deeper.
        commands
            .register(
                counted("a-global", "A global", global.clone())
                    .keybinding(Keybinding::parse("ctrl+s").expect("binding")),
                cx,
            )
            .expect("global");
        commands
            .register(
                counted("b-editor", "B editor", editor.clone())
                    .keybinding(Keybinding::parse("ctrl+s").expect("binding"))
                    .when(When::parse("Editor").expect("when")),
                cx,
            )
            .expect("editor");
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("specific");
    assert_eq!((global.get(), editor.get()), (0, 1), "Editor binding wins");
    cx.update(|cx| {
        commands
            .set_enabled(&id("b-editor"), false, cx)
            .expect("disable");
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-s", cx))
        .expect("fallthrough");
    assert_eq!(
        (global.get(), editor.get()),
        (1, 1),
        "the disabled winner does not swallow the key"
    );
}
#[guiraffe_gpui::test]
fn disabled_command_lets_application_bindings_fire(cx: &mut TestAppContext) {
    let app = Rc::new(Cell::new(0));
    let (handle, commands) = open_app(cx, app.clone());
    let cmd = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(
                counted("dup", "Duplicate", cmd.clone())
                    .keybinding(Keybinding::parse("ctrl+d").expect("binding"))
                    .enabled(false),
                cx,
            )
            .expect("register");
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-d", cx))
        .expect("press");
    assert_eq!((cmd.get(), app.get()), (0, 1));
    cx.update(|cx| commands.set_enabled(&id("dup"), true, cx))
        .expect("enable");
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-d", cx))
        .expect("press");
    assert_eq!(
        (cmd.get(), app.get()),
        (1, 1),
        "enabled command consumes it"
    );
}
#[guiraffe_gpui::test]
fn a_panicking_command_is_contained_and_keeps_its_key(cx: &mut TestAppContext) {
    let app = Rc::new(Cell::new(0));
    let (handle, commands) = open_app(cx, app.clone());
    let reported = Rc::new(Cell::new(0));
    cx.update(|cx| {
        cx.set_panic_policy(guiraffe_gpui::PanicPolicy::Contain);
        let reported = reported.clone();
        cx.on_contained_panic(move |panic, _| {
            assert_eq!(panic.boundary, "command");
            reported.set(reported.get() + 1);
        })
        .detach();
        let explode =
            |_: &Payload, _: &mut CommandContext<'_>| -> () { panic!("command exploded") };
        commands
            .register(
                Command::new(id("dup"), "Duplicate", explode)
                    .keybinding(Keybinding::parse("ctrl+d").expect("binding")),
                cx,
            )
            .expect("register");
    });
    let result = cx
        .update_window(handle.into(), |_, window, cx| {
            commands.execute_in(&id("dup"), Source::Host, window, cx)
        })
        .expect("window");
    assert_eq!(result, Err(Error::HandlerPanicked("dup".into())));
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-d", cx))
        .expect("press");
    cx.run_until_parked();
    assert_eq!(reported.get(), 2);
    assert_eq!(
        app.get(),
        0,
        "the application's binding must not act instead"
    );

    struct Refuse;
    impl guiraffe_core::protocol::Interceptor for Refuse {
        fn before(
            &self,
            _: &guiraffe_core::protocol::ActionCall<'_>,
            _: &App,
        ) -> Result<(), guiraffe_core::protocol::ActionError> {
            Err(guiraffe_core::protocol::ActionError::ReadOnly)
        }
    }
    cx.update(|cx| guiraffe_core::protocol::ActionBus::add_interceptor(Rc::new(Refuse), cx));
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-d", cx))
        .expect("press");
    cx.run_until_parked();
    assert_eq!(reported.get(), 2, "the handler did not run");
    assert_eq!(app.get(), 0, "a refused command still owns its key");
}
#[guiraffe_gpui::test]
fn routes_are_refcounted_and_removed_without_touching_app_bindings(cx: &mut TestAppContext) {
    let app = Rc::new(Cell::new(0));
    let (handle, commands) = open_app(cx, app.clone());
    let cmd = Rc::new(Cell::new(0));
    let other = cx.update(Commands::new);
    cx.update(|cx| {
        for service in [&commands, &other] {
            service
                .register(
                    counted("dup", "Duplicate", cmd.clone())
                        .keybinding(Keybinding::parse("ctrl+d").expect("binding")),
                    cx,
                )
                .expect("register");
        }
        assert_eq!(routes(cx, "ctrl+d"), 1, "one native route per binding");
        assert!(commands.unregister(&id("dup"), cx));
        assert_eq!(routes(cx, "ctrl+d"), 1, "still held by the other service");
    });
    // Dropping the last handle on a service (an unmounted view) releases its routes.
    drop(other);
    // Entity release runs when the next update flushes effects.
    cx.update(|_| {});
    cx.update(|cx| assert_eq!(routes(cx, "ctrl+d"), 0, "last reference removes it"));
    cx.update_window(handle.into(), |_, window, cx| window.press("ctrl-d", cx))
        .expect("press");
    assert_eq!((cmd.get(), app.get()), (0, 1), "app binding still fires");
    cx.update(|cx| {
        commands
            .register(
                counted("dup", "Duplicate", cmd.clone())
                    .keybinding(Keybinding::parse("ctrl+d").expect("binding")),
                cx,
            )
            .expect("register again");
        commands
            .set_keybinding(
                &id("dup"),
                Some(Keybinding::parse("ctrl+e").expect("e")),
                cx,
            )
            .expect("rebind");
        assert_eq!(routes(cx, "ctrl+d"), 0, "rebinding releases the old route");
        assert_eq!(routes(cx, "ctrl+e"), 1);
        // The palette shortcut is an application binding too and survives removals.
        assert!(cx.key_bindings().borrow().bindings().any(|b| {
            b.action()
                .as_any()
                .downcast_ref::<service::ShowCommands>()
                .is_some()
        }));
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-d", cx);
        window.press("ctrl-e", cx);
    })
    .expect("press");
    assert_eq!((cmd.get(), app.get()), (1, 2));
}
#[guiraffe_gpui::test]
fn secondary_binding_routes_through_the_host_platform(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let hits = Rc::new(Cell::new(0));
    let platform = cx.update(|cx| service::platform(cx));
    let (press, label) = match platform {
        Platform::Mac => ("cmd-s", "⌘S"),
        Platform::Other => ("ctrl-s", "Ctrl+S"),
    };
    cx.update(|cx| {
        commands
            .register(
                counted("save", "Save", hits.clone())
                    .keybinding(Keybinding::parse("secondary+s").expect("binding")),
                cx,
            )
            .expect("register");
        let resolved = Keybinding::parse("secondary+s")
            .expect("binding")
            .resolve(platform);
        assert_eq!(routes(cx, resolved.as_str()), 1);
        let rows = commands.entity().read(cx).rows(false);
        assert!(rows.iter().any(|row| matches!(
            row,
            service::MenuRow::Item { hint, .. } if hint.as_ref() == label
        )));
    });
    cx.update_window(handle.into(), |_, window, cx| window.press(press, cx))
        .expect("press");
    assert_eq!(hits.get(), 1);
}
#[guiraffe_gpui::test]
fn conflict_report_lists_exact_and_prefix_conflicts(cx: &mut TestAppContext) {
    let (_handle, commands) = open(cx, "Editor");
    let n = Rc::new(Cell::new(0));
    cx.update(|cx| {
        for (name, keys) in [("a", "ctrl+k"), ("b", "ctrl+k ctrl+s"), ("c", "ctrl+k")] {
            commands
                .register(
                    counted(name, name, n.clone()).keybinding(Keybinding::parse(keys).expect("k")),
                    cx,
                )
                .expect("register");
        }
        let report = commands.conflict_report(&ContextStack::default(), cx);
        assert_eq!(report.exact.len(), 1);
        assert_eq!(report.exact[0].winner, id("a"));
        assert_eq!(report.exact[0].shadowed, vec![id("c")]);
        assert_eq!(report.prefixes.len(), 1);
        assert_eq!(report.prefixes[0].prefix_command, id("a"));
        assert_eq!(report.prefixes[0].chord_command, id("b"));
    });
}
#[guiraffe_gpui::test]
fn menu_rows_are_built_lazily_once_per_revision(cx: &mut TestAppContext) {
    let (_handle, commands) = open(cx, "Editor");
    let n = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(counted("a", "Alpha", n.clone()), cx)
            .expect("register");
        let state = commands.entity().read(cx);
        let first = state.rows(true);
        assert!(
            Rc::ptr_eq(&first, &state.rows(true)),
            "cached until a change"
        );
        commands
            .register(counted("b", "Beta", n.clone()), cx)
            .expect("register");
        let state = commands.entity().read(cx);
        assert_eq!(state.rows(false).len(), 2, "rebuilt after the change");
    });
}
#[guiraffe_gpui::test]
fn open_spotlight_follows_registry_changes(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let count = Rc::new(Cell::new(0));
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-shift-p", cx);
    })
    .expect("open palette");
    cx.update(|cx| commands.register(counted("zap", "Zap everything", count.clone()), cx))
        .expect("register while open");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.input("zap", cx);
        window.press("enter", cx);
    })
    .expect("run from palette");
    cx.run_until_parked();
    assert_eq!(count.get(), 1, "a command added after opening is listed");
}
#[guiraffe_gpui::test]
fn spotlight_actions_carry_group_and_shortcut_chips_and_recents_persist(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let count = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands.register(
            counted("save", "Save", count.clone())
                .category("File")
                .keybinding(Keybinding::parse("Control+S").expect("binding")),
            cx,
        )
    })
    .expect("register");
    cx.update(|cx| {
        let actions = commands.spotlight_actions(&ContextStack::default(), cx);
        let save = actions.first().expect("action");
        assert_eq!(save.group.as_deref(), Some("File"));
        let chips = save.shortcut.as_ref().expect("shortcut").chords()[0].clone();
        assert_eq!(chips.last().map(|k| k.as_ref()), Some("S"));
        assert!(
            chips.len() >= 2,
            "modifier and key are separate chips: {chips:?}"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-shift-p", cx);
        window.input("save", cx);
        window.press("enter", cx);
    })
    .expect("run from palette");
    cx.run_until_parked();
    assert_eq!(count.get(), 1);
    cx.update(|cx| {
        let recents = commands.entity().read(cx).spotlight_recents().to_vec();
        assert_eq!(recents, [guiraffe_gpui::SharedString::from("save")]);
    });
    // The next palette lists it under Recent.
    cx.update_window(handle.into(), |_, window, cx| {
        let palette = commands.open_spotlight(window, cx).expect("reopen");
        assert_eq!(palette.read(cx).recent_ids().len(), 1);
    })
    .expect("reopen");
}
#[guiraffe_gpui::test]
fn control_actions_run_from_shortcut_and_spotlight_like_the_pointer(cx: &mut TestAppContext) {
    use guiraffe_core::protocol::{
        Action, ActionBus, ActionContext, ActionError, Capabilities, ControlSnapshot, Drive,
        Observe, Recorder, Source, names,
    };
    struct Theme(bool, Rc<std::cell::RefCell<Vec<bool>>>);
    impl Observe for Theme {
        type Snapshot = ControlSnapshot;
        fn snapshot(&self, _: &App) -> ControlSnapshot {
            ControlSnapshot {
                checked: Some(self.0),
                label: Some("Dark theme".into()),
                ..Default::default()
            }
        }
    }
    impl Drive for Theme {
        type Action = ();
        type Output = ();
        fn decode(action: &Action) -> Result<(), ActionError> {
            (action.name == names::TOGGLE)
                .then_some(())
                .ok_or(ActionError::Unsupported)
        }
        fn apply(&mut self, _: (), _: &mut ActionContext<'_, Self>) -> Result<(), ActionError> {
            self.0 = !self.0;
            self.1.borrow_mut().push(self.0);
            Ok(())
        }
    }
    let (handle, commands) = open(cx, "Editor");
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorder = Recorder::new();
    let theme = cx
        .update_window(handle.into(), |_, window, cx| {
            let theme = cx.new(|_| Theme(false, events.clone()));
            ActionBus::register_in(
                "settings/theme",
                &theme,
                "switch",
                Capabilities::TOGGLE,
                window,
                cx,
            );
            ActionBus::add_interceptor_in(recorder.clone(), window, cx);
            // Registering a control creates no command: surfacing is lazy.
            assert!(commands.entity().read(cx).catalog().is_empty());
            // The pointer path.
            let id = guiraffe_core::protocol::ControlId::lookup("settings/theme", cx).expect("id");
            let toggle = Action {
                name: names::TOGGLE.into(),
                payload: guiraffe_core::widget_value::Value::Null,
            };
            ActionBus::dispatch_in(id, &toggle, Source::Pointer, window, cx).expect("pointer");
            // Bind a shortcut to the control action, declaratively.
            let command = commands
                .control_command("settings/theme", "toggle", cx)
                .expect("command");
            assert_eq!(command.title, "Dark theme: Toggle");
            assert!(command.run.control_action().is_some());
            assert!(
                commands
                    .control_command("settings/theme", "open", cx)
                    .is_err()
            );
            commands
                .register_handler(
                    command.keybinding(Keybinding::parse("ctrl+alt+t").expect("binding")),
                    cx,
                )
                .expect("register");
            theme
        })
        .expect("setup");
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("ctrl-alt-t", cx)
    })
    .expect("shortcut");
    cx.run_until_parked();
    // The control action is listed once, although it is also a registered command.
    cx.update_window(handle.into(), |_, window, cx| {
        let palette = commands.open_spotlight(window, cx).expect("palette");
        let listed = palette
            .read(cx)
            .model()
            .actions()
            .iter()
            .filter(|a| a.id.as_ref() == "control.settings/theme.toggle")
            .count();
        assert_eq!(listed, 1);
        window.input("dark theme", cx);
        window.press("enter", cx);
    })
    .expect("spotlight");
    cx.run_until_parked();
    // Unregistered control commands execute by id too.
    cx.update_window(handle.into(), |_, _, cx| {
        crate::execute(&id("control.settings/theme.toggle"), cx).expect("execute");
    })
    .expect("programmatic");
    let theme_state = cx.update(|cx| theme.read(cx).0);
    assert!(!theme_state, "four toggles");
    assert_eq!(
        *events.borrow(),
        [true, false, true, false],
        "same events as the pointer"
    );
    assert_eq!(
        recorder.take().iter().map(|r| r.source).collect::<Vec<_>>(),
        [
            Source::Pointer,
            Source::Shortcut,
            Source::Spotlight,
            Source::Host
        ]
    );
}
fn description(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    element: guiraffe_gpui::ElementId,
) -> (Option<bool>, Option<String>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.render_frame(cx);
        let found = window.find(element);
        (found.disabled(), found.description().map(str::to_owned))
    })
    .expect("find")
}
#[guiraffe_gpui::test]
fn menu_shows_the_disabled_reason_and_follows_it_without_rebuilding(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    let ran = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(
                counted("clip.split", "Split", ran.clone())
                    .enabled(false)
                    .disabled_reason("Select a clip first"),
                cx,
            )
            .expect("register");
    });
    let row: guiraffe_gpui::ElementId = "clip.split".into();
    assert_eq!(
        description(cx, handle, row.clone()),
        (Some(true), Some("Select a clip first".to_owned()))
    );
    let rows = cx.update(|cx| commands.entity().read(cx).rows(true));
    cx.update(|cx| {
        commands
            .set_disabled_reason(&id("clip.split"), Some("No audio device".into()), cx)
            .expect("changed")
    });
    assert_eq!(
        description(cx, handle, row.clone()),
        (Some(true), Some("No audio device".to_owned()))
    );
    cx.update(|cx| {
        assert!(
            Rc::ptr_eq(&rows, &commands.entity().read(cx).rows(true)),
            "an availability change keeps the cached menu rows"
        );
        commands
            .set_enabled(&id("clip.split"), true, cx)
            .expect("changed");
    });
    assert_eq!(description(cx, handle, row), (None, None));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("clip.split", cx)
    })
    .expect("click");
    cx.run_until_parked();
    assert_eq!(ran.get(), 1);
}
#[guiraffe_gpui::test]
fn open_palette_shows_the_reason_and_patches_it_in_place(cx: &mut TestAppContext) {
    let (handle, commands) = open(cx, "Editor");
    cx.update(|cx| {
        commands
            .register(counted("alpha", "Alpha", Rc::default()), cx)
            .expect("register");
        commands
            .register(
                counted("clip.split", "Split", Rc::default())
                    .enabled(false)
                    .disabled_reason("Select a clip first"),
                cx,
            )
            .expect("register");
    });
    let palette = cx
        .update_window(handle.into(), |_, window, cx| {
            commands.open_spotlight(window, cx).expect("palette")
        })
        .expect("open");
    cx.run_until_parked();
    // Row 1 is "Split" (no categories, so no headers): listed, inert, the reason as its
    // accessible description and tooltip.
    let row: guiraffe_gpui::ElementId = ("spotlight-row", 1_usize).into();
    assert_eq!(
        description(cx, handle, row.clone()),
        (Some(true), Some("Select a clip first".to_owned()))
    );
    let notified = Rc::new(Cell::new(0));
    let out = notified.clone();
    let _watch = cx.update(|cx| cx.observe(&palette, move |_, _| out.set(out.get() + 1)));
    let actions = cx.update(|cx| palette.read(cx).model().actions().as_ptr());
    // Nothing changed: the palette is not notified, so it re-renders nothing.
    cx.update(|cx| {
        assert!(
            !commands
                .set_disabled_reason(&id("clip.split"), Some("Select a clip first".into()), cx)
                .expect("noop")
        );
    });
    cx.run_until_parked();
    assert_eq!(notified.get(), 0, "an unchanged palette is not re-rendered");
    // A new reason repaints that row once, without re-projecting the list.
    cx.update(|cx| {
        commands
            .set_disabled_reason(&id("clip.split"), Some("No audio device".into()), cx)
            .expect("changed")
    });
    cx.run_until_parked();
    assert_eq!(notified.get(), 1);
    assert_eq!(
        cx.update(|cx| palette.read(cx).model().actions().as_ptr()),
        actions,
        "the action list was patched, not replaced"
    );
    assert_eq!(
        description(cx, handle, row.clone()),
        (Some(true), Some("No audio device".to_owned()))
    );
    // Enabling it makes the row selectable and runnable; the reason goes away.
    cx.update(|cx| {
        commands
            .set_enabled(&id("clip.split"), true, cx)
            .expect("changed")
    });
    cx.run_until_parked();
    assert_eq!(description(cx, handle, row), (None, None));
}
/// The toggled state and role of `element` after a fresh frame.
fn toggled(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    element: guiraffe_gpui::ElementId,
) -> Option<guiraffe_gpui::Toggled> {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.render_frame(cx);
        toggled_of(&window.find(element))
    })
    .expect("find")
}
#[guiraffe_gpui::test]
fn toggle_commands_show_their_state_in_the_palette_and_menu_and_patch_in_place(
    cx: &mut TestAppContext,
) {
    use guiraffe_core::CheckState;
    let (handle, commands) = open(cx, "Editor");
    let ran = Rc::new(Cell::new(0));
    cx.update(|cx| {
        commands
            .register(counted("alpha", "Alpha", Rc::default()), cx)
            .expect("register");
        commands
            .register(
                counted("transport.loop", "Loop", ran.clone()).checked(true),
                cx,
            )
            .expect("register");
    });
    // The menu row: a check-box item, toggled on.
    let item: guiraffe_gpui::ElementId = "transport.loop".into();
    assert_eq!(
        toggled(cx, handle, item.clone()),
        Some(guiraffe_gpui::Toggled::True)
    );
    assert_eq!(toggled(cx, handle, "alpha".into()), None, "a plain command");
    let palette = cx
        .update_window(handle.into(), |_, window, cx| {
            commands.open_spotlight(window, cx).expect("palette")
        })
        .expect("open");
    cx.run_until_parked();
    // Palette row 1 is "Loop" (no categories, so no headers).
    let row: guiraffe_gpui::ElementId = ("spotlight-row", 1_usize).into();
    assert_eq!(
        toggled(cx, handle, row.clone()),
        Some(guiraffe_gpui::Toggled::True)
    );
    assert_eq!(
        toggled(cx, handle, ("spotlight-row", 0_usize).into()),
        None,
        "a plain command is not a toggle"
    );
    let notified = Rc::new(Cell::new(0));
    let out = notified.clone();
    let _watch = cx.update(|cx| cx.observe(&palette, move |_, _| out.set(out.get() + 1)));
    let actions = cx.update(|cx| palette.read(cx).model().actions().as_ptr());
    let rows = cx.update(|cx| commands.entity().read(cx).rows(true));
    // Unchanged: nothing is notified.
    cx.update(|cx| {
        assert!(
            !commands
                .set_checked(&id("transport.loop"), Some(CheckState::On), cx)
                .expect("noop")
        );
    });
    cx.run_until_parked();
    assert_eq!(notified.get(), 0);
    // Mixed: the row repaints in place, in every surface.
    cx.update(|cx| {
        assert!(
            commands
                .set_checked(&id("transport.loop"), Some(CheckState::Mixed), cx)
                .expect("changed")
        );
    });
    cx.run_until_parked();
    assert_eq!(notified.get(), 1);
    assert_eq!(
        cx.update(|cx| palette.read(cx).model().actions().as_ptr()),
        actions,
        "the action list was patched, not replaced"
    );
    assert_eq!(
        toggled(cx, handle, row.clone()),
        Some(guiraffe_gpui::Toggled::Mixed)
    );
    assert_eq!(
        toggled(cx, handle, item.clone()),
        Some(guiraffe_gpui::Toggled::Mixed)
    );
    cx.update(|cx| {
        assert!(
            Rc::ptr_eq(&rows, &commands.entity().read(cx).rows(true)),
            "a toggle change keeps the cached menu rows"
        );
    });
    // Off is still a toggle; `None` makes it a plain command again.
    cx.update(|cx| {
        commands
            .set_checked(&id("transport.loop"), Some(CheckState::Off), cx)
            .expect("changed")
    });
    assert_eq!(
        toggled(cx, handle, row.clone()),
        Some(guiraffe_gpui::Toggled::False)
    );
    cx.update(|cx| {
        commands
            .set_checked(&id("transport.loop"), None, cx)
            .expect("changed")
    });
    assert_eq!(toggled(cx, handle, row.clone()), None);
    assert_eq!(toggled(cx, handle, item.clone()), None);
    // Selecting a toggle runs its command; its state is the app's to change.
    cx.update(|cx| {
        commands
            .set_checked(&id("transport.loop"), Some(CheckState::On), cx)
            .expect("changed")
    });
    cx.update_window(handle.into(), |_, window, cx| window.click(row, cx))
        .expect("click");
    cx.run_until_parked();
    assert_eq!(ran.get(), 1);
    assert_eq!(
        toggled(cx, handle, item),
        Some(guiraffe_gpui::Toggled::True)
    );
}

pub(crate) fn toggled_of(
    found: &guiraffe_gpui::test_support::ElementSnapshot,
) -> Option<guiraffe_gpui::Toggled> {
    match (found.indeterminate(), found.checked()) {
        (Some(true), _) => Some(guiraffe_gpui::Toggled::Mixed),
        (_, Some(on)) => Some(on.into()),
        _ => None,
    }
}
