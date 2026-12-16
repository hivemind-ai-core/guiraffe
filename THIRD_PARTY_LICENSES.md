# Third-party licenses

GUIraffe is licensed under Apache-2.0 (see `LICENSE` and `NOTICE`). The components below are
forks of third-party code, modified by the GUIraffe authors (the changes are listed in
`docs/gpui-fork.md`). Each forked crate keeps its upstream licence file and a `NOTICE`.

| GUIraffe crate | Path | Upstream | Copyright | Licence |
|---|---|---|---|---|
| guiraffe-gpui-core | `crates/gpui-core` | gpui-fast 0.1.15 (from Zed's GPUI) | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-macros | `crates/gpui-macros` | gpui-fast-macros 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-platform | `crates/gpui-platform` | gpui-fast-platform 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-wgpu | `crates/gpui-wgpu` | gpui-fast-wgpu 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-linux | `crates/gpui-linux` | gpui-fast-linux 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-macos | `crates/gpui-macos` | gpui-fast-macos 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-apple | `crates/gpui-apple` | gpui-fast-apple 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui-windows | `crates/gpui-windows` | gpui-fast-windows 0.1.15 | Zed Industries, Inc.; Longbridge | Apache-2.0 |
| guiraffe-gpui | `crates/gpui` | gpui-kit 0.9.1 | Longbridge | Apache-2.0 |
| guiraffe-gpui-base | `crates/gpui-base` | gpui-base 0.9.1 | Longbridge | Apache-2.0 |
| guiraffe-gpui-component | `crates/gpui-component` | gpui-component 0.9.1 | Longbridge | Apache-2.0 |
| guiraffe-gpui-component-macros | `crates/gpui-component-macros` | gpui-component-macros 0.9.1 | Longbridge | Apache-2.0 |
| guiraffe-gpui-assets | `crates/gpui-assets` | gpui-kit-assets 0.9.1 | Longbridge; Lucide Icons and Contributors | Apache-2.0; icons ISC |
| guiraffe-taffy | `crates/taffy` | taffy 0.15.1 | Visly Inc.; the Taffy authors | MIT |
| guiraffe-mermaid-renderer | `crates/mermaid-renderer` | mermaid-rs-renderer 0.3.1 | the mermaid-rs-renderer contributors | MIT |
| guiraffe-icons (assets) | `crates/icons/assets` | Lucide icons | Lucide Icons and Contributors | ISC |

The Apache-2.0 text is in `LICENSE` at the repository root (and in each Apache-2.0 crate).
The MIT and ISC texts follow in full.

## guiraffe-taffy (MIT)

```text
MIT License

Copyright (c) 2018 Visly Inc.
Copyright (c) 2026 Taffy Authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## guiraffe-mermaid-renderer (MIT)

```text
MIT License

Copyright (c) 2026 mermaid-rs-renderer contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Lucide icons (ISC)

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
