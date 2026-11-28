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

## Что делает Actify

Actify публикует музыкальную, видео- и стриминговую активность в Discord Rich Presence. Приложение определяет медиа из десктопных плееров и браузеров и показывает в Discord название, исполнителя или канал, альбом, обложку, прогресс воспроизведения и ссылку «Слушать»/«Смотреть».

## Нативный интерфейс (Этап 3)

- Один Rust-бинарник: окно рисует **Slint 1.19** с программным рендерером — без Electron, Node.js, WebView2 и .NET.
- Фиксированное окно 774x472, кастомный заголовок 46 px и сайдбар 176 px: **Сейчас играет**, **Платформы**, **Настройки**, **О программе**.
- **Сейчас играет**: обложка 168x168, тип медиа, название/исполнитель/альбом, прогресс, платформа, кнопка «Не показывать эту активность» и предпросмотр Discord в двух вариантах.
- **Платформы**: 5 групп и 31 строка с переключателями, иконками и ссылками на сайты.
- **Настройки**: обновления, язык RU/EN, трей, автозапуск с Windows, запуск в трее, кнопки Discord и блок-лист сайтов.
- **О программе**: Actify-rs by peshk0v, оригинальный Actify by goshkow (MIT), ссылки на репозитории и лицензию.
- Иконка в трее с меню «Открыть Actify-rs» / «Выйти», throttle клика 250 мс, закрытие окна оставляет приложение в трее.
- UI и ядро общаются через mpsc-канал команд и `slint::invoke_from_event_loop`; сеть (Discord, метаданные, обложки, обновления) в потоке UI не выполняется.
- Шрифт Inter в комплекте (`assets/fonts`, SIL OFL) — без Google Fonts и без зависимости от списка системных шрифтов.

Проверки:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release
```

## Лицензия

Распространяется по [лицензии MIT](LICENSE).

Copyright (c) 2026 goshkow (оригинальный Actify)  
Copyright (c) 2026 peshk0v (форк Actify-rs)
