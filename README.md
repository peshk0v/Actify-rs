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

## Status

Stage 0 — repository reorganization, legal attribution, and a complete reverse-engineering audit of the legacy application. The porting plan lives in [`ARCHITECTURE_AND_PORTING_PLAN.md`](ARCHITECTURE_AND_PORTING_PLAN.md).

## What Actify does

Actify publishes music, video, and livestream activity to Discord Rich Presence. It detects media from desktop players and browsers, then shows the title, artist or channel, album, artwork, playback progress, and a Listen/Watch link in Discord.

The Rust rewrite keeps the same product goal while targeting a small native binary with low idle memory usage (< 30–50 MB) and no Electron or .NET runtime.

## Repository layout

| Path | Purpose |
| --- | --- |
| `legacy-electron/` | Original Electron + React + .NET media bridge implementation, preserved for porting reference. |
| `ARCHITECTURE_AND_PORTING_PLAN.md` | Reverse-engineering notes, platform parser rules, Windows integration details, crate selection, and staged implementation prompts. |
| `LICENSE` | MIT license with the original `goshkow` copyright and the `peshk0v` fork notice. |

The Rust workspace (`Cargo.toml`, `src/`, `crates/`) will be added in Stage 1.

## Attribution requirements

This project must always make the following clear:

- The application is **Actify-rs**, a Rust rework by **peshk0v**.
- It is based on the original **Actify** by **goshkow**.
- The original project is distributed under the MIT license.

These credits must appear in:

1. `README.md` / `README.ru.md`.
2. The application's **About** window or tab.
3. Build metadata in `Cargo.toml` (`authors`, `description`, `repository`, and a copyright/attribution field).

## Building

The Rust build instructions will be added in Stage 1. The legacy Electron project is preserved in [`legacy-electron/`](legacy-electron/) (see `package.json` and `scripts/`) and is not used for releases.

## License

Distributed under the [MIT License](LICENSE).

Copyright (c) 2026 goshkow (original Actify)  
Copyright (c) 2026 peshk0v (Actify-rs fork)
