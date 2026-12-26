# ClipGrade

A small, fast clipboard manager for Windows 10 and 11, written in **Rust**. It
sits in the system tray and opens a searchable clipboard history right above
your text cursor.

**[Download the latest version](https://github.com/lucaboox/ClipGrade/releases/latest)**
and run `ClipGrade-Setup.exe`. Updating from 1.x works the same way and keeps
your history, pins, tags, themes and settings.

## Screenshots

| Popup | Right-click menu and tags |
|:---:|:---:|
| ![Popup](screenshots/popup.png) | ![Right-click menu](screenshots/menu.png) |
| **Shortcut settings** | **Theme settings** |
| ![Shortcut settings](screenshots/shortcut.png) | ![Theme settings](screenshots/theme.png) |
| **Clipboard history** | **Tags** |
| ![Clipboard history](screenshots/clipboard-history.png) | ![Tags](screenshots/tags.png) |

## Features

- **Captures text, images and copied image files.** Copying the same thing again
  moves it to the top instead of adding a duplicate.
- **Keeps the last 30 to 100 items.** Pinned items don't count and stay until you
  delete them.
- **Tags** with a name and color, which search finds too.
- **Search** by typing, with tabs for All, Pinned and Images.
- **Pastes straight into the field you were typing in.** The popup never takes
  focus.
- **Hover preview** of long text and larger images.
- **Themes:** Dark, Light and your own, with import and export.
- **Light on memory:** about 10 MB after starting and 20 to 25 MB in use in
  testing. Version 1.x used around 200 MB.

## Using it

| Action | How |
|---|---|
| Open or close | `Ctrl+Shift+V`, or `Win+V` if you turn it on |
| Paste an item | Click it, or press `Enter` |
| Move the selection | `↑` / `↓` |
| Search | Start typing |
| Paste, Copy, Pin, Tags, Delete | Right-click an item |
| Close | `Esc`, or click outside |

Right-click the tray icon for settings, history, updates, **Start on boot** and
Exit. Double-click it to open the clipboard.

## Settings

- **Shortcut:** use `Win+V`, or click the shortcut and press new keys. If the keys
  are already taken, ClipGrade tells you and leaves the shortcut empty. You can
  also switch to double-click to paste, pause in fullscreen apps and start on boot.
- **Theme:** pick a theme, or create one and click any color to change it.
- **Clipboard:** the full history and how much of it to keep. Double-clicking here
  copies an item without pasting.
- **Tags:** add, recolor and delete tags. Deleting a tag takes it off its items and
  keeps the items.
- **About:** version, updates and your data folder.

## Updates

ClipGrade looks for a new version once a day and shows a notification when there
is one. Choose **Update now** under **About**: it downloads the installer, checks it
against the SHA-256 that GitHub lists for the file, installs it and opens again.
Windows asks for permission each time, because ClipGrade is installed for all users.

## Good to know

- **Win+V** belongs to Windows, so ClipGrade uses a keyboard hook to get to it
  first. This only works while ClipGrade is running and changes nothing in Windows.
- **Programs running as administrator** can't be reached by ClipGrade's shortcut or
  paste unless ClipGrade runs as administrator too. That is a Windows rule.
- **Games with anti-cheat:** ClipGrade uses keyboard and mouse hooks and sends
  `Ctrl+V`, like other clipboard managers. To be safe, turn on **Pause in
  fullscreen apps** or exit ClipGrade before playing.
- **Privacy:** your clipboard never leaves your computer. ClipGrade only goes
  online to ask GitHub for the latest release, once a day or when you check yourself.
  You can turn the daily check off under **About**.

## Where data is stored

`%AppData%\ClipGrade\`

- `entries.json`: your items, pins and tags
- `settings.json`: shortcut, themes, tag list and options
- `images\*.png`: captured images
- `*.v1-backup.json`: a copy of the first two, made the first time 2.x starts

## Building it

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cd rust
cargo build --release
cargo test
```

The program is `rust\target\release\ClipGrade.exe`. To make the installer, open
`ClipGrade.iss` with [Inno Setup 6](https://jrsoftware.org/isinfo.php).

| File in `rust/src` | Purpose |
|---|---|
| `main.rs` | Start-up, message loop, file dialogs |
| `app.rs` | Windows, input, tray, capture and paste |
| `history.rs` | The item list and its thumbnails |
| `pages.rs`, `dialog.rs`, `menu.rs` | Settings pages, dialogs, menus |
| `ui.rs`, `gfx.rs` | Shared controls and drawing (Direct2D) |
| `model.rs` | Items, settings, themes and saving |
| `clip.rs`, `img.rs` | Clipboard and image formats |
| `sys.rs` | Hooks, pasting, monitors |
| `update.rs` | Finding and installing new versions |
| `shots.rs` | Draws the README screenshots |

The C# source of version 1.x is still in the root of this repository.
