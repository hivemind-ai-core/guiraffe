> **guiraffe-gpui**: modified by the GUIraffe authors. This is a fork of the upstream crate described below; the changes are listed in `docs/gpui-fork.md` in the GUIraffe repository. See `NOTICE` and the upstream licence file in this crate.

# GPUI Kit

One dependency for building desktop applications with GPUI:

```toml
[dependencies]
gpui-kit = "0.7"
```

Enable the optional GPUI Fast backend without changing application imports:

```toml
[dependencies]
gpui-kit = { version = "0.7", features = ["gpui-fast"] }
```

This selects GPUI Fast 0.1.x for the core, platforms, and every enabled Kit layer.
`guiraffe_gpui::*`, selective macro imports, and `#[guiraffe_gpui::test]` keep working;
no `[patch]` or `extern crate` alias is needed. Cargo features are additive, so
upstream packages remain build dependencies while Kit exposes only Fast types.

`gpui-kit` depends on the matching set of GPUI crates, so an application
never lists GPUI itself. `use guiraffe_gpui::*;` is GPUI, and each layer is
reachable by name:

| Path                  | Crate             | Feature          |
| --------------------- | ----------------- | ---------------- |
| `guiraffe_gpui::*`         | `gpui`            | always           |
| `guiraffe_gpui::platform`  | `gpui_platform`   | always           |
| `guiraffe_gpui::base`      | `gpui-base`       | always           |

`guiraffe_gpui::application()` opens the platform and `guiraffe_gpui::init()`
initializes GPUI and Base. The controls live in `guiraffe-gpui-component`
(imported as `gpui_component`) and the icons in `guiraffe-gpui-assets`, which
depend on this crate and on `guiraffe-core`; `gpui_component::init` initializes
the GUIraffe theme and the controls:

```rust
use gpui_component::button::*;
use guiraffe_gpui::*;

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(Button::new("ok").primary().label("Let's Go!"))
    }
}

fn main() {
    guiraffe_gpui::application().run(|cx| {
        gpui_component::init(cx);
        guiraffe_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
            .expect("failed to open window");
    });
}
```

The `inspector`, `decimal`, `syntect` and `tree-sitter-*` features are on
`guiraffe-gpui-component`. `test-support` turns on GPUI's test harness
for `#[guiraffe_gpui::test]`, `TestAppContext`, `VisualTestContext`, and native-platform
rendering support; enable it under `[dev-dependencies]`. It also exposes
`guiraffe_gpui::test::{TestWindowExt, TestAppContextExt, TestSupportExt, ElementSnapshot}` for
UI integration testing: render real components in headless windows, simulate input,
and verify state, focus, layout and application callbacks. `guiraffe_gpui::TestSupportExt` is also
available without the feature: `.test_support()` keeps production render chains
intact and returns the original element in normal builds. Snapshots read native
accessibility properties without hand-supplied state. See [UI integration testing](TESTING.md) for usage.
The independent `profiler` feature enables GPUI frame-event instrumentation and is off by default.
See <https://gpui-kit.com> for the guides.
