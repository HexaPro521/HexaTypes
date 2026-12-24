# HexaTypes

A text editor for Windows, Android and the web, written in Rust.

    cargo build --release      # target/release/hexatypes.exe
    hexatypes file.txt folder  # opens files and a folder in the running window
    cargo test                 # includes tests that drive the whole interface

Press Ctrl+Shift+P for all commands and their shortcuts.

Unsaved text is kept: closing the window never asks, and everything is back at
the next start. Settings, session and backups live in `%APPDATA%\HexaTypes`
(set `HEXATYPES_DATA` to use another folder).

## Website and Android app

    tools\build.ps1 web         # dist\web: copy to any static web host (https)
    tools\build.ps1 serve       # try it at http://localhost:8080
    node tools\test-web.mjs     # drives the built website in headless Chrome
    tools\build.ps1 android     # dist\HexaTypes.apk; -Test for a debug build

Needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` in the version
named in `Cargo.toml`; Android also needs its SDK (platform 36) and a JDK (17+).

Both run the same Rust code as WebAssembly. `web/host.js` connects it to files,
storage and the clipboard: through the browser on the website, and through
`MainActivity.java` in the Android app, which contains the page and works offline.

Text stays on the device. Chrome and Edge can save into the opened file and open
folders; Firefox and Safari can only download a copy.

Without a key of your own, the APK is signed with this computer's debug key. That
is enough to install it, but not for the Play Store: see `android/app/build.gradle`.

## Source

| Module | Purpose |
| --- | --- |
| `buffer.rs` | Text, selections, undo, editing operations |
| `layout.rs` | Tabs, wide characters, word wrap |
| `editor.rs` | Editor widget: input, scrolling, drawing |
| `syntax.rs` | Highlighting; add a language to `LANGS` |
| `search.rs` | Find, replace, find in files |
| `fileio.rs` | Encodings, line endings, safe saving |
| `session.rs` | Settings, session, backups, file watching, single instance |
| `commands.rs` | Command names and shortcuts |
| `app.rs` | Window, menus, tabs, panels, dialogs |
| `app/native.rs`, `app/web.rs` | What differs between Windows and web/Android |
