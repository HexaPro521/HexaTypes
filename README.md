# HexaTypes

A text editor for Windows, macOS, Linux, Android and the web, written in Rust.

    cargo build --release      # target/release/hexatypes(.exe)
    hexatypes file.txt folder  # opens files and a folder in the running window
    cargo test                 # includes tests that drive the whole interface

Press Ctrl+Shift+P for all commands and their shortcuts. Ctrl+F2 marks a line and F2 goes to the next mark, until
the file is closed. Edit > Transform changes case, sorts and numbers lines, makes JSON readable or
short, and turns text into Base64 or parts of web addresses and back.

**Search > Compare Files** shows two open files next to each other, on a phone in one column. Changed words are marked,
F7 goes to the next difference, and the arrows copy one difference to the other file. A double click goes to that line.

**Settings > Snippets** turns short words into longer text: type the word and press Tab.
**View > Only the Text** (Shift+F11) hides everything around the text.

**Edit > Steps** records what you type and do (Shift+F8 starts and ends it), and F8 does it again. Ctrl+F8 repeats it to the end
of the file, for example to change every line in the same way. One undo takes a whole repetition back.

Unsaved text is kept: closing the window never asks, and everything is back at
the next start. Settings, session and backups live in `%APPDATA%\HexaTypes`,
`~/Library/Application Support/HexaTypes` or `~/.config/HexaTypes`
(set `HEXATYPES_DATA` to use another folder).

## Packages

    gh workflow run desktop.yml    # tests and builds all three desktop versions on GitHub
    gh run download                # fetches the results of a run

- Linux: `packaging/linux.sh <program> <folder>` makes a `.deb` and a `.tar.gz` with an install script.
- 32-bit Windows: `cargo build --release --target i686-pc-windows-msvc`.
- 32-bit Linux: `cargo zigbuild --release --target i686-unknown-linux-gnu.2.31`, or
  `armv7-unknown-linux-gnueabihf.2.31` for ARM (needs `pip install cargo-zigbuild`), then `packaging/linux.sh`.
  32-bit programs open files up to 200 MB, others up to 1 GB, and don't use DirectX.
- macOS: `packaging/macos.sh <program> <folder>` makes the app and a `.dmg`. It is signed without an
  identity unless `SIGN_IDENTITY` names one, so macOS asks before the first start.

Panels, tabs, menus, scrolling and the caret move smoothly. Typed text always appears at once. Settings >
Animations turns this off, and it starts turned off where Windows, macOS or the browser is set to reduce motion.

The desktop versions draw with DirectX 12, Vulkan or Metal, and fall back to OpenGL. The settings show
what is in use and can choose another one. The website and the Android app draw with WebGL, which the
browser itself runs on the interface of the system.

On Macs the shortcuts use Cmd, and Option moves by words. File dialogs on Linux need
`xdg-desktop-portal` (part of most desktops) or `zenity`.

**Ask HexaAI** (in the menu) improves, shortens, translates or explains the chosen text, or writes something new. The AI runs on
the same computer: HexaAI must be started there. Nothing goes over the internet. Not on the website or on Android.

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
| `app/native.rs`, `app/web.rs` | What differs between desktop and web/Android |
| `graphics.rs` | Choice of Vulkan, DirectX, Metal or OpenGL |
| `macos.rs` | Files opened from the Finder, Quit |

## Releases

`release.ps1` in the folder above this one makes the downloads of every Hexa app in the same way:

    ..\release.ps1 HexaTypes

They go to `Releases\HexaTypes\<version>` there, as `HexaTypes-<version>-<system>`, with their checksums.
The look (colours, fonts, the gradient, icons) is shared too: change it in `Shared\hexa-ui`, then run
`Shared\sync.ps1`, which updates the copy in `vendor/hexa-ui`.

## Licence

HexaTypes is free and open source under the [BSD Zero Clause License](LICENSE): use it, change it, share it or sell it, for any
purpose. Naming the author is welcome, but not needed. Libraries and fonts by other people keep their own licences, which are
in [THIRD-PARTY.txt](THIRD-PARTY.txt); pass that file on with the app.
