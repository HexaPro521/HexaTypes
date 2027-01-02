# HexaTypes

HexaTypes is a text and code editor for Windows, Linux, macOS, Android and the web, written in Rust with egui/eframe.
It is one of the Hexa apps, which look and work alike. `README.md` says what it can do.

## Code
- `buffer.rs`: text, selections, undo, edits. `layout.rs`, `editor.rs`: wrapping, input, drawing.
- `diff.rs`, `app/compare.rs`: finding and showing the differences between two files.
- `app/steps.rs`: recording steps and doing them again.
- `syntax.rs`: highlighting (`LANGS`). `commands.rs`: every command and shortcut. `fileio.rs`: encodings, safe saving.
- `app.rs`: the window; `app/native.rs` and `app/web.rs` (with `web/host.js`): what differs between systems.

## Checks
- Run `cargo test` before every commit and, after touching `#[cfg]` lines or web code, build the website.
- `app_tests.rs` drives the whole app without a window. `tools/test-web.mjs` tests the built website.
- Website: `tools/build.ps1 web`. Android: `tools/build.ps1 android`.

## Rules
- Unsaved text must never get lost: be careful with `session.rs`, `session/store.rs` and `fileio.rs`.
- The version is also in `android/app/build.gradle` (raise `versionCode` too).
- "Ask HexaAI" is `vendor/hexa-ai`, a copy of `Software\Shared\hexa-ai`, kept like the look below. It only talks to this computer.
- The look comes from `vendor/hexa-ui`, a copy of the shared `Software\Shared\hexa-ui`. Never edit the copy: change the
  shared one and run `Software\Shared\sync.ps1`. Without that folder, leave the shared look as it is and say so.
- For colours use `hexa_ui::Palette` or this app's own theme constants. Dark is the default and greys stay neutral.
- Releases and the website are made only with `Software\release.ps1`. Raise the version in `Cargo.toml` first.
- Commit every finished change once its tests pass. Push and publish only when asked.
- The `target` folder holds only build output.
- The code is public, under 0BSD (`LICENSE`): commit no private data, addresses or keys. After changing a library or font, run
  `python -X utf8 Shared/licence/make.py <App>` in the `Software` folder, which renews `THIRD-PARTY.txt`.
