# Third-party notices

Ferrox is MIT licensed (see [LICENSE](LICENSE)). Some of its code comes from other projects, whose
notices are reproduced here as their licences require. Libraries Ferrox links to (listed in `Cargo.toml`)
and bundled assets carry their own licences: the icons in `crates/ferrox/assets/icons/LICENSE` and the
font in `crates/ferrox/assets/fonts/InalSans-OFL.txt`.

## RustyFiles

Parts of the archive code in `crates/ferrox-fs/src/archive/` are derived from RustyFiles' `rf-archive`
(<https://github.com/gelenmedya/rustyfiles>): the parallel ZIP writer (`zipw.rs`), parallel Deflate
(`pardeflate.rs`), and the format table, 7z solid blocks and extraction sink in `mod.rs`.

```text
MIT License

Copyright (c) 2026 Özer Güzel (gelenmedya)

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
