<div align="center">

# Actify-rs

**Нативная переработка Actify на Rust для Windows 10/11.**

[English version](README.md)

<p>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-8b5cf6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows 10 и 11">
  <img src="https://img.shields.io/badge/Stack-Rust-c78de8?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/License-MIT-5bbd8d?style=for-the-badge" alt="Лицензия MIT">
</p>

</div>

> **Уведомление о форке**
>
> Actify-rs — независимая переработка на **Rust** от разработчика **peshk0v**, основанная на оригинальном проекте [Actify](https://github.com/goshkow/Actify) автора **goshkow**.
> Исходный код на Electron/JavaScript сохранён в [`legacy-electron/`](legacy-electron/) только для справки и больше не является собираемым приложением.
> Оригинальный copyright и полный текст лицензии MIT сохранены в [LICENSE](LICENSE).

## Статус

Этап 0 — реорганизация репозитория, юридическая атрибуция и полный реверс-инжиниринг legacy-приложения. План портирования находится в [`ARCHITECTURE_AND_PORTING_PLAN.md`](ARCHITECTURE_AND_PORTING_PLAN.md).

## Что делает Actify

Actify публикует музыкальную, видео- и стриминговую активность в Discord Rich Presence. Приложение определяет медиа из десктопных плееров и браузеров и показывает в Discord название, исполнителя или канал, альбом, обложку, прогресс воспроизведения и ссылку «Слушать»/«Смотреть».

Переработка на Rust сохраняет продуктовую цель, но нацелена на небольшой нативный бинарник с низким потреблением памяти в фоне (< 30–50 МБ) и без зависимостей от Electron или .NET.

## Структура репозитория

| Путь | Назначение |
| --- | --- |
| `legacy-electron/` | Оригинальная реализация на Electron + React + .NET media bridge, сохранённая как reference для портирования. |
| `ARCHITECTURE_AND_PORTING_PLAN.md` | Заметки по реверс-инжинирингу, правила парсинга платформ, детали интеграции с Windows, выбор крейтов и промпты поэтапной реализации. |
| `LICENSE` | Лицензия MIT с оригинальным copyright `goshkow` и уведомлением о форке `peshk0v`. |

Rust-воркспейс (`Cargo.toml`, `src/`, `crates/`) появится на Этапе 1.

## Требования к атрибуции

В проекте всегда должно быть явно указано, что:

- приложение называется **Actify-rs** и является переработкой на Rust от **peshk0v**;
- оно основано на оригинальном **Actify** автора **goshkow**;
- оригинальный проект распространяется по лицензии MIT.

Эти сведения обязаны присутствовать:

1. В `README.md` / `README.ru.md`.
2. В окне или вкладке **«О программе»**.
3. В метаданных сборки `Cargo.toml` (`authors`, `description`, `repository`, а также поле с copyright/атрибуцией).

## Сборка

Инструкции по сборке Rust-версии появятся на Этапе 1. Legacy-проект на Electron сохранён в [`legacy-electron/`](legacy-electron/) (см. `package.json` и `scripts/`) и для релизов не используется.

## Лицензия

Распространяется по [лицензии MIT](LICENSE).

Copyright (c) 2026 goshkow (оригинальный Actify)  
Copyright (c) 2026 peshk0v (форк Actify-rs)
