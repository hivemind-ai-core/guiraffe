# Scoped themes

Draw a subtree with its own palette while the rest of the app keeps the global theme: an
instrument faceplate that is near-black with red dials, another that is warm brown with white
dials.

```rust
use guiraffe_core::{ColorName, Rgb, Scheme, ThemePatch, ThemeScopeExt};

const OVERDRIVE: ThemePatch = ThemePatch::new()
    .scheme(Scheme::Dark)
    .background(Rgb::hex(0x141414)) // the faceplate
    .track(Rgb::hex(0x3a3a3a))      // control ring: knob and slider rails, switch tracks
    .text(Rgb::hex(0xf2f2f2))       // labels, knob pointer, live marker
    .primary(ColorName::Red)        // accent family (filled buttons, variants)
    .accent(Rgb::hex(0xe03131));    // exact control fill: knob arcs, slider fills, switches

// In a render:
Faceplate::new(controls).theme_scope(OVERDRIVE)
// or: guiraffe_core::theme_scope(OVERDRIVE, child)
```

Every component inside reads the scope: knobs, sliders and fields (`ValueControl`), switches
and checkboxes, selects and their popups, segmented controls, text, Kit inputs and lists, and
Base text views. Nothing in the components changes; they read the theme as before.

## Tokens

`ThemePatch` overrides only what it sets. Everything else comes from the enclosing theme, so
scopes nest: an inner `ThemePatch::new().accent(green)` inside the faceplate keeps the
faceplate's background and text.

| Builder | Token |
|---|---|
| `scheme` | light or dark: how variants and state colours resolve |
| `background`, `surface`, `raised`, `sunken`, `chrome` | the surface ladder (`SurfaceShades`) of the scheme in effect |
| `border`, `outline`, `hover` | dividers, neutral control outlines, hover |
| `track` | the control ring and every recessed track |
| `text`, `dimmed` | label text, secondary text |
| `primary` | the accent family (`ColorName`) |
| `accent` | an exact control fill (`GuiraffeTheme::primary_exact`) |
| `selected`, `selected_exact` | the "selected" and "on" token (segmented, tabs) |
| `focus_ring` | an exact focus ring colour |

`GuiraffeTheme::primary_exact` is also a global token: set it on the app theme for an exact
accent that no `ColorName` shade matches.

## Rules

- **Read the theme inside the scope.** Components render while their parent lays out, so they
  see it; so do views rendered inside it and anything read in prepaint or paint. A colour
  read in the enclosing view's own `render`, *before* `.theme_scope(..)` runs, is the
  enclosing theme's. Put faceplate chrome in a small component (`RenderOnce`) or view.
- **Host-supplied colours stay yours.** `ValueControl::ink`, `ModArc::color` and other colours
  you pass in are used as given; resolve them from the scope's palette yourself.
- **Event handlers, actions, `spawn` and observers see the global theme.** A scope is in
  effect only while its subtree draws. Code that runs later (a click handler, an action, a
  task, an observer) reads the app's theme. Read the colours it needs in `render` and move
  them into the closure, or keep the `ThemePatch` and resolve it yourself:

  ```rust
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
      // Inside the faceplate's scope: the faceplate's accent.
      let accent = GuiraffeTheme::global(cx).primary_color();
      div().on_click(move |_, _, cx| flash(accent, cx))
  }
  // Outside any drawing: the patch over the app theme.
  let theme = OVERDRIVE.resolve(GuiraffeTheme::global(cx));
  ```
- A `scheme` change does not load Kit's theme file for that mode: Kit tokens GUIraffe does not
  own keep the enclosing values.
- Overlays opened at window level (modals, notifications, the command palette) are outside the
  scope. Popups drawn with `deferred` (select and menu popups) are inside it.

## Cost

A scope resolves its theme once, when the enclosing theme or its patch changes, and the app
keeps it; equal patches over the same parent share one. Each pass through a scope looks up its
patch and pushes and pops one word, and allocates nothing. An app without scopes pays one
comparison per theme read.

Each distinct patch is resolved once (a theme copy and Kit's projection). A patch whose
value changes every frame (a colour being dragged) resolves every frame; that is fine for an
edit in progress but not for an animation, so animate a host-supplied colour (`ink`) instead.
Scopes nothing uses any more are freed: between frames the app frees every resolved scope that
no drawn view can be put back in and that was not used since the previous sweep. A scope in
use is never freed, however many there are.

Child views keep their scope when they are built again on their own (a notified view, a live
value marker patched into the last frame): the scope travels with the inherited style context
word gpui-fast records for each view. Changing one faceplate's patch rebuilds that faceplate
and the views inside it, and nothing else.
