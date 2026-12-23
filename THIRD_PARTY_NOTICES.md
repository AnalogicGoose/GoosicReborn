# Third-party notices

## SparkGlass

The Liquid Glass material Goosic draws on Windows, Linux and Macs before macOS 26 is
[SparkGlass](https://github.com/AnalogicGoose/SparkGlass). GoosicReborn currently links and vendors
SparkGlass `v0.2.0` under its original MIT license (preserved below). Starting with `v0.4.0`,
SparkGlass is dual-licensed under `GPL-3.0-only` and the Analogic Goose Commercial License, which is
fully compatible with GoosicReborn's GPL-3.0 license. The GPUI shell links it as a crate and carries
its shaders in `apps/goosic-gpui/vendor/gpui_renderer_wgpu-0.3.0/`. The superseded GTK shell uses it
too.

Copyright (c) 2026 Analogic Goose

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## GPUI

The GPUI shell is built on [GPUI](https://crates.io/crates/gpui) 0.3.0, licensed under the Apache
License, Version 2.0. Six of its crates are kept in `apps/goosic-gpui/vendor/` with Goosic's changes,
which `apps/goosic-gpui/vendor/README.md` lists and the source marks. Each crate keeps its
`LICENSE-APACHE` file beside it.
