# `rust-viewer` — Pure-Rust Windows GUI & Portable Binary

Single-binary pure-Rust implementation of the Outlook PST/OST Viewer (`outlook-pst-viewer.exe`, ~4.2 MB on Windows x64, `4.0 MB` on Linux x64), embedding the [../static/](../static/) Fluent UI SPA directly inside the executable.

## Features

- **Native Windows GUI**: `windows_subsystem = "windows"` Win32 window via `tao` + `wry` (Microsoft Edge WebView2), native multi-file picker (`rfd`), `.pst`/`.ost` drag-and-drop, and embedded multi-resolution `.ico` + Win32 `VERSIONINFO` ([icons/app.rc](icons/app.rc), [build.rs](build.rs)).
- **Zero External Non-OS DLLs**: Uses static MinGW runtime linking ([.cargo/config.toml](.cargo/config.toml)) and a vendored dynamic `WebView2Loader.dll` loader ([vendor/webview2-com-sys/src/lib.rs](vendor/webview2-com-sys/src/lib.rs)) so `outlook-pst-viewer.exe` runs standalone without shipping `WebView2Loader.dll` alongside it.
- **All PST/OST Formats**: Supports ANSI (32-bit), Unicode (64-bit), and Outlook 2013+ 4 KiB OST (`Unicode4k`), `NONE`/`PERMUTE`/`CYCLIC` decoding, Windows codepages, `LZFu`/`MELA` compressed RTF, nested `.msg` attachments, and `.eml`/`.zip` export. Includes B-Tree 4 KiB / empty-page reader patches in [vendor/outlook-pst-ost/](vendor/outlook-pst-ost/).
- **Multi-PST & Persistence**: Enable/disable multiple archives independently, queued background indexing into `pst_index.db`, and persistent `pst_profiles` storage across restarts.
- **Built-in Office Previews**: Pure-Rust HTML previews via `calamine`, `quick-xml`, and `zip` for spreadsheets, Word/RTF/ODT documents, and PowerPoint slide cards.

## Directory Layout

- [src/main.rs](src/main.rs) — Entry point, `--server` / `merge` / Windows GUI launcher
- [src/config.rs](src/config.rs) — Environment/CLI parsing (`AppConfig`), allowed PST search directories
- [src/gui_win.rs](src/gui_win.rs) — Win32/WebView2 event loop, drag-and-drop, external URL handler
- [src/server/mod.rs](src/server/mod.rs) — Axum HTTP/REST server, multi-PST state & profile persistence, embedded static assets
- [src/pst/](src/pst/) — Per-PST worker thread pool (`PstHandle`), RTF decompressor/parser, `.eml` builder, `.zip` bundler
- [src/db/](src/db/) — Bundled SQLite + FTS5 schema, queued indexer, 3-tier search, and `merge` deduplicator
- [src/preview/](src/preview/) — Pure-Rust HTML generators for Office formats
- [vendor/webview2-com-sys/](vendor/webview2-com-sys/) — Embedded x64 `WebView2Loader.dll` dynamic loader (`LoadLibraryW` + `GetProcAddress`)
- [vendor/outlook-pst-ost/](vendor/outlook-pst-ost/) — Patched `outlook-pst-ost` B-Tree reader (4 KiB trailer + empty `cbEnt == 0` page handling)

## Building

### Windows Portable GUI `.exe` (Cross-Compiled on Linux)

Requires `rustup target add x86_64-pc-windows-gnu`, `x86_64-w64-mingw32-gcc`, and `x86_64-w64-mingw32-windres`:

```bash
cargo build --release --target x86_64-pc-windows-gnu
# Output: target/x86_64-pc-windows-gnu/release/outlook-pst-viewer.exe
```

### Native Linux Server Binary

```bash
cargo build --release
# Output: target/release/outlook-pst-viewer
```

## CLI Flags

- `--pst <path>` (or positional `<path>`) — Open a specific `.pst` / `.ost` file on startup
- `--db <path>` — Custom `pst_index.db` location (default: next to `.exe` on Windows, `PST_DIR` on Linux)
- `--server` / `--no-gui` — Run headless HTTP server mode on `--host` / `--port`
- `--host <ip>` / `--port <num>` — Bind address and port (defaults: `127.0.0.1:8080` in server mode; random localhost port in GUI mode)
- `--browser` / `--no-browser` — Open default browser in server mode
- `merge <base.pst> <extra1.pst> [...]` — Deduplicate multiple PSTs into `pst_index.db`
