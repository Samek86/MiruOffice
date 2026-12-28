# Third-party notices

Every external library or piece of code taken into MiruOffice is recorded
here with what was used and its license.

## Imported

- **office-open-xml-viewer** (silurus) — https://github.com/yukiyokotani/office-open-xml-viewer
  - Status: Imported
  - Commit: e68412edb3e58dc0422136a2fcc03f864507d3bf
  - License: MIT
  - Vendored crates:
    - `ooxml-common` (`packages/ooxml-common` → `crates/ooxml-common`)
    - `xlsx-model` (`packages/xlsx/model` → `crates/xlsx-model`)
    - `xlsx-parser` (`packages/xlsx/parser` → `crates/xlsx-parser`)
    - `docx-model` (`packages/docx/model` → `crates/docx-model`)
    - `docx-parser` (`packages/docx/parser` → `crates/docx-parser`)
    - `pptx-model` (`packages/pptx/model` → `crates/pptx-model`)
    - `pptx-parser` (`packages/pptx/parser` → `crates/pptx-parser`)
    - `legacy-office-parser` (`packages/legacy-office/parser` → `crates/legacy-office-parser`)
  - Modification: wasm bindings removed (`wasm-bindgen`, `js-sys`,
    `console_error_panic_hook`, `#[wasm_bindgen]` attributes, and panic-hook
    setup). Native parse functions and parsing logic are retained; former wasm
    entry points that carry unique logic remain as plain public functions with
    `String` errors. The legacy parser's WASM constructors were replaced with
    native wrappers around the same internal DOC/XLS/PPT projection sessions.
  - MIT License text:

```
MIT License

Copyright (c) 2026 Yuki Yokotani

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
