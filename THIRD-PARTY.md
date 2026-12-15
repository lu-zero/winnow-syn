# Third-party notices

This repository's own code is licensed under MIT or Apache-2.0; see
`LICENSE-MIT` and `LICENSE-APACHE`. Ports under `ports/` keep their upstream
license files and add a `PROVENANCE.md`.

## darling_core 0.24.1

- License: MIT
- Copyright (c) 2017 Ted Driggs
- Source: <https://crates.io/crates/darling_core/0.24.1>

`winnow-syn/src/meta/config.rs` reimplements darling's attribute configuration
layer on the winnow-syn meta parser: the shape and behavior of `Error`,
`Accumulator`, `Flag`, `FromMeta` and `FromAttributes`, including error
location paths, "did you mean" suggestions and message formats. Some short
idiomatic lines coincide with darling's source.

### MIT license

```text
MIT License

Copyright (c) 2017 Ted Driggs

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
