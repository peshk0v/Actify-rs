<div align="center">

# Actify-rs

**A native Rust rewrite of Actify for Windows 10/11.**

[Русская версия](README.ru.md)

<p>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-8b5cf6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Stack-Rust-c78de8?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/License-MIT-5bbd8d?style=for-the-badge" alt="MIT License">
</p>

</div>

> **Fork notice**
>
> Actify-rs is an independent, from-scratch **Rust** reimplementation by **peshk0v**, based on the original [Actify](https://github.com/goshkow/Actify) by **goshkow**.
> The original Electron/JavaScript codebase is kept in [`legacy-electron/`](legacy-electron/) for reference only and is no longer the shipping application.
> The original copyright notice and the full MIT license text are preserved in [LICENSE](LICENSE).

## What Actify does

Actify publishes music, video, and livestream activity to Discord Rich Presence. It detects media from desktop players and browsers, then shows the title, artist or channel, album, artwork, playback progress, and a Listen/Watch link in Discord.

## Native UI (Stage 3)

- A single Rust binary: the window is rendered by **Slint 1.19** with the software renderer, so there is no Electron, Node.js, WebView2 or .NET at runtime.
- Fixed window 774x472 with a custom 46 px title bar and a 176 px sidebar: **Now playing**, **Platforms**, **Settings** and **About**.
- **Now playing**: 168x168 artwork, media type, title/artist/album, playback progress, platform row, "Hide this activity" and a two-variant Discord Rich Presence preview.
- **Platforms**: 5 groups and 31 rows with toggles, brand icons and home links.
- **Settings**: updates, RU/EN language, tray, Windows autostart, start-in-tray, Discord buttons and a website blocklist.
- **About**: Actify-rs by peshk0v, original Actify by goshkow (MIT), repository and license links.
- Tray icon with "Открыть Actify-rs" / "Выйти", 250 ms click throttle, closing the window keeps the app running in the tray.
- UI and core talk through an mpsc command channel and `slint::invoke_from_event_loop`; networking (Discord IPC, metadata, artwork, updates) never runs on the UI thread.
- Inter is bundled (`assets/fonts`, SIL OFL), so text does not depend on Google Fonts or the system font list.

Build and checks:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release
```

## License

Distributed under the [MIT License](LICENSE).

Copyright (c) 2026 goshkow (original Actify)  
Copyright (c) 2026 peshk0v (Actify-rs fork)
