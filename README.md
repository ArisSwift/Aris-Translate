# Aris Translate

An offline screen translator for a Linux desktop. Highlight text anywhere, press
one key, and a small panel appears over everything with the translation, already
on your clipboard. There is also a window for typing something out by hand.

Everything runs on the machine. No account, no server, no network once the models
are on disk.

## What it does

- **Highlight, key, read.** Reads the selection straight from the compositor
  (primary selection, so nothing has to be copied first), translates it, draws
  the result in a click-through panel on the overlay layer, and puts the
  translation on the clipboard.
- **Type, wait, read.** The window translates the left box 1.5 seconds after you
  stop typing.
- **Both directions.** Chinese to English and English to Chinese, detected from
  the text itself.
- **Tray icon.** Translate now, Open window, Quit.

## What it needs

- A Wayland desktop that speaks `zwlr_layer_shell_v1` and
  `ext_data_control_manager_v1`. KWin (Plasma 6) has both.
- [Raven](https://github.com/ArisSwift/Raven) for the window, built as a shared
  library, with `RAVEN_LIB_DIR` pointing at it.
- Python 3 with `ctranslate2` and `sentencepiece` (about 175 MB, no PyTorch).
- Argos Translate models, unpacked into `models/`.

## Build

The core and the window are separate crates, so building the core never pulls in
Raven.

```sh
# the daemon and the overlay panel
cargo build --release

# the window (needs Raven's build directory)
cd window && RAVEN_LIB_DIR=/path/to/Raven/build cargo build --release
```

## Models

Download the two Argos packages and unpack them:

```sh
mkdir -p models
# translate-zh_en-1_9.argosmodel -> models/zh_en
# translate-en_zh-1_9.argosmodel -> models/en_zh
```

Each is a CTranslate2 model plus a SentencePiece file. `tools/translate_service.py`
loads them; the Rust side talks to it over one JSON object per line.

## Run

```sh
./target/release/aris-translate          # the daemon, with its tray icon
./target/release/aris-translate trigger   # translate what is selected right now
./target/release/aris-translate window    # open the window, or bring it forward
```

Add a KDE custom shortcut for `aris-translate trigger` (Shift+Alt+T is what this
was written for) and that is the whole loop.

To start it at login, put the same command in an autostart entry:

```ini
[Desktop Entry]
Type=Application
Name=Translator
Exec=/full/path/to/aris-translate
Icon=accessories-dictionary
Terminal=false
```

## Limits

- Chinese (simplified) and English only. More languages means more models and
  more memory.
- No OCR. Text on a picture or inside a game is not read; this works on
  selectable text.
- The panel appears top left 60 px in, hides itself after 12 seconds, and can be
  given a fixed direction with `--pair`.
- Corners, themes and sizes are tuned to the machine it was written on. Theme
  files live in `window/themes/` if you want yours to look different.
