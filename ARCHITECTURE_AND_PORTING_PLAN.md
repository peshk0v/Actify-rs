# Actify-rs: архитектура legacy-приложения и план портирования на Rust

> **Статус:** Этапы 0–3 завершены — репозиторий реорганизован, юридическая атрибуция добавлена, legacy-код проанализирован; бэкенд (SMTC, Discord, платформы, метаданные) и нативный GUI на Slint 1.19 с треем, настройками и экраном «О программе» готовы.
>
> **Автор форка:** peshk0v  
> **Оригинальный проект:** Actify, автор goshkow, лицензия MIT  
> **Дата аудита:** 2026-11-28  
> **Источник истины:** каталог [`legacy-electron/`](legacy-electron/) (Electron + React + .NET media bridge)

---

## 0. Резюме

Actify — Windows-приложение, которое определяет текущую медиа-активность (музыка, видео, стримы, работа в IDE) и публикует её в Discord Rich Presence. Оригинальная версия состоит из четырёх слоёв:

1. **Electron main process** (`electron/main.cjs`) — оркестратор: запускает media bridge, выбирает текущий трек, обогащает метаданные, общается с Discord RPC, управляет окном, треем, настройками и обновлениями.
2. **.NET media bridge** (`media-bridge/Program.cs`) — читает Windows SMTC (GSMTC), перечисляет окна, разбирает заголовки браузеров и IDE, опционально работает с Chrome DevTools Protocol, отдаёт NDJSON-снимки в stdout.
3. **React renderer** (`src/main.jsx`) — окно 774×472 с тремя экранами: «Сейчас играет», «Платформы», «Настройки».
4. **Инфраструктура** — NSIS-установщик, portable ZIP, GitHub Actions, собственный механизм обновлений через GitHub Releases.

**Цель Actify-rs:** сохранить поведение и поддерживаемые платформы, но заменить Electron/React/.NET на один нативный Rust-бинарник без WebView2, без .NET и без Node.js. Целевые показатели:

| Метрика | Цель |
|---|---|
| Память в фоне (Private Working Set) | ≤ 50 МБ, желательно 30–45 МБ |
| Память при открытом окне | ≤ 60 МБ |
| CPU в простое | ≤ 0.5% одного ядра |
| Холодный старт до трея | ≤ 300 мс |
| Размер установленного приложения | ≤ 25 МБ |
| Внешние runtime-зависимости | нет (кроме системных DLL Windows) |

**Рекомендуемый стек:** **Slint 1.19 + software renderer** для GUI, `windows` crate 0.62 для Win32/WinRT/UIA, `tokio` 1.54 для async-задач, собственный модуль Discord IPC (с `discord-rich-presence` 1.1 как прототипом), `tray-icon` 0.27 + `muda` 0.22 для трея. Tauri v2 отклонён для целевого сценария: WebView2 даёт слишком высокий baseline RAM. Подробное сравнение — в §9.

---

## 1. Продуктовое поведение и границы

### 1.1 Что делает приложение

- Слушает системную медиа-сессию Windows (SMTC) и определяет, что играет или показывается.
- Поддерживает десктопные плееры, браузерные вкладки и IDE.
- Показывает в Discord: название, исполнителя/канал, альбом, обложку, прогресс и кнопку «Слушать»/«Смотреть».
- Учитывает паузу: по умолчанию трек на паузе скрывается; опционально остаётся с меткой «На паузе».
- Позволяет включать/выключать платформы, скрывать конкретные треки и блокировать домены.
- Работает в системном трее, умеет запускаться вместе с Windows и в трее.
- Проверяет обновления через GitHub Releases (stable/beta).

### 1.2 Что не поддерживается

- Локальные файлы, открытые в обычных десктопных плеерах, по умолчанию не публикуются. Это осознанное ограничение оригинала.
- Нет управления плеером (play/pause/next) — только чтение состояния.
- Нет серверной части, аккаунтов и телеметрии.
- Нет мобильных платформ и macOS/Linux в текущем объёме.

### 1.3 Поддерживаемые платформы

Всего 31 запись в UI: 1 «Браузер», 10 музыкальных, 6 видео, 2 стриминговых, 12 IDE.

| Группа | Платформы |
|---|---|
| Браузер | Браузер (fallback для неизвестных сайтов) |
| Музыка | Яндекс Музыка, Apple Music, SoundCloud, YouTube Music, VK Музыка, Amazon Music, Deezer, Tidal, Сбер Звук, Spotify |
| Видео | YouTube, VK Видео, Rutube, Disney+, Netflix, Кинопоиск |
| Стримы | Twitch, Kick |
| Разработка | VS Code, IntelliJ IDEA, PyCharm, WebStorm, RustRover, CLion, GoLand, PhpStorm, Rider, RubyMine, DataGrip, Android Studio |

`Медиаплеер` присутствует в карте Client ID и поисковых ссылок, но отсутствует в `PLATFORM_DEFINITIONS`; в оригинале треки с этой платформой отбрасываются как неподдерживаемые. В Rust это нужно решить явно: либо поддержать как fallback-плеер, либо сохранить текущее поведение и не публиковать.

---

## 2. Репозиторий и юридическая атрибуция

### 2.1 Структура после Этапа 0

```
Actify-rs/
├── .git/
├── .gitignore
├── LICENSE
├── README.md
├── README.ru.md
├── ARCHITECTURE_AND_PORTING_PLAN.md
└── legacy-electron/
    ├── electron/
    │   ├── main.cjs
    │   └── preload.cjs
    ├── media-bridge/
    │   ├── Program.cs
    │   ├── BrowserCdp.cs
    │   └── ShareMusic.MediaBridge.csproj
    ├── src/
    │   ├── main.jsx
    │   ├── styles.css
    │   └── assets/activify.svg
    ├── public/
    │   ├── platform-icons/*
    │   └── album-art-v2.png
    ├── build/
    ├── scripts/
    ├── .github/workflows/release.yml
    ├── package.json
    ├── package-lock.json
    ├── vite.config.js
    ├── index.html
    └── CHANGELOG.md
```

`legacy-electron/` — **только справочный код**. Он не собирается, не входит в релиз и не должен подключаться к Rust-сборке. Все новые исходники находятся в корне.

### 2.2 Лицензия

`LICENSE` содержит:

- оригинальный copyright `Copyright (c) 2026 goshkow`;
- уведомление о форке `Copyright (c) 2026 peshk0v (Actify-rs fork)`;
- полный неизменённый текст MIT.

Условия MIT требуют сохранять copyright и текст разрешения в копиях/существенных частях ПО. Поэтому:

- нельзя удалять строку goshkow;
- нельзя менять формулировку MIT на более ограничительную;
- при распространении бинарников нужно включать `LICENSE` в установщик/архив;
- в интерфейсе и метаданных нужно явно указывать происхождение.

### 2.3 Обязательная атрибуция

В приложении должны быть:

1. Окно/вкладка **«О программе»**:
   - «Actify-rs — нативная переработка Actify на Rust»;
   - «Автор переработки: peshk0v»;
   - «Оригинальный Actify: goshkow, MIT License»;
   - ссылки на оба репозитория и текст лицензии.
2. `Cargo.toml`:
   - `authors = ["peshk0v"]`;
   - `description = "Actify-rs — native Rust rework of Actify by goshkow"`;
   - `repository = "https://github.com/peshk0v/Actify-rs"`;
   - `license = "MIT"`;
   - `[package.metadata.actify]` с полями `original-author`, `original-repository`, `fork-author`, `attribution`.
3. `README.md` / `README.ru.md` — уже добавлено.

Рекомендуемый фрагмент `Cargo.toml`:

```toml
[package]
name = "actify-rs"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
authors = ["peshk0v"]
description = "Actify-rs — native Rust rework of Actify by goshkow"
repository = "https://github.com/peshk0v/Actify-rs"
license = "MIT"
readme = "README.md"

[package.metadata.actify]
original-author = "goshkow"
original-repository = "https://github.com/goshkow/Actify"
fork-author = "peshk0v"
attribution = "Actify-rs is a Rust rework of Actify by goshkow, distributed under the MIT License."
```

`Cargo.toml` не имеет стандартного поля `copyright`, поэтому атрибуция дублируется в `authors`, `description`, `[package.metadata.actify]` и в UI.

---

## 3. Архитектура legacy-приложения

### 3.1 Компоненты и ответственность

| Компонент | Файл | Ответственность |
|---|---|---|
| Electron main | `legacy-electron/electron/main.cjs` | Lifecycle, окно, трей, IPC, конфиг, media bridge, выбор трека, метаданные, Discord RPC, обновления |
| Preload | `legacy-electron/electron/preload.cjs` | Узкий IPC-контракт `window.shareMusic` |
| Renderer | `legacy-electron/src/main.jsx` | UI, локализация, настройки, превью Discord |
| Media bridge | `legacy-electron/media-bridge/Program.cs` | SMTC/WinRT, окна, UIA, IDE, NDJSON |
| CDP helper | `legacy-electron/media-bridge/BrowserCdp.cs` | Чтение медиа из Chromium через DevTools Protocol |
| Сборка | `legacy-electron/package.json`, `build/`, `scripts/` | Vite, electron-builder, NSIS, portable ZIP |
| CI | `legacy-electron/.github/workflows/release.yml` | GitHub Release по тегу `v*` |

### 3.2 Поток данных

```
Windows SMTC (GSMTC) ─┐
Win32 окна + UIA      ├─> media-bridge (C#) ──NDJSON──> Electron main
Chromium CDP (9222+)  ┘                                   │
                                                          ├─> выбор primary track
                                                          ├─> metadata resolver
                                                          │   (Yandex, iTunes, YouTube,
                                                          │    SoundCloud, og:*, Bing)
                                                          ├─> artwork cache/validate
                                                          ├─> Discord RPC (SET_ACTIVITY)
                                                          └─> IPC track:update ──> React UI
```

Ключевое свойство: **Electron main не читает SMTC и окна напрямую**. Все поля `source`, `sourceGroup`, `sessionKey`, `foreground`, `site`, `sourceUrl`, `sourceContext`, `browserWindows`, `candidateDiagnostics`, `allTracks` приходят от .NET-моста. При портировании этот слой можно объединить в один процесс, но контракт данных нужно сохранить.

### 3.3 Жизненный цикл

Порядок запуска (`main.cjs:2033-2106`):

1. `Menu.setApplicationMenu(null)`.
2. Очистка временных каталогов Actify.
3. Регистрация IPC-обработчиков.
4. Миграция данных из `%APPDATA%\sharemusic` (config + art).
5. Запуск локального HTTP-сервера обложек.
6. **Запуск media bridge до создания окна** — чтобы Chromium не потерял foreground-владельца и bridge корректно сопоставил SMTC-сессию при первом опросе.
7. Создание окна.
8. Создание трея.
9. Применение автозапуска.
10. Таймер переподключения Discord каждые 5 с.

Single instance: `app.requestSingleInstanceLock()`; второй экземпляр завершается, первый показывает окно (`main.cjs:15-22`). Это критично: два процесса дадут дублирующий bridge и два RPC-клиента.

`window-all-closed` не завершает приложение — процесс живёт в трее. `before-quit` выставляет `isQuitting`, убивает bridge, закрывает арт-сервер и уничтожает трей.

### 3.4 Окно

- 774×472, `frame:false`, `resizable:false`, `maximizable:false`, `fullscreenable:false`.
- `transparent:true`, `backgroundColor:'#00000000'`, `hasShadow:false`.
- Кастомный title bar 46 px, кнопки «свернуть» и «закрыть».
- `show: !process.argv.includes('--hidden')` — автозапуск в трей.
- Закрытие при `minimizeToTray` перехватывается и прячет окно, а не завершает процесс.
- Меню приложения отключено.
- CSP и кастомные протоколы отсутствуют; обложка для UI отдаётся локальным HTTP-сервером.

### 3.5 Протокол media bridge

- Запуск: `spawn(exe, [artDirectory], { windowsHide: true })`.
- Один аргумент — каталог для `current-art.jpg`; флагов управления нет.
- stdout — NDJSON: одна JSON-строка на сообщение, UTF-8.
- stdin не читается; мост только читает состояние.
- Опрос SMTC каждые **350 мс**; emission только при изменении сериализованной строки. При играющем треке `positionMs` меняется каждый тик, поэтому строка идёт каждые 350 мс; на паузе — только при изменении полей.
- `null` — валидное состояние «ничего не играет».
- Electron режет буфер по `/\r?\n/`, парсит JSON, переименовывает `tracks` → `allTracks`, вызывает `handleTrack`.
- Ошибка spawn обнуляет ссылку; `exit`/`close` не обрабатывается, перезапуска нет. Смерть bridge = потеря данных навсегда (через 30 с grace очищается presence).
- stderr не читается.
- В `--once` режиме мост делает один снимок; `--self-test`, `--window-test`, `--browser-test` — диагностические режимы.

Поля снимка, которые использует main:

| Поле | Назначение |
|---|---|
| `title`, `artist`, `album` | Метаданные трека |
| `platform` | Человеческое имя платформы |
| `source`, `sourceGroup` | Процесс/AUMID и группа источника |
| `sessionKey` | Идентификатор медиа-сессии |
| `sourceUrl`, `site`, `sourceContext` | URL/домен/контекст вкладки или окна |
| `positionMs`, `durationMs` | Позиция и длительность |
| `paused`, `playing` | Состояние |
| `foreground` | Является ли источник активным окном |
| `browserWindowCount`, `browserWindows` | Диагностика браузерных окон |
| `candidateDiagnostics` | Диагностика выбора |
| `tracks` | Все кандидаты для параллельных активностей |

### 3.6 Конвейер main process

Основные шаги `handleTrack` (`main.cjs:1406-1680`):

1. Неизвестная платформа → лог и `handleTrack(null)`.
2. Формирование `currentTracks` с учётом браузерных/десктопных кандидатов.
3. `browserSelectionHold` — подтверждённая провайдерная браузерная активность не заменяется фоновым пакетом другой платформы без foreground/совпадения страницы.
4. `browserFallbackReplacement` — generic-браузер не затирает подтверждённого провайдера в течение 30 с.
5. `isBrowserDowngrade` — тот же медиафайл без провайдерного контекста не понижает платформу до «Браузер».
6. `sameTrack` — merge позиции/длительности/паузы/site/sourceUrl/sessionKey/album/art.
7. Новая сессия — сброс параллельных клиентов, классификация, metadata resolve.
8. Детект перемотки: ожидаемая позиция `lastObservedPositionMs + Δt`; drift > 1500 мс → сброс подписи и повторная публикация.
9. Автоочистка паузы через 60 000 мс, если трек всё ещё на паузе.
10. `track:update` в UI; публикация в Discord, если платформа включена, трек не скрыт, `durationMs > 0 || live || dev`.
11. `scheduleParallelPublish` с debounce 120 мс для остальных платформ.

`handleTrack(null)`:

- Если есть текущий трек — запускается таймер 30 000 мс; любой новый пакет сбрасывает его.
- По истечении — очистка `currentTracks`, отмена классификации, `track:update:null`, сброс подписей, `clearActivity` для основного и параллельных клиентов.

Идентичность:

- `normalizedMediaTitle` — lower-case `ru-RU`, сжатие пробелов, trim.
- `sameMediaItem` — равные заголовки и разница длительностей < 2500 мс (или одна неизвестна).
- `sameSessionItem` — совпадение `sessionKey`, иначе `source` + `sameMediaItem`.
- `sameSourcePage` — первый `https?://` из строки, сравнение `hostname + pathname`.
- `metadataTrackKey` — `sessionKey\0title\0platform\0sourceUrl\0sourceContext`.

### 3.7 IPC-контракт renderer ↔ main

`preload.cjs` предоставляет `window.shareMusic`:

| Метод | Канал | Назначение |
|---|---|---|
| `connectDiscord()` | `discord:connect` | Подключение к Discord |
| `getConfig()` | `config:get` | Полный конфиг |
| `saveConfig(patch)` | `config:save` | Частичное обновление конфига |
| `getPlatforms()` | `platforms:get` | Список платформ + иконки |
| `setPlatformEnabled(platform, enabled)` | `platforms:setEnabled` | Вкл/выкл платформы |
| `hideActivity(scope)` | `activity:hide` | Скрыть трек/платформу/сайт |
| `setPresence(payload)` | `discord:setPresence` | Ручная публикация (в UI не используется) |
| `getCurrentTrack()` | `track:getCurrent` | Текущий трек |
| `getDiscordStatus()` | `discord:status` | Статус подключения |
| `getUpdateInfo()` | `update:info` | Версия и настроен ли источник |
| `checkForUpdates()` | `update:check` | Проверка обновлений |
| `applyUpdate(update)` | `update:apply` | Скачивание и установка |
| `openUrl(url)` | `open:url` | Открыть внешнюю ссылку |
| `windowMinimize()` | `window:minimize` | Свернуть окно |
| `windowClose()` | `window:close` | Закрыть/скрыть в трей |
| `onTrackUpdate(cb)` | `track:update` | Подписка на трек, возвращает unsubscribe |
| `onDiscordStatus(cb)` | `discord:status` | Подписка на статус, возвращает unsubscribe |

Особенность: `discord:status` используется и как `invoke`, и как push-событие. В Rust это нужно разделить на команду `get_discord_status` и событие `discord_status_changed`.

---

## 4. Перехват медиа в Windows

### 4.1 SMTC / GSMTC

Media bridge использует WinRT:

- `Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager.RequestAsync()` — один раз при старте.
- `manager.GetSessions()` — все сессии.
- `manager.GetCurrentSession()` — текущая/предпочтительная сессия.
- `session.GetPlaybackInfo().PlaybackStatus` — `Playing`, `Paused`, прочее.
- `session.TryGetMediaPropertiesAsync()` — `Title`, `Artist`, `AlbumTitle`, `Subtitle`, `AlbumArtist`, `Genres`, `Thumbnail`.
- `session.GetTimelineProperties()` — `Position`, `EndTime`; `EndTime` используется как duration.
- `session.SourceAppUserModelId` — AUMID приложения.

Особенности:

- События не подписываются; только polling каждые 350 мс.
- `TryGetMediaPropertiesAsync()` без таймаута: зависший плеер может повесить цикл.
- `EndTime` для live-сессий может быть 0.
- Thumbnail сохраняется в `current-art.jpg` через `DataReader`; файл перезаписывается каждый тик, даже если байты те же.
- WinRT требует COM-апартмента; в Rust нужен `RoInitialize`/`CoInitializeEx` на выделенном потоке.
- `ReferenceEquals(session, preferredSession)` в C# работает для RCW; в Rust нужен ключ `(AUMID, title, artist, album, duration)`.

Рекомендация для Rust:

- Выделенный поток с `MTA`, владеющий `GlobalSystemMediaTransportControlsSessionManager`.
- `tokio::sync::watch` или `mpsc` для передачи `MediaSnapshot` в async-часть.
- Таймаут на `TryGetMediaPropertiesAsync` через `tokio::time::timeout` нельзя применить напрямую к WinRT-вызову; обернуть в отдельный поток/`spawn_blocking` с таймаутом и пересоздавать менеджер при зависании.
- Кэшировать thumbnail по `(sessionKey, hash)` и не писать файл, если байты не изменились.

### 4.2 Окна, заголовки и UI Automation

Bridge перечисляет окна через Win32:

- `GetTopWindow`, `GetWindow(GW_HWNDNEXT)`, `IsWindowVisible`, `GetWindowText`.
- Классы браузерных окон: `Chrome_WidgetWin_1`, `MozillaWindowClass`.
- Процессы браузеров: `chrome`, `msedge`, `firefox`, `opera`, `brave`, `vivaldi`, `yandex`.
- Для каждого окна — процесс, заголовок, URL из омнибокса и заголовки вкладок.

UI Automation:

- `AutomationElement.FromHandle`.
- `TreeWalker.ControlViewWalker` / `RawViewWalker`.
- Поиск `Edit`/`ComboBox` с `ValuePattern`; приоритет `AutomationId == "addressEditBox"` или `Name` содержит `address|адрес|search|поиск`.
- Глубина ControlView ≤ 7, остановка на `ControlType.Document`; RawView ≤ 10.
- Вкладки: `ControlType.TabItem`, сначала выбранные (`SelectionItemPattern.IsSelected`), затем все; фильтр предупреждений «использует много памяти».
- Нормализация URL: абсолютный URI, иначе regex `^(?:www\.)?[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:\:\d+)?(?:[/?#]|$)` с префиксом `https://`.

Скоринг окна:

- Прямое вхождение title +100, artist +45, album +45.
- Токены: title +55 + 12×min(n,5), artist +35 + 10×min(n,4), album +8×min(n,3).
- Стоп-слова: `the, and, watch, live, stream, music, video, google, chrome`.
- Неоднозначность: если есть окна со score ≥ best − 12 и ≥ 2 разные платформы (кроме generic), результат пустой.

### 4.3 Chromium DevTools Protocol

`BrowserCdp.cs`:

- Порты 9222–9240, проверка `GET http://127.0.0.1:{port}/json/version`.
- Таймаут HTTP 350 мс; кэш портов 10 с.
- `GET /json/list` → цели `type == "page"` с непустым `webSocketDebuggerUrl`, максимум 24.
- WebSocket-таймаут 450 мс на вкладку.
- Одна команда `Runtime.evaluate` с `returnByValue: true`, `awaitPromise: true`.
- JS: `document.querySelectorAll('audio,video')`, активные `!paused && readyState > 0`, `navigator.mediaSession.metadata`, `document.visibilityState`, `document.hasFocus()`.
- Кэш контекстов 600 мс.
- Фильтр: `Playing || PositionMs > 0 || DurationMs > 0`.
- Скоринг: title 100, artist 45, album 45, playing +50, visible +25, focused +100; порог 45.
- CDP работает только если Chromium запущен с `--remote-debugging-port`; флагов запуска в коде нет.
- Ошибки глушатся; диагностики нет.

Для Rust: `reqwest` для `/json/version` и `/json/list`, `tokio-tungstenite` для WebSocket, `serde_json` для DTO, `tokio::time::timeout`. Сохранить константы 350/600/450 мс, порты 9222–9240, лимит 24, буфер 8 KiB.

### 4.4 IDE

- Процессы: `code`, `code-insiders`, `idea`, `idea64`, `pycharm`, `pycharm64`, `webstorm`, `webstorm64`, `rider`, `rider64`, `clion`, `clion64`, `goland`, `goland64`, `phpstorm`, `phpstorm64`, `rubymine`, `rubymine64`, `datagrip`, `datagrip64`, `studio`, `studio64`.
- Заголовок VS Code: `" - Visual Studio Code"`, `" - Visual Studio Code - Insiders"`, варианты с em dash.
- Заголовок JetBrains: `Project — File — IDE` или `Project – File – IDE`.
- `title = File || Project`, `artist = Project`, `album = IDE`, `platform` по процессу, `positionMs/durationMs = 0`.
- IDE побеждает, если оно foreground **или** нет ни одной сессии в статусе `Playing`.
- Ветка `rustrover` в `PlatformFromSource` недостижима: процесса нет в `IsDevelopmentProcess`, хотя суффикс заголовка есть. В Rust исправить.

### 4.5 Выбор primary track

Скоринг кандидатов:

- `Playing` +100, `Paused` +10.
- Preferred (GSMTC current) +70.
- Непустое matching window +55.
- Foreground-матч трека +55, иначе preferred + совпадение платформы foreground +25.
- Не-generic платформа +20.
- Браузерный контекст +120.
- CDP score +score.
- Тот же `sessionKey`, что прошлый выбор, +90.
- Явный foreground-выбор и другая группа +500.
- Липкость группы: +330 preferred / +250 иначе.

Выбор:

1. Сначала только `Playing`; если их нет — один `Paused` (`.Take(1)`).
2. `OrderByDescending(Score).First()`.
3. Если статус ушёл из `Playing/Paused` — `null`.
4. `PublishedCandidates`: все не-браузерные + ровно один лучший браузерный.

---

## 5. Платформы и парсеры

### 5.1 Мастер-таблица

Client ID зашиты в `main.cjs:181-215`. Все IDE используют один Client ID. `homeUrl` — для кнопки «Открыть».

| key | Отображаемое имя | Client ID | homeUrl | Тип |
|---|---|---|---|---|
| `browser` | Браузер | `1534004712423030904` | — | browser |
| `yandex` | Яндекс Музыка | `1534005166599176202` | `https://music.yandex.ru/` | music |
| `apple` | Apple Music | `1534005775993798817` | `https://music.apple.com/` | music |
| `soundcloud` | SoundCloud | `1534006054495453226` | `https://soundcloud.com/` | music |
| `youtube` | YouTube Music | `1534006353062924330` | `https://music.youtube.com/` | music |
| `youtube-video` | YouTube | `1534046787969486918` | `https://www.youtube.com/` | video |
| `vk-video` | VK Видео | `1534280780367397035` | `https://vkvideo.ru/` | video |
| `vk-music` | VK Музыка | `1534281158697943160` | `https://vk.com/music` | music |
| `amazon-music` | Amazon Music | `1534282411368644638` | `https://music.amazon.com/` | music |
| `deezer` | Deezer | `1534282613286502541` | `https://www.deezer.com/` | music |
| `tidal` | Tidal | `1534282981097865237` | `https://tidal.com/` | music |
| `sber-zvuk` | Сбер Звук | `1534283419209437224` | `https://zvuk.com/` | music |
| `spotify` | Spotify | `1534303995655622867` | `https://open.spotify.com/` | music |
| `rutube` | Rutube | `1534303756521443521` | `https://rutube.ru/` | video |
| `disney-plus` | Disney+ | `1534304325570924564` | `https://www.disneyplus.com/` | video |
| `netflix` | Netflix | `1534304578919469116` | `https://www.netflix.com/` | video |
| `kinopoisk` | Кинопоиск | `1534304758175891737` | `https://www.kinopoisk.ru/` | video |
| `twitch` | Twitch | `1534302014228529283` | `https://www.twitch.tv/` | stream |
| `kick` | Kick | `1534302251844108328` | `https://kick.com/` | stream |
| `vscode` | Visual Studio Code | `1534356089376739398` | `https://code.visualstudio.com/` | dev |
| `intellij` | IntelliJ IDEA | `1534356089376739398` | `https://www.jetbrains.com/idea/` | dev |
| `pycharm` | PyCharm | `1534356089376739398` | `https://www.jetbrains.com/pycharm/` | dev |
| `webstorm` | WebStorm | `1534356089376739398` | `https://www.jetbrains.com/webstorm/` | dev |
| `rustrover` | RustRover | `1534356089376739398` | `https://www.jetbrains.com/rust/` | dev |
| `clion` | CLion | `1534356089376739398` | `https://www.jetbrains.com/clion/` | dev |
| `goland` | GoLand | `1534356089376739398` | `https://www.jetbrains.com/go/` | dev |
| `phpstorm` | PhpStorm | `1534356089376739398` | `https://www.jetbrains.com/phpstorm/` | dev |
| `rider` | Rider | `1534356089376739398` | `https://www.jetbrains.com/rider/` | dev |
| `rubymine` | RubyMine | `1534356089376739398` | `https://www.jetbrains.com/ruby/` | dev |
| `datagrip` | DataGrip | `1534356089376739398` | `https://www.jetbrains.com/datagrip/` | dev |
| `android-studio` | Android Studio | `1534356089376739398` | `https://developer.android.com/studio` | dev |

### 5.2 Порядок определения источника

`PlatformFromSource(source, windowTitle)` (`Program.cs:607-673`):

1. **URL в заголовке — абсолютный приоритет.**
   - Извлекается `https?://[^\s]+`, обрезаются `) ] } " '`.
   - Хост lower-case, снимается `www.`.
   - Точные/поддоменные проверки: `twitch.tv`, `kick.com`, `vkvideo.ru`, `rutube.ru`, `kinopoisk.ru`, `music.yandex.ru/.com`, `music.apple.com`, `soundcloud.com`, `open.spotify.com/spotify.com`, `music.youtube.com`, `youtube.com`.
2. **URL есть, но хост не поддержан** → «Браузер», если источник браузерный.
3. **Desktop AUMID** (до текстовых маркеров):
   - `applemusic`, `apple.music` → Apple Music;
   - `yandexmusic`, `yandex.music` → Яндекс Музыка;
   - `spotify` → Spotify;
   - `soundcloud` → SoundCloud;
   - `youtube.music`, `youtubemusic` → YouTube Music;
   - `amazonmusic` → Amazon Music;
   - `deezer` → Deezer;
   - `tidal` → Tidal;
   - `zvuk` → Сбер Звук.
4. **Текстовые маркеры** по `source + " " + windowTitle`:
   - `music.yandex|yandex music|яндекс музыка`;
   - `music.apple|apple music|applemusic`;
   - `soundcloud.com|\bsoundcloud\b`;
   - `open.spotify|\bspotify\b`;
   - `music.youtube|youtube music|ytmusic`;
   - `vkvideo|vk video|vk видео|vk.com/video`;
   - `vk музыка|vk.com/music|vk.com/audio`;
   - `music.amazon|amazon music`;
   - `\bdeezer\b`, `\btidal\b`;
   - `zvuk|сбер звук|sber zvuk`;
   - `twitch.tv|\btwitch\b`;
   - `kick.com|kick streaming| - kick|on kick|watch live on kick`;
   - `rutube.ru|\brutube\b`;
   - `disneyplus.com|disney+`;
   - `netflix.com|\bnetflix\b`;
   - `kinopoisk.ru|кинопоиск|\bkinopoisk\b`;
   - `youtube.com|youtube` → YouTube;
   - имена браузеров → Браузер;
   - иначе → Медиаплеер.

**Важный дефект legacy:** в `Program.cs` строки 637, 642, 649, 1065 содержат двойную перекодировку UTF-8 (`Р‘СЂР°СѓР·РµСЂ` вместо `Браузер`, `РЇРЅРґРµРєСЃ РњСѓР·С‹РєР°` вместо `Яндекс Музыка`, `РЎР±РµСЂ Р—РІСѓРє` вместо `Сбер Звук`). Из-за этого:
- generic-браузер и desktop-Яндекс/Сбер получают неверные строки;
- сравнения `platform == "Браузер"` в main и bridge не срабатывают;
- self-test не может пройти одновременно по всем кейсам.

В Rust использовать **корректные UTF-8-литералы** и закрепить это unit-тестами. Не копировать битые строки.

#### 5.2.1 Rust-реализация (Этап 5)

Порядок `detect::detect_platform()` отличается от legacy намеренно — сначала AUMID, потому что desktop-плеер нельзя путать с браузером:

1. **AUMID** (`detect_platform` → `platform_from_aumid`): таблица `AUMID_RULES`; отдельно `YANDEX_MUSIC_MARKERS` (6 маркеров: `yandexmusic`, `yandex.music`, `yandex music`, `yandex.desktop.music`, `yandexdesktopmusic`, `music.yandex.desktop`).
2. **URL в заголовке** (`platform_from_text_traced` → `PageUrl`): хост, `www.`, точные/поддоменные правила.
3. **URL неизвестен, но источник браузерный** → `DetectionStep::GenericUrlBrowser` («Браузер»).
4. **Текстовые маркеры** (`TextMarker`) по `source + title`.
5. **Браузерный fallback** (`BrowserFallback`) только для `SourceKind::Browser`.
6. Иначе — `Unsupported`.

Ключевые исправления относительно legacy:

- `BROWSER_MARKERS` больше не содержит голого `yandex` — иначе AUMID Яндекс Музыки классифицировался как браузер. Добавлены `yandexbrowser`, `yandex browser`, `browser.exe` и др. (11 маркеров).
- `is_browser_source()` возвращает `false` для `is_yandex_music_player()`, поэтому SMTC-сессия плеера не попадает в браузерную группу.
- `SourceKind` (`Desktop` / `Browser` / `Unknown`) и `Detection` (`platform`, `step`, `source_kind`, `url_host`, `matched_marker`) дают трассировку; она выводится в `--diagnostics` и проверяется в `tests/yandex_detection.rs`.

### 5.3 Браузерные подсказки

`browserPlatformHint` (`main.cjs:699-744`):

1. Сначала `sourceUrl + site`:
   - `music.yandex|yandex music` → yandex;
   - `music.apple|apple music` → apple;
   - `soundcloud` → soundcloud;
   - `music.youtube|youtube music|ytmusic` → youtube;
   - `vkvideo|vk.com/video` → vk-video;
   - `vk.com/(music|audio)` → vk-music;
   - `rutube` → rutube;
   - `kinopoisk` → kinopoisk;
   - `kick` → kick;
   - `twitch` → twitch;
   - `youtube.com|youtube` → youtube-video;
   - `spotify|open.spotify` → spotify.
2. Если URL есть, но правил нет → «Браузер».
3. Затем `sourceContext`: `kick|watch live on kick` → Kick; `twitch` → Twitch.
4. Затем объединённая строка `sourceUrl + site + sourceContext` с русскими маркерами:
   - `яндекс музыка`, `vk видео|vk video`, `vk музыка`, `кинопоиск`, `watch live on kick` и т.д.

Порядок критичен: URL важнее заголовка. Пример: `https://kick.com/jesusavgn` с заголовком `... Watch Live on Twitch` должен дать **Kick**, а не Twitch.

`inferBrowserPlatform` в оригинале содержит мёртвый код: после `if (contextHint) return contextHint` и раннего `return null` каталоговые пробы недостижимы. В Rust либо выбросить мёртвую ветку, либо реализовать честный fallback по каталогам (iTunes/Yandex/SoundCloud) и покрыть тестами.

### 5.4 Извлечение полей по платформам

#### Яндекс Музыка

- API: `https://api.music.yandex.net/search?text=<title artist>&type=track&page=0`.
- Берётся первый результат.
- Обложка: `coverUri` с `%%` → `600x600`, префикс `https://`.
- URL: `/album/{id}` если `trackCount > 1`, иначе `/album/{id}/track/{trackId}`.
- Артист/альбом — из ответа API; при отсутствии — из SMTC.

#### Apple Music

- iTunes Search: `https://itunes.apple.com/search?entity=song&limit=10&term=<query>`.
- Скоринг: точное совпадение title, artist-contains первого слова артиста.
- Обложка: `artworkUrl100` с заменой размера.
- Fallback: `resolveAppleMusicWebSearch` — поиск страницы Apple Music и `og:*`.
- Если альбом пуст, а artist содержит `" — "` или `" - "`, разделить: левая часть — artist, правая — album.

#### YouTube Music / YouTube

- Поиск: `https://www.youtube.com/results?search_query=<query>`.
- Первый `"videoRenderer":{"videoId":"…"}`.
- URL: `https://music.youtube.com/watch?v=<id>` или `https://www.youtube.com/watch?v=<id>`.
- Обложка: `https://i.ytimg.com/vi/<id>/hqdefault.jpg`.

#### SoundCloud

- Сначала метаданные страницы `sourceUrl`: `"publisher_metadata"` → `"artist"` (окно 700 символов), `og:title`, `og:image`, `twitter:image`, `og:url`.
- Затем `https://api-v2.soundcloud.com/search/tracks` с `client_id`.
- `client_id` извлекается из HTML soundcloud.com: последние 20 `<script src>`, regex `/client[_-]?id[^A-Za-z0-9_-]{0,10}([A-Za-z0-9_-]{20,})/i`; кэшируется навсегда.
- Скоринг: title 100/50, artist-вхождение +20.
- Обложка: `artwork_url` `-large` → `-t500x500`.

#### VK Видео, Rutube, Кинопоиск, Twitch, Kick, Disney+, Netflix

- `resolveVideoWebMetadata`.
- Поисковые URL:
  - Кинопоиск: `https://www.kinopoisk.ru/index.php?kp_query=`;
  - Rutube: `https://rutube.ru/search/?query=`;
  - VK Видео: `https://vkvideo.ru/search?q=`;
  - Twitch: `https://www.twitch.tv/search?term=`;
  - Kick: `https://kick.com/search?query=`;
  - Disney+: `https://www.disneyplus.com/search?q=`;
  - Netflix: `https://www.netflix.com/search?q=`.
- `og:title`, `og:image`, `og:url`.
- Kick: канал из `/^(.+?)\s+Stream\s+-\s+Watch Live on Kick$/i` → `https://kick.com/<channel>`.
- Twitch: `artist`, если не содержит «неизвест» → `https://www.twitch.tv/<artist>`.
- Rutube: если открыта страница поиска — первая ссылка `/video/<id>/`, затем повторный запрос.
- Заголовок `og:title` отбрасывается, если матчит `/^(?:поиск|search|кинопоиск|rutube|vk видео)/i`.

#### Остальные музыкальные платформы

- Если нет обложки — `resolveCrossProviderMusicMetadata` (iTunes + Yandex, порог 145).
- Затем Bing Images как последний fallback.

#### IDE

- `title = File || Project`.
- `artist = Project`.
- `album = IDE`.
- `art = null`; для Discord используется `DEVELOPMENT_ICON_URLS` (raw.githubusercontent.com).
- `positionMs = durationMs = 0`, `paused = false`.

### 5.5 Фолбэки

- Пустой title → `"Без названия"`.
- Пустой artist (не видео) → `"Неизвестный исполнитель"`.
- Видео-платформы: `artist = ""`.
- `IsVideoPlatform`: YouTube, VK Видео, Rutube, Disney+, Netflix, Кинопоиск, Twitch, Kick.
- `IsLivePlatform`: Twitch, Kick.
- `IsDevelopmentPlatform`: 12 IDE.
- `site` — первый доменоподобный токен из контекста; может быть мусорным, поэтому в Rust лучше брать `sourceUrl` host с валидацией.

### 5.6 Тестовые кейсы

`media-bridge/Program.cs --self-test`:

- `track — SoundCloud soundcloud.com` → SoundCloud.
- `open.spotify.com` → Spotify.
- `music.apple.com` → Apple Music.
- `music.youtube.com` → YouTube Music.
- `www.youtube.com/watch?v=test` → YouTube.
- `music.yandex.ru` → Яндекс Музыка.
- `vkvideo.ru` → VK Видео.
- `VK Видео — смотреть онлайн бесплатно` → VK Видео.
- `vk.com/audio` → VK Музыка.
- `music.amazon.com` → Amazon Music.
- `deezer.com` → Deezer.
- `tidal.com` → Tidal.
- `zvuk.com` → Сбер Звук.
- `twitch.tv` → Twitch.
- `kick.com` → Kick.
- `rutube.ru` → Rutube.
- `Чистота понимания LIVE - смотреть видео онлайн на RUTUBE` → Rutube.
- `disneyplus.com` → Disney+.
- `netflix.com` → Netflix.
- `kinopoisk.ru` → Кинопоиск.
- `Коп-звезда (2026) смотреть сериал онлайн — Кинопоиск` → Кинопоиск.
- `unknown.example` → Браузер.
- `AppleMusic.exe` + `Kinopoisk - unrelated foreground window` → Apple Music.
- `YandexMusic` + `Kick - unrelated foreground window` → Яндекс Музыка (в оригинале ожидание битое).

`scripts/test-platforms.cjs`:

- Извлекает `browserPlatformHint` из `main.cjs` через `new Function`.
- Проверяет 4 URL-first кейса:
  1. `https://kick.com/jesusavgn` + `... Watch Live on Twitch` → Kick.
  2. `https://soundcloud.com/wwoowwoo/villian` + `VILLIAN, madk1d` → SoundCloud.
  3. `https://music.yandex.ru/album/1/track/2` + `Kinopoisk - похожи` → Yandex Music.
  4. `https://music.youtube.com/watch?v=1` + `YouTube` → YouTube Music.
- Проверяет наличие 27 платформ, Client ID, имён и иконок.
- Проверяет антирегрессионные маркеры в исходниках (хрупкий grep-тест; при порте заменить на Rust unit/integration tests).

---

## 6. Обложки и ссылки

### 6.1 Источники обложек

1. **SMTC thumbnail** — основной источник для десктопных плееров. Bridge сохраняет `current-art.jpg`; Electron отдаёт его UI через локальный HTTP.
2. **Провайдерные API/страницы:**
   - Яндекс Музыка: `coverUri` → `https://.../600x600`.
   - Apple Music: `artworkUrl100` с заменой размера.
   - YouTube: `https://i.ytimg.com/vi/<id>/hqdefault.jpg`.
   - SoundCloud: `artwork_url` с `-t500x500`.
   - VK Видео/Rutube/Кинопоиск/Twitch/Kick/Disney+/Netflix: `og:image` / страница.
3. **Cross-provider** — iTunes + Yandex, порог 145.
4. **Bing Images** — последний fallback; до 16 URL, первые 8 скачиваются, выбирается ближайший по перцептивному отпечатку 24×24.
5. **IDE** — `DEVELOPMENT_ICON_URLS` (raw.githubusercontent.com).

### 6.2 Валидация

`validateRemoteArtwork`:

- только `http(s)`;
- запрет `localhost`, `127.0.0.1`, `::1`;
- HEAD; при неуспехе/не-image — GET с `Range: bytes=0-65535`;
- валидно, если `ok` и `image/*` или расширение в URL;
- кэш 15 мин при успехе, 30 с при провале.

### 6.3 Локальный арт-сервер

- HTTP на `127.0.0.1`, порт `0` (случайный).
- Путь `/current-art.jpg`.
- Файл `<userData>/art/current-art.jpg`.
- `Cache-Control: no-store`.
- URL с `?v=<mtimeMs>` для инвалидации.
- Для Discord loopback **не используется**: `assets.large_image` должен быть публичным HTTPS. Локальный сервер нужен только UI.

### 6.4 Ссылки Listen/Watch

- `payload.url` заполняется провайдерным резолвером, иначе поисковой картой:
  - Яндекс, Apple, SoundCloud, YouTube Music, YouTube, VK, Amazon, Deezer, Tidal, Сбер, Spotify, Rutube, Disney+, Netflix, Кинопоиск, Twitch, Kick.
- `safeActivityUrl`:
  - только `http(s)`;
  - удаляет `utm_*`, `from`, `ref`, `source`;
  - если > 512 символов — срезает query/hash, fallback `${origin}/`.
- Кнопка:
  - видео → «Смотреть», музыка → «Слушать»;
  - плюс «Actify» → `https://github.com/goshkow/Actify` при `shareActify`;
  - максимум 2 кнопки.

### 6.5 Rust-дизайн

- `ArtworkCache` с TTL и отрицательным кэшем.
- `reqwest` с таймаутами, лимитом размера, проверкой `Content-Type`.
- Для UI: `data:` URL или `slint::Image` из байтов; не поднимать локальный HTTP-сервер.
- Для Discord: только публичный HTTPS; если провайдер не дал — fallback Bing/поиск.
- Не использовать loopback в `assets.large_image`.
- Хранить `sha256`/`blake3` байтов, чтобы не перезаписывать файл и не дёргать UI.

**Реализовано на Этапе 5:**

- SMTC thumbnail читается через `DataReader` (`Storage_Streams`) в отдельном потоке-супервизоре; байты сохраняются в `paths::media_cache_dir()` (`%TEMP%/Actify-rs-media`) как `smtc-<sha256>.img`, UI получает `file://`-URL.
- `prune_local_thumbnails(64)` удаляет старые файлы; кэш провайдерных обложек ограничен `ARTWORK_MAX_ENTRIES = 512`.
- `ArtworkOrigin` (`Yandex`, `Apple`, `YouTube`, `SoundCloud`, `OpenGraph`, `Bing`, `DevelopmentIcon`, `Smtc`) попадает в `ResolvedMetadata.art_origin` и в `--diagnostics` как `art_source`.
- `yandex_cover_url` нормализует `%%`, готовый размер и отсутствие шаблона, всегда отдаёт HTTPS.
- `validate_remote_artwork` при транспортной ошибке HEAD повторяет запрос через GET с `Range: bytes=0-65535`; `file://` и loopback в Discord не публикуются (проверено `resolver`-тестом).

---

## 7. Discord RPC

### 7.1 Транспорт

Оригинал использует `discord-rpc` с транспортом `ipc`:

- named pipe `\\?\pipe\discord-ipc-0` … `discord-ipc-9`;
- handshake: opcode 0, JSON `{ "v": 1, "client_id": "<id>" }`;
- фрейм: 4 байта LE opcode + 4 байта LE length + JSON;
- команда `SET_ACTIVITY`, args `{ pid, activity }`;
- ответ с `evt: "ACK"` / `ERROR`.

В Rust:

- прототип — `discord-rich-presence = "1.1"`;
- целевая реализация — собственный `discord/ipc.rs` на `tokio::net::windows::named_pipe`:
  - перебор pipe 0..9;
  - handshake;
  - очередь сообщений;
  - nonce и ожидание ACK;
  - reconnect с backoff;
  - отдельный клиент на каждый Client ID.

### 7.2 Activity payload

```json
{
  "pid": 1234,
  "activity": {
    "type": 2,
    "details": "Название трека",
    "state": "Исполнитель",
    "assets": {
      "large_image": "https://...",
      "large_text": "Альбом"
    },
    "buttons": [
      { "label": "Слушать", "url": "https://..." }
    ],
    "timestamps": { "start": 1710000000000, "end": 1710000180000 },
    "instance": false
  }
}
```

Правила:

- `type`: IDE → `0` (Playing), видео → `3` (Watching), музыка → `2` (Listening); в dev-сборке оригинал ставит `0` для всех.
- `details`: title; минимум 2 символа, иначе добавляется пробел.
- `state`: `artist || platform || "Медиа"`.
- `assets`: только если `discordArt` — публичный `http(s)`; `large_text` = album/title, на паузе `На паузе · m:ss / m:ss`.
- `buttons`: максимум 2; Listen/Watch + Actify.
- `timestamps`:
  - IDE: `{ start: detectedAt }`;
  - пауза: `{}`;
  - `durationMs > positionMs`: `{ start: now - positionMs, end: start + durationMs }`;
  - иначе `{}`.
- `instance: false`.
- `party` не используется.

### 7.3 Дедупликация и лимиты

- Signature: `[trackKey, sessionKey, sourceContext, album, discordArt, url, paused, durationMs]` через `\0`.
- Совпадение → ранний выход, чтобы не тратить лимит Discord (5 обновлений / 20 с на клиента).
- Retry: `[350, 900, 1800, 3500, 6000]` мс, максимум 5 попыток.
- Переподключение: каждые 5 000 мс, если клиента нет.
- Параллельные клиенты: по одному на Client ID; debounce 120 мс; generation-токен для отсечения устаревших публикаций.
- При падении `SET_ACTIVITY` — сброс подписи и retry.

### 7.4 Мультиклиентность

Оригинал публикует несколько активностей одновременно: основной трек + до одной браузерной + другие платформы. Для этого создаётся отдельный RPC-клиент на каждый Client ID. Это нестандартное поведение Discord, но оно работает.

В Rust:

- `PresenceManager` хранит `HashMap<ClientId, PresenceClient>`.
- Основной трек — отдельный клиент.
- Параллельные — только если включена соответствующая платформа и трек не скрыт.
- Очистка неиспользуемых клиентов.
- Не смешивать IDE: у всех IDE один Client ID, поэтому одновременно может быть только одна IDE-активность.

### 7.5 Тестирование

- Фейковый Discord IPC-сервер (named pipe) для unit/integration tests.
- Проверять handshake, payload, ACK, reconnect, отказ при занятом pipe.
- Проверять, что пауза не отправляет timestamps и что кнопки не превышают 2.
- Проверять rate-limit политику на стороне менеджера.

---

## 8. Системные функции Windows

### 8.1 Конфигурация

Путь: `%APPDATA%\actify\config.json` (Electron `app.getPath('userData')`).

Дефолты:

| Поле | Тип | Default |
|---|---|---|
| `platformsEnabled` | object | `{}` (все включены) |
| `showListenButton` | bool | `true` |
| `showWatchButton` | bool | `true` |
| `showPausedTrack` | bool | `false` |
| `shareActify` | bool | `true` |
| `minimizeToTray` | bool | `true` |
| `launchAtStartup` | bool | `false` |
| `launchInTrayAtStartup` | bool | `false` |
| `autoCheckUpdates` | bool | `true` |
| `includeBetaUpdates` | bool | `version.contains("-beta")` |
| `acrylicBackdrop` | bool | `false` (заглушка) |
| `updateRepository` | string | `goshkow/Actify` |
| `language` | `"ru"|"en"|null` | `null` |
| `blockedDomains` | string[] | `[]` |
| `hiddenActivities` | string[] | `[]` |

Нормализация `blockedDomains`: trim → lower-case → срезать `http(s)://` → срезать `www.` → взять до первого `/` → уникализация.

Матчинг: `site == domain || site.endsWith("." + domain)`.

`hiddenActivities`: ключ `platform\0title\0artist`. В UI управления нет; записи накапливаются.

В Rust:

- `config.json` с `schema_version`.
- Атомарная запись: temp + `rename`.
- `serde(default)` для новых полей.
- Миграция из `%APPDATA%\actify\config.json` и `%APPDATA%\sharemusic\`.
- Не читать файл на каждый вызов; держать `Arc<RwLock<Config>>`.
- Валидация домена при загрузке.

### 8.2 Трей

- Иконка `activify.ico` (в оригинале опечатка; в Rust — `actify.ico` или `app.ico`).
- Tooltip `Actify`.
- Меню: «Открыть Actify», separator, «Выйти».
- Клик по иконке — показать окно; throttle 250 мс.
- Закрытие окна при `minimizeToTray` — скрыть, не выходить.
- `tray-icon` 0.27 + `muda` 0.22; на Windows создать на потоке с message loop.

### 8.3 Автозапуск

Оригинал:

- `app.setLoginItemSettings`.
- Сначала удаляет старые Run-записи, где имя/путь матчит `actify|electron`.
- Затем одна запись `name: "Actify"`, `path: PORTABLE_EXECUTABLE_FILE || exe`, `args: ["--hidden"]` при `launchInTrayAtStartup`.
- В dev-сборке принудительно выключает.

Rust:

- `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- Значение `Actify-rs` = `"C:\path\actify-rs.exe" --hidden`.
- Не трогать чужие записи; удалять только свои и legacy `Actify` после подтверждения/миграции.
- Проверять существование exe.
- Для portable — путь к portable exe, не к распакованному temp.

### 8.4 Single instance

- Windows named mutex `Global\ActifyRs` или `Local\ActifyRs`.
- При втором запуске — отправить сообщение первому (`WM_COPYDATA` или named pipe) и показать окно.
- `single-instance` 0.3 — простой вариант; для полного контроля — Win32 mutex + hidden window.

### 8.5 Логи и временные файлы

- Лог: `%APPDATA%\actify\actify-debug.log`, JSONL, ротация при 8 МБ (оставлять 75%).
- В Rust: `tracing` + `tracing-appender`, daily/size rotation; не писать синхронно на каждый пакет.
- Temp: `%TEMP%\Actify*`, лимит 512 МБ, возраст 24 ч; удалять только свои каталоги.
- Не логировать персональные данные/URL с токенами; маскировать query.

### 8.6 Обновления

Оригинал:

- `checkForUpdates`:
  - репозиторий из `config.updateRepository` или `ACTIFY_UPDATE_REPOSITORY`;
  - `https://api.github.com/repos/<repo>/releases?per_page=20`;
  - fallback — Atom `https://github.com/<repo>/releases.atom`;
  - фильтр stable/beta;
  - semver-сравнение;
  - assets: `*-Setup.exe`, `*portable.zip`.
- `applyUpdate`:
  - только packaged;
  - portable — если `PORTABLE_EXECUTABLE_FILE`;
  - проверка хоста `github.com|objects.githubusercontent.com`;
  - лимит 512 МБ;
  - скачивание в `%TEMP%\Actify-update-<version>-<ts>`;
  - PowerShell-скрипт ждёт PID, ставит `/S` или распаковывает ZIP, копирует exe, перезапускает, чистит;
  - `app.quit()` через 250 мс.

Проблемы:

- нет проверки подписи;
- зависимость от PowerShell;
- имена ассетов зашиты;
- нет checksum.

Rust:

- GitHub API + `semver`.
- Скачивание с `reqwest`, лимит, таймаут, progress.
- Проверка `sha256` из release asset (добавить `checksums.txt`).
- Опционально Ed25519/minisign подпись манифеста.
- Отдельный helper `actify-updater.exe`:
  - ждёт завершения родителя по PID;
  - заменяет exe/распаковывает ZIP;
  - запускает новую версию;
  - удаляет temp.
- Для установленной версии — запуск установщика `/S`; для portable — замена файла.
- Никогда не выполнять произвольные команды из release notes.

### 8.7 Установщик и portable

Оригинал:

- NSIS, per-user (`perMachine:false`), `oneClick:false`, выбор папки.
- Кастомная финальная страница с 4 чекбоксами: запуск, автозапуск, ярлык на рабочем столе, ярлык в меню «Пуск».
- Ярлыки создаются вручную; `createDesktopShortcut/createStartMenuShortcut:false`.
- Uninstall удаляет ярлыки и `Run\Actify`, но не конфиг.
- Portable ZIP: `Actify.exe` + `README.md`.

Rust:

- NSIS 3.x через `makensis` (ближе всего к legacy) или WiX v4 через `cargo-wix`.
- Per-user установка в `%LOCALAPPDATA%\Programs\Actify-rs`.
- Те же 4 опции, локализация ru/en.
- Uninstall: ярлыки, Run-запись, опционально конфиг (спросить).
- Portable ZIP с `actify-rs.exe`, `LICENSE`, `README.md`.
- Подпись `signtool` в CI (сертификат в secrets).

### 8.8 Безопасность

- `open:url` — allowlist только `http`/`https`; в оригинале нет проверки схемы.
- Обновления — HTTPS, checksum, подпись, лимит размера.
- Конфиг — не исполняемый, но не доверять путям.
- Логи — маскировать токены.
- CDP — только loopback, без внешних подключений.
- UIA — только чтение.
- Не запускать PowerShell/cmd с пользовательскими строками.

---

## 9. Целевая архитектура Rust

### 9.1 Выбор GUI

| Вариант | Плюсы | Минусы | Оценка RAM |
|---|---|---|---|
| Tauri v2 + WebView2 | Переиспользование HTML/CSS, быстрый старт, готовые tray/autostart/updater плагины | WebView2 baseline, несколько процессов, сложнее уложиться в 50 МБ | 80–150 МБ |
| egui/eframe | Быстрая разработка, всё на Rust, хороший для инструментов | Immediate mode, стилизация «как в макете» вручную, GPU-контекст | 45–90 МБ |
| iced | Retained-mode, красивый API | Больше кода, wgpu, память выше | 60–100 МБ |
| **Slint 1.19** | Декларативный UI, компиляция в нативный код, software renderer, предсказуемая память, хорош для фиксированного окна | Стилизация и кастомный title bar вручную, меньше готовых виджетов | **25–50 МБ** |
| Win32 + Direct2D | Минимальная память, полный контроль | Максимальная трудоёмкость, много boilerplate | 15–30 МБ |

**Рекомендация:** Slint с `renderer-software` и `backend-winit`. Это лучший баланс «нативный вид + низкая память + скорость разработки» для окна 774×472 с тремя экранами. Если Slint окажется неудобен для кастомного title bar/анимаций, fallback — egui; архитектура должна позволять заменить UI-слой, не трогая core.

**Tauri не рекомендуется** для целевого показателя < 50 МБ: WebView2 даже при пустой странице обычно даёт 60–100 МБ private working set, плюс процессы `msedgewebview2.exe`.

### 9.2 Потоки и владение состоянием

```
Main thread
├─ Slint event loop
├─ window/tray show-hide
└─ UI state (Slint models)

WinRT/UIA thread (MTA)
├─ GSMTC manager
├─ window enumeration
├─ UI Automation
└─ sends MediaSnapshot via mpsc/watch

Tokio runtime thread (current_thread)
├─ resolver task (select primary + metadata)
├─ artwork task
├─ Discord presence tasks (per client)
├─ updater task
└─ config persistence

Tray thread (Win32 message loop)
└─ tray-icon + muda

Updater helper process (separate exe)
```

Почему так:

- Slint/winit требует main thread.
- WinRT и UIA требуют COM-апартмента; вынос на отдельный поток изолирует зависания.
- `tokio` current_thread достаточно для сети и IPC; меньше памяти, чем multi-thread.
- Tray на отдельном потоке с message loop упрощает `tray-icon` и не блокирует UI.
- Обновление — отдельный процесс, потому что Windows не даёт заменить запущенный exe.

**Дополнения Этапа 5:**

- `metadata::worker::MetadataWorker` — фоновый поток с `catch_unwind`, коалесингом одинаковых запросов и перезапуском при падении; UI забирает результат через `poll()` и не блокируется на сети.
- `windows::smtc` читает thumbnail в отдельном потоке под супервизором: таймаут чтения 3 с, шаг 250 мс, backoff пересоздания менеджера 2 → 30 с.
- `supervisor::Backoff` и `sleep_unless_stopped` — общий механизм повторов для супервизоров.
- `browser::uia` ограничивает обход дерева бюджетом 120 мс, чтобы зависшее приложение не блокировало опрос.

### 9.3 Модульная структура

```
src/
├── main.rs                 # точка входа, CLI, single instance
├── app.rs                  # AppState, запуск задач, event loop
├── model.rs                # Track, MediaSnapshot, Platform, MediaKind
├── config.rs               # Config, defaults, atomic save, migration
├── logging.rs              # tracing, rotation
├── paths.rs                # %APPDATA%, %TEMP%, cache
├── platform.rs             # Platform enum, client IDs, names, URLs
├── presence/
│   ├── mod.rs              # PresenceManager, dedupe, retry
│   └── discord_ipc.rs      # named pipe, handshake, SET_ACTIVITY
├── windows/
│   ├── mod.rs
│   ├── smtc.rs             # GSMTC polling
│   ├── window.rs           # enumeration, titles, processes
│   ├── uia.rs              # UI Automation, address bar, tabs
│   └── ide.rs              # IDE detection/parsing
├── browser/
│   └── cdp.rs              # /json, WebSocket, Runtime.evaluate
├── resolver/
│   ├── mod.rs              # primary selection, browser holds, grace
│   ├── rules.rs            # platform hints, video detection
│   └── metadata/
│       ├── mod.rs          # orchestration, cache
│       ├── yandex.rs
│       ├── apple.rs
│       ├── youtube.rs
│       ├── soundcloud.rs
│       ├── video_pages.rs
│       ├── bing.rs
│       └── html.rs         # og:*, decode
├── artwork.rs              # cache, validation, hash
├── system/
│   ├── tray.rs
│   ├── autostart.rs
│   ├── single_instance.rs
│   └── updater.rs
├── ui/
│   ├── mod.rs              # Slint bridge, callbacks
│   ├── strings.rs          # ru/en
│   └── models.rs
└── updater_helper.rs       # отдельный bin
ui/
└── app.slint
```

Для первого этапа достаточно одного crate с модулями. Workspace (`crates/actify-core`, `actify-windows`, `actify-ui`) можно ввести позже, если понадобится переиспользование/тесты. Не усложнять раньше времени.

### 9.4 Модель данных

```rust
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum MediaKind { Music, Video, Live, Development }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Platform {
    Browser, Yandex, Apple, SoundCloud, YouTubeMusic, YouTube,
    VkVideo, VkMusic, AmazonMusic, Deezer, Tidal, SberZvuk,
    Spotify, Rutube, DisneyPlus, Netflix, Kinopoisk, Twitch, Kick,
    VsCode, IntelliJ, PyCharm, WebStorm, RustRover, Clion,
    GoLand, PhpStorm, Rider, RubyMine, DataGrip, AndroidStudio,
}
```

Методы:

- `display_name(&self, locale) -> &'static str`;
- `client_id(&self) -> &'static str`;
- `home_url(&self) -> Option<&'static str>`;
- `kind(&self) -> MediaKind`;
- `is_video`, `is_live`, `is_development`;
- `from_legacy_name(&str) -> Option<Self>`;
- `serde` rename в `kebab-case` для совместимости с конфигом.

```rust
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub platform: Platform,
    pub kind: MediaKind,
    pub source: String,
    pub source_group: Option<String>,
    pub session_key: String,
    pub source_url: Option<String>,
    pub site: Option<String>,
    pub source_context: Option<String>,
    pub artwork_url: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub paused: bool,
    pub foreground: bool,
    pub live: bool,
}
```

```rust
#[derive(Clone, Debug)]
pub struct MediaSnapshot {
    pub tracks: Vec<Track>,
    pub primary: Option<Track>,
    pub captured_at: Instant,
}
```

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub schema_version: u32,
    pub platforms_enabled: HashMap<String, bool>,
    pub show_listen_button: bool,
    pub show_watch_button: bool,
    pub show_paused_track: bool,
    pub share_actify: bool,
    pub minimize_to_tray: bool,
    pub launch_at_startup: bool,
    pub launch_in_tray_at_startup: bool,
    pub auto_check_updates: bool,
    pub include_beta_updates: bool,
    pub acrylic_backdrop: bool,
    pub update_repository: String,
    pub language: Option<String>,
    pub blocked_domains: Vec<String>,
    pub hidden_activities: Vec<String>,
}
```

`Platform` в конфиге лучше хранить как стабильный ключ (`yandex`, `youtube-video`), а не как отображаемое имя. В legacy используется имя, что ломается при локализации/переименовании. В Rust — ключи.

### 9.5 События и каналы

```rust
pub enum AppEvent {
    Snapshot(MediaSnapshot),
    TrackChanged(Option<Track>),
    DiscordStatus { connected: bool, client_id: Option<String> },
    ConfigChanged(Config),
    UpdateAvailable(UpdateInfo),
    Toast(String),
}
```

- Poller → resolver: `tokio::sync::watch<MediaSnapshot>` (последний снимок важнее очереди).
- Resolver → UI: `mpsc` + `slint::invoke_from_event_loop`.
- Resolver → presence: `watch<Option<Track>>` + debounce.
- Config → tasks: `watch<Config>`.
- UI → app: команды через `mpsc` (`SetPlatformEnabled`, `SaveConfig`, `HideActivity`, `CheckUpdates`, `ApplyUpdate`, `Quit`).

### 9.6 Обработка ошибок и логирование

- `anyhow::Result` на границах задач; `thiserror` для доменных ошибок.
- Никаких `unwrap()` в runtime-путях; только в тестах.
- Каждая задача имеет supervisor: падение логируется и перезапускается с backoff.
- Poller не должен умирать из-за одной сессии: локальный `catch`/`Result` на каждую сессию.
- Логи: `tracing` с полями `platform`, `session_key`, `stage`; без токенов и полных URL.
- Метрики: время тика, число сессий, CDP-контекстов, размер кэша, RTT Discord.

### 9.7 Безопасность

- Все внешние URL — `url::Url`, только `http/https`.
- Запрет loopback/private IP для artwork.
- Лимит размера ответа (например, 10 МБ для изображений, 1 МБ для JSON).
- Таймауты на все сетевые вызовы.
- Обновления: checksum + подпись.
- Конфиг: атомарная запись, права текущего пользователя.
- Не логировать содержимое буфера обмена/заголовки с токенами.

---

## 10. Рекомендуемые крейты

Версии проверены через `cargo search` на 2026-11-28; на Этапе 1 зафиксировать точные версии в `Cargo.lock`.

### 10.1 Ядро и Windows

| Крейт | Версия | Назначение | Примечание |
|---|---|---|---|
| `windows` | 0.62 | Win32, WinRT, COM, реестр, DWM | Включить только нужные features |
| `windows-core` | 0.62 | Базовые типы `windows` | Транзитивно |
| `uiautomation` | 0.25 | UI Automation | Проверить совместимость с `windows` 0.62 через `cargo tree -d`; иначе прямой COM |
| `tokio` | 1.54 | Async runtime, time, sync, net, process | `rt` current_thread |
| `serde` | 1.0 | Сериализация | `derive` |
| `serde_json` | 1.0 | JSON | Конфиг, IPC, API |
| `regex` | 1.x | Парсеры | Unicode |
| `anyhow` | 1 | Ошибки на границах | |
| `thiserror` | 2 | Доменные ошибки | |
| `tracing` | 0.1 | Логи | |
| `tracing-subscriber` | 0.3 | Формат/фильтр | `env-filter`, `json` |
| `tracing-appender` | 0.2 | Ротация файлов | |
| `chrono` | 0.4 | Даты GitHub/логов | `serde` |
| `url` | 2 | Разбор URL | |
| `percent-encoding` | 2 | Query | |
| `open` | 5 | Открытие ссылок | Или `ShellExecuteW` |

### 10.2 Сеть и медиа

| Крейт | Версия | Назначение | Примечание |
|---|---|---|---|
| `reqwest` | 0.13 | HTTP | `default-features=false`, `json`, `gzip`, `native-tls`, `stream`; Schannel на Windows |
| `tokio-tungstenite` | 0.30 | CDP WebSocket | |
| `futures-util` | 0.3 | Stream/Sink | |
| `image` | 0.25 | Декод/энкод обложек | `jpeg`, `png`, `webp` |
| `sha2` | 0.10 | Хэши/checksum | Или `blake3` |
| `zip` | 9.9 | Portable update | |
| `semver` | 1.0 | Версии | |

### 10.3 GUI и системная интеграция

| Крейт | Версия | Назначение | Примечание |
|---|---|---|---|
| `slint` | 1.19 | GUI | `default-features=false`, `std`, `backend-winit`, `renderer-software` |
| `slint-build` | 1.19 | Компиляция `.slint` | build-dependency |
| `tray-icon` | 0.27 | Трей | Windows message loop |
| `muda` | 0.22 | Меню трея | |
| `single-instance` | 0.3 | Один экземпляр | Или Win32 mutex |
| `auto-launch` | 0.6 | Автозапуск | Или `windows-registry` |
| `windows-registry` | 0.100 | Реестр | Больше контроля, чем `auto-launch` |
| `discord-rich-presence` | 1.1 | Прототип Discord IPC | Заменить/обернуть своим клиентом |

### 10.4 Dev-зависимости

| Крейт | Назначение |
|---|---|
| `tempfile` | Временные каталоги |
| `wiremock` / `httpmock` | Мок HTTP API |
| `insta` | Снапшоты парсеров |
| `serial_test` | Тесты с глобальным состоянием |
| `criterion` | Бенчмарки парсеров/поиска |
| `assert_cmd` | CLI-тесты |

### 10.5 Альтернативы

- **Discord IPC:** `discord-rich-presence` 1.1 проста, но не даёт полного контроля над переподключением и несколькими клиентами. Рекомендуется собственная обёртка над named pipe; crate оставить для быстрого старта.
- **Updater:** `self_update` 1.3 умеет GitHub Releases, но хуже подходит для portable/NSIS и не проверяет подпись. Собственный updater + helper предпочтительнее.
- **UIA:** `uiautomation` 0.25 удобен, но тянет свою версию `windows`. Если возникает дублирование, использовать прямой COM через `windows`.
- **GUI:** egui — fallback, если Slint не подойдёт по анимациям/кастомному chrome.

### 10.6 `Cargo.toml` (эскиз)

```toml
[package]
name = "actify-rs"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
authors = ["peshk0v"]
description = "Actify-rs — native Rust rework of Actify by goshkow"
repository = "https://github.com/peshk0v/Actify-rs"
license = "MIT"
readme = "README.md"

[package.metadata.actify]
original-author = "goshkow"
original-repository = "https://github.com/goshkow/Actify"
fork-author = "peshk0v"

[dependencies]
windows = { version = "0.62", features = [
  "Foundation", "Foundation_Collections", "Media", "Media_Control",
  "Storage_Streams", "Win32_Foundation", "Win32_System_Com",
  "Win32_System_Registry", "Win32_System_Threading",
  "Win32_UI_Accessibility", "Win32_UI_Shell",
  "Win32_UI_WindowsAndMessaging", "Win32_Graphics_Dwm",
] }
tokio = { version = "1.54", features = ["rt", "time", "sync", "macros", "net", "process", "fs"] }
reqwest = { version = "0.13", default-features = false, features = ["json", "gzip", "native-tls", "stream", "charset"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
regex = "1"
anyhow = "1"
thiserror = "2"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter", "json"] }
tracing-appender = "0.2"
chrono = { version = "0.4", features = ["serde"] }
url = "2"
image = { version = "0.25", default-features = false, features = ["jpeg", "png", "webp"] }
sha2 = "0.10"
semver = "1"
zip = "9"
tokio-tungstenite = "0.30"
futures-util = "0.3"
open = "5"
slint = { version = "1.19", default-features = false, features = ["std", "backend-winit", "renderer-software"] }
tray-icon = "0.27"
muda = "0.22"
single-instance = "0.3"
windows-registry = "0.100"
discord-rich-presence = "1.1"

[build-dependencies]
slint-build = "1.19"

[profile.release]
lto = "thin"
codegen-units = 1
strip = true
panic = "abort"
```

`panic = "abort"` уменьшает бинарник, но усложняет восстановление после паник. Для фонового приложения допустимо; логировать паники через `std::panic::set_hook` до abort.

---

## 11. Поэтапный план портирования

### Этап 0 — выполнен

- Реорганизация репозитория.
- `LICENSE` с атрибуцией.
- `README.md` / `README.ru.md`.
- Аудит legacy.
- Этот документ.

### Этап 1 — каркас, SMTC, Discord RPC

**Цель:** рабочий фоновый бинарник без GUI, который читает SMTC и публикует активность в Discord.

Задачи:

1. `cargo init` в корне, `Cargo.toml` с атрибуцией, `rustfmt.toml`, `clippy.toml`.
2. Модули `model`, `config`, `paths`, `logging`, `platform`, `windows::smtc`, `presence`.
3. Single instance (mutex).
4. Конфиг с дефолтами и атомарной записью.
5. SMTC poller на отдельном MTA-потоке, интервал 350 мс.
6. Выбор одной сессии (preferred/playing), модель `Track`.
7. Discord IPC: handshake, `SET_ACTIVITY`, reconnect, dedupe.
8. CLI: `--once`, `--diagnostics`, `--hidden`, `--version`.
9. Unit-тесты: config defaults, platform mapping, presence payload, semver.
10. `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo build --release`.

**Acceptance:**

- С Spotify/YouTube Music в Discord появляется активность.
- Пауза скрывает трек (по умолчанию).
- При отсутствии Discord приложение не падает.
- Память в фоне ≤ 25 МБ (без GUI).
- Коммит: `feat(core): bootstrap actify-rs with smtc polling and discord ipc`.

### Этап 2 — платформы, парсеры, обложки и ссылки

**Цель:** паритет по поддерживаемым платформам и метаданным.

Задачи:

1. `Platform` enum + все 31 запись, Client ID, home URL, kind.
2. Определение источника: URL-first, AUMID, текстовые маркеры.
3. UIA: окна, address bar, вкладки, нормализация URL, скоринг.
4. CDP: порты, таймауты, `Runtime.evaluate`, скоринг.
5. IDE: процессы, заголовки, приоритет.
6. Browser hints и video inference.
7. Metadata resolvers: Yandex, Apple, YouTube, SoundCloud, video pages, cross-provider.
8. Artwork cache, validation, Bing fallback (опционально).
9. Listen/Watch URL, `safeActivityUrl`.
10. Fixtures/тесты: все кейсы из `--self-test` и `test-platforms.cjs`, плюс таблица реальных треков.
11. `cargo test`, `cargo clippy`.

**Acceptance:**

- 31 платформа определяется.
- Все self-test кейсы проходят (с исправленной кодировкой).
- Для Yandex/Apple/YouTube/SoundCloud/VK/Rutube/Twitch/Kick корректные title/artist/album/artwork/url.
- Нет падений при отсутствии сети; кэш и таймауты работают.
- Коммит: `feat(platforms): port platform detection and metadata resolvers`.

### Этап 3 — нативный GUI, трей, настройки

**Цель:** заменить React-интерфейс на Slint, сохранить UX.

Задачи:

1. `ui/app.slint`: окно 774×472, кастомный title bar, 3 экрана, модалки, тосты.
2. `ui/models.rs`: мост Slint ↔ Rust, `VecModel`, callbacks.
3. Экран «Сейчас играет»: обложка, метаданные, прогресс, платформа, скрытие активности, превью Discord.
4. Экран «Платформы»: 5 групп, 31 строка, toggle, иконки, home URL.
5. Экран «Настройки»: обновления, язык, трей, автозапуск, Discord-кнопки, blocklist.
6. Экран/вкладка «О программе» с обязательной атрибуцией.
7. Трей: иконка, меню, клик, закрытие в трей.
8. Локализация RU/EN, шрифт в комплекте (без Google Fonts).
9. Прогресс-тикер 250 мс, debounce, скрытие паузы.
10. Проверка RAM/CPU, `cargo build --release`.

**Acceptance:**

- Все три экрана функциональны.
- Трей и автозапуск работают.
- «О программе» содержит peshk0v/goshkow/MIT.
- Память с окном ≤ 60 МБ, в фоне ≤ 50 МБ.
- Коммит: `feat(ui): add slint shell, tray, settings and about`.

### Этап 4 — блоклисты, автозапуск, обновления, установщик

**Цель:** довести до релизного состояния.

Задачи:

1. Blocklists домена и скрытых активностей; нормализация и матчинг.
2. Автозапуск HKCU Run, `--hidden`, миграция legacy.
3. Updater: GitHub API, stable/beta, semver, assets, checksum, helper.
4. NSIS-установщик с 4 опциями, per-user, uninstall.
5. Portable ZIP.
6. GitHub Actions **`.github/workflows/release.yml`**: ручной запуск через `workflow_dispatch` с полем «версия», сборка установщика и portable, автосоздание GitHub Release (см. §8.7 «Сценарий ручного релиза»).
7. Подпись (если есть сертификат).
8. Документация: `docs/BUILD.md`, `docs/RELEASE.md`, `docs/PRIVACY.md` (если нужно).

**Acceptance:**

- Установка/удаление/portable работают на чистой Windows 10/11.
- Автозапуск в трее.
- Обновление с предыдущей версии (stable → beta и обратно).
- Блоклист домена реально скрывает активность.
- Вручную запускаемый GitHub Actions принимает версию из поля и публикует Release с артефактами Setup.exe и portable.zip в `peshk0v/Actify-rs`.
- Коммит: `feat(system): add blocklists, autostart, updater and installers`.

### Этап 5 — стабилизация и производительность

**Цель:** убрать хрупкость legacy, подтвердить метрики.

Задачи:

1. Supervisor задач, retry, восстановление после смерти poller/Discord.
2. Таймауты на WinRT/UIA/CDP/HTTP.
3. Кэши: metadata, artwork, negative, CDP; TTL и лимиты.
4. Профилирование RAM/CPU, устранение утечек.
5. Fuzz/property tests парсеров.
6. Логи и диагностика `--diagnostics`.
7. QA-матрица: 20+ сценариев (плееры, браузеры, IDE, пауза, переключение, сеть off, Discord off).
8. Обновить `ARCHITECTURE_AND_PORTING_PLAN.md` по фактам.

**Статус: выполнен 29.11.2026.** Фактические результаты:

- Детект переведён на порядок AUMID → URL → текст → браузерный fallback с трассировкой (`DetectionStep`), добавлены `tests/yandex_detection.rs` и `tests/parsers.rs` (property-тесты парсеров).
- Обложки: SMTC thumbnail в локальном кэше (`%TEMP%/Actify-rs-media`, SHA-256, prune 64), `ArtworkOrigin` в диагностике, повтор HEAD → GET Range.
- Супервизоры: `MetadataWorker`, поток чтения SMTC, `supervisor::Backoff`, бюджет UIA 120 мс.
- Профилирование (простой, окно скрыто): working set ≈ 30,7 МБ, private ≈ 9,5 МБ, CPU ≈ 0,16 %, 9 потоков, 238 handles.
- Soak 3 минуты: private −0,2 МБ, handles −11, threads −7 (без роста). 8-часовой прогон не выполнялся.
- QA-smoke: second instance завершается за 44 мс с кодом 0; `--hidden` даёт 0 видимых окон; `--diagnostics` возвращает JSON с `detection`, `art_source`, `source_group`.
- UI: все четыре экрана и модалки проверены скриншотами при 100 % DPI; вёрстка на `Theme`-константах, окно 780×478 (контент 774×472 + рамка).

**Acceptance:**

- [x] RAM в фоне ≤ 50 МБ (30,7 МБ), CPU ≤ 0,5 % (0,16 %).
- [ ] 8 часов работы без утечек и падений — сокращено до 3-минутного soak.
- [ ] Все тесты и clippy зелёные — проверяется в финальном прогоне.
- Коммит: `chore(hardening): fix program detection, artwork and ui polish`.


### 11.1 Quality gates

Перед каждым коммитом:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release
```

Дополнительно:

- `cargo tree -d` — не должно быть дублирующихся версий `windows`/`slint`.
- `Get-Process actify-rs | Select WorkingSet64` — замер памяти.
- Ручной smoke-тест Discord.

### 11.2 Git-процесс

- Коммиты после каждого крупного блока.
- Не делать `git push`.
- Сообщения в стиле Conventional Commits.
- Не коммитить `target/`, логи, секреты, `Cargo.lock` коммитить (бинарник).
- `.gitignore` уже обновлён.

---

## 12. Риски и решения

| Риск | Вероятность | Влияние | Решение |
|---|---|---|---|
| WinRT `TryGetMediaPropertiesAsync` зависает | Средняя | Высокое | Отдельный поток, watchdog, пересоздание менеджера |
| UIA медленный на большом десктопе | Высокая | Среднее | Кэш, ограничение глубины, фильтр процессов, poll 350–500 мс |
| CDP не работает без `--remote-debugging-port` | Высокая | Среднее | Документировать; UIA как основной fallback |
| Discord rate limit / несколько клиентов | Средняя | Высокое | Dedupe, backoff, ограничение параллельных, тесты |
| Обложка недоступна/не HTTPS | Высокая | Среднее | Валидация, fallback, кэш, не использовать loopback |
| Обновления без подписи | Средняя | Высокое | SHA256 + Ed25519/minisign, HTTPS, лимит |
| Антивирус реагирует на helper | Средняя | Среднее | Подпись, прозрачный helper, не PowerShell |
| Кастомный title bar/DPI | Средняя | Среднее | Per-monitor DPI, тесты 100/125/150/200% |
| Локализация/кириллица | Низкая | Среднее | UTF-8, тесты, не копировать mojibake |
| Потеря истории при переносе | Низкая | Низкое | `git mv` уже применён |
| MIT-атрибуция потеряется | Низкая | Высокое | Проверка в CI/ревью, About, Cargo metadata |
| Слишком большой бинарник | Средняя | Низкое | `strip`, `lto`, feature flags, без лишних крейтов |

---

## 13. Открытые вопросы

1. **GUI:** окончательно Slint или egui? Решить после прототипа Этапа 3.
2. **Discord:** сохранять ли мультиклиентность (несколько активностей) или ограничиться одной? Мультиклиентность — фича оригинала, но сложнее и рискованнее.
3. **Bing Images:** оставлять ли fallback? Это дополнительная нагрузка и нестабильный источник; можно сделать опцией.
4. **`Медиаплеер`:** поддерживать или сохранить отбрасывание?
5. **Обновления:** собственный helper или `self_update`? Нужна ли подпись в первом релизе?
6. **Репозиторий обновлений:** `peshk0v/Actify-rs` или отдельный `actify-rs-releases`?
7. **Код-сигнинг:** есть ли сертификат? Если нет — SmartScreen будет предупреждать.
8. **Лицензия иконок платформ:** иконки брендов используются как fallback; проверить условия использования перед публикацией.
9. **Локализация:** только RU/EN или добавить другие?
10. **Телеметрия:** нет; сохранить отсутствие.

---

## 14. Промпты для следующих сессий

Каждый промпт самодостаточен: его можно вставить в новую чистую сессию. Все промпты требуют прочитать этот документ и legacy-код, использовать субагентов, проверять сборку и делать локальный коммит без `git push`.

### Этап 1 — каркас, SMTC и Discord RPC

```text
Ты — Senior Rust-разработчик. Мы портируем Actify (Electron + React + .NET) на нативный Rust под Windows 10/11. Проект называется Actify-rs, автор форка — peshk0v, оригинал — Actify by goshkow (MIT).

Перед началом прочитай целиком:
1. ARCHITECTURE_AND_PORTING_PLAN.md (особенно §3, §4, §7, §9, §10, §11).
2. legacy-electron/electron/main.cjs — секции CONFIG_DEFAULTS, DEFAULT_DISCORD_CLIENT_IDS, setPresence, connectDiscord, startMediaBridge, handleTrack.
3. legacy-electron/media-bridge/Program.cs — ReadCurrentAsync, PlatformFromSource, MediaSessionKey, PublishedCandidates.
4. legacy-electron/package.json и README.md.

Задача Этапа 1 — создать каркас приложения и рабочий бэкенд без GUI:
- Инициализируй Cargo-проект в корне репозитория (edition 2024, rust-version 1.85), добавь атрибуцию в Cargo.toml: authors=["peshk0v"], description с упоминанием Actify by goshkow, license="MIT", [package.metadata.actify] с original-author/original-repository/fork-author.
- Добавь rustfmt.toml, clippy.toml, .cargo/config.toml при необходимости. Не коммить target/.
- Реализуй модули: model (Platform, MediaKind, Track, MediaSnapshot), config (дефолты из legacy, атомарная запись, schema_version), paths (%APPDATA%\Actify-rs, %TEMP%), logging (tracing + ротация), platform (31 платформа, Client ID, homeUrl), windows::smtc (GSMTC polling 350 мс на отдельном MTA-потоке), presence (Discord IPC: handshake, SET_ACTIVITY, reconnect, dedupe).
- Реализуй single instance через named mutex.
- Добавь CLI: --once, --diagnostics, --hidden, --version.
- Покрой тестами: дефолты конфига, маппинг платформ, payload presence (details >= 2 символов, type 0/2/3, timestamps при паузе), semver.
- Проверь: cargo fmt --all -- --check; cargo clippy --all-targets --all-features -- -D warnings; cargo test --all; cargo build --release.
- Сделай smoke-тест с Spotify или YouTube Music: активность должна появиться в Discord; при паузе — исчезнуть (showPausedTrack=false); при выключенном Discord приложение не падает.
- Замерь память фонового процесса; цель <= 25 МБ без GUI.
- Сделай локальный git commit с сообщением "feat(core): bootstrap actify-rs with smtc polling and discord ipc". Не делай git push.
- В ответе кратко перечисли созданные файлы, результаты проверок, замер памяти и известные ограничения.
```

### Этап 2 — платформы, парсеры, обложки и ссылки

```text
Ты — Senior Rust-разработчик. Продолжаем Actify-rs (Rust-порт Actify). Прочитай ARCHITECTURE_AND_PORTING_PLAN.md целиком, особенно §4, §5, §6, §10, §11.2, и legacy-код:
- legacy-electron/media-bridge/Program.cs (PlatformFromSource, ReadBrowserUrl, BrowserContextForTrack, ReadCurrentAsync, self-test).
- legacy-electron/media-bridge/BrowserCdp.cs.
- legacy-electron/electron/main.cjs (browserPlatformHint, inferBrowserPlatform, resolveTrackInfoUncached, resolveVideoWebMetadata, validateRemoteArtwork, safeActivityUrl).
- legacy-electron/scripts/test-platforms.cjs.

Задача Этапа 2 — паритет по платформам и метаданным:
- Реализуй Platform для всех 31 записи с ключами, отображаемыми именами, Client ID, homeUrl, kind; исправь битые UTF-8-литералы legacy (Браузер, Яндекс Музыка, Сбер Звук) и покрой их тестами.
- Реализуй определение источника: URL-first, AUMID, текстовые маркеры; порядок как в legacy.
- Реализуй UIA: перечисление окон, address bar, вкладки, нормализация URL, скоринг, правило неоднозначности ±12.
- Реализуй CDP: порты 9222–9240, таймауты 350/600/450 мс, Runtime.evaluate, скоринг, лимит 24 вкладки.
- Реализуй IDE: процессы, разбор заголовков VS Code/JetBrains, приоритет foreground/playing.
- Реализуй browser hints и video inference, включая URL-first кейс Kick/Twitch.
- Реализуй metadata resolvers: Yandex, Apple/iTunes, YouTube, SoundCloud, video pages (VK, Rutube, Kinopoisk, Twitch, Kick, Disney+, Netflix), cross-provider fallback.
- Реализуй artwork cache, HTTPS-валидацию, запрет loopback/private IP, TTL, fallback Bing (опционально, feature flag).
- Реализуй Listen/Watch URL и safeActivityUrl (удаление utm/from/ref/source, лимит 512).
- Перенеси все кейсы self-test и test-platforms.cjs в Rust unit/integration tests; добавь таблицу реальных треков для каждой платформы.
- Проверь cargo fmt, clippy -D warnings, cargo test, cargo build --release.
- Сделай smoke-тест: Yandex Music, Apple Music, YouTube Music, YouTube, SoundCloud, VK Видео, Rutube, Twitch, Kick, Кинопоиск.
- Локальный commit: "feat(platforms): port platform detection and metadata resolvers". Не делай git push.
- В ответе: что реализовано, какие кейсы прошли, какие платформы требуют ручной проверки, замер памяти.
```

### Этап 3 — Slint GUI, трей, настройки

```text
Ты — Senior Rust-разработчик. Продолжаем Actify-rs. Прочитай ARCHITECTURE_AND_PORTING_PLAN.md целиком, особенно §1, §3.7, §8.1–§8.3, §9, §11.3, и legacy-код:
- legacy-electron/src/main.jsx (все экраны, состояния, copy, platformDefaults).
- legacy-electron/src/styles.css (палитра, размеры, каскад).
- legacy-electron/electron/preload.cjs (IPC-контракт).
- legacy-electron/electron/main.cjs (окно, трей, config:save, applyLoginItemSetting).

Задача Этапа 3 — нативный GUI на Slint 1.19 (software renderer), трей и настройки:
- Создай ui/app.slint: окно 774×472, кастомный title bar 46 px, сайдбар 176 px, три экрана (Сейчас играет, Платформы, Настройки), модалки, тост.
- Реализуй экран «Сейчас играет»: обложка 168×168, тип медиа, title, artist, album/пауза, платформа, прогресс, кнопка скрытия, превью Discord (профиль + активность).
- Реализуй «Платформы»: 5 групп, 31 строка, toggle, иконки, home URL.
- Реализуй «Настройки»: обновления, язык RU/EN, трей, автозапуск, запуск в трее, Discord-кнопки, blocklist доменов.
- Добавь экран/вкладку «О программе» с обязательной атрибуцией: Actify-rs by peshk0v, original Actify by goshkow, MIT, ссылки на репозитории.
- Реализуй трей: иконка, меню «Открыть Actify-rs» / «Выйти», клик, закрытие в трей, throttle 250 мс.
- Реализуй мост UI ↔ core через mpsc и slint::invoke_from_event_loop; не блокируй UI сетью.
- Локализация RU/EN, шрифт в комплекте (без Google Fonts).
- Проверь: cargo fmt, clippy -D warnings, cargo test, cargo build --release; ручной smoke-тест трея, настроек, паузы, смены платформы.
- Замерь RAM с окном и в фоне; цель <= 60 МБ с окном и <= 50 МБ в фоне.
- Локальный commit: "feat(ui): add slint shell, tray, settings and about". Не делай git push.
- В ответе: скриншоты/описание экранов, замеры, известные отличия от legacy UI.
```

### Этап 4 — блоклисты, автозапуск, обновления, установщик

```text
Ты — Senior Rust-разработчик. Продолжаем Actify-rs. Прочитай ARCHITECTURE_AND_PORTING_PLAN.md целиком, особенно §8, §10.3, §11.4, и legacy-код:
- legacy-electron/electron/main.cjs (CONFIG_DEFAULTS, config:save, activity:hide, applyLoginItemSetting, checkForUpdates, applyUpdate).
- legacy-electron/build/installer.nsh.
- legacy-electron/scripts/package-portable.ps1, release-notes.ps1.
- legacy-electron/.github/workflows/release.yml.
- legacy-electron/package.json (electron-builder).

Задача Этапа 4 — релизная функциональность:
- Реализуй blocklists доменов и hidden activities: нормализация, матчинг site==domain || endswith("." + domain), сохранение, применение до публикации.
- Реализуй автозапуск HKCU\Software\Microsoft\Windows\CurrentVersion\Run, значение Actify-rs с --hidden, миграцию/удаление legacy Run\Actify, проверку существования exe.
- Реализуй updater: GitHub API releases (stable/beta), semver, выбор Setup.exe/portable.zip, скачивание с лимитом, SHA256 checksums, helper actify-updater.exe (ожидание PID, замена/распаковка, перезапуск, очистка temp). Не выполняй произвольные команды из release notes.
- Сделай NSIS-установщик per-user с 4 опциями (запуск, автозапуск, ярлык рабочего стола, ярлык меню Пуск), локали ru/en, uninstall без удаления конфига без подтверждения.
- Сделай portable ZIP: actify-rs.exe + LICENSE + README.md.
- Обнови GitHub Actions: Windows runner, cargo fmt/clippy/test/build, packaging, GitHub Release по тегу v*; артефакты Setup.exe и portable.zip; prerelease для тегов с -beta.
- Добавь docs/BUILD.md и docs/RELEASE.md.
- Проверь установку/удаление/portable на чистой Windows 10/11 (или опиши ручной чек-лист, если среда недоступна).
- Локальный commit: "feat(system): add blocklists, autostart, updater and installers". Не делай git push.
- В ответе: состав артефактов, результаты проверок, риски SmartScreen/подписи, чек-лист ручного QA.
```

### Этап 5 — стабилизация, производительность, QA

```text
Ты — Senior Rust-разработчик. Продолжаем Actify-rs. Прочитай ARCHITECTURE_AND_PORTING_PLAN.md целиком, особенно §11.5, §12, и весь legacy-код в legacy-electron/ (main.cjs, Program.cs, BrowserCdp.cs, main.jsx).

Задача Этапа 5 — стабилизация и подтверждение метрик:
- Добавь supervisor для всех фоновых задач: poller, resolver, Discord, updater; retry/backoff; восстановление после падения.
- Добавь таймауты на WinRT/UIA/CDP/HTTP; watchdog для зависшего TryGetMediaPropertiesAsync; пересоздание SMTC-менеджера.
- Оптимизируй кэши (metadata, artwork, negative, CDP), TTL и лимиты; убери лишние аллокации в горячем пути.
- Добавь fuzz/property tests для парсеров и URL-нормализации; тесты на кириллицу/эмодзи/длинные заголовки.
- Добавь диагностику --diagnostics: версия, ОС, число сессий, CDP-порты, Discord статус, размеры кэшей, последние ошибки.
- Проведи 8-часовой soak-тест (или ускоренный) на утечки; замерь Private Working Set, CPU, handles, GDI objects.
- Пройди QA-матрицу: 20+ сценариев (плееры, браузеры, IDE, пауза, переключение треков, сеть off, Discord off, смена платформы, blocklist, autostart, update).
- Обнови ARCHITECTURE_AND_PORTING_PLAN.md по фактической реализации и отклонениям.
- Проверь cargo fmt, clippy -D warnings, cargo test, cargo build --release.
- Локальный commit: "chore(hardening): stabilize polling, caching and release qa". Не делай git push.
- В ответе: метрики, найденные и исправленные проблемы, оставшиеся риски.
```

### Дополнительный промпт — релизный аудит и документация

```text
Ты — Release/QA инженер Actify-rs. Прочитай ARCHITECTURE_AND_PORTING_PLAN.md, README.md, README.ru.md, LICENSE, docs/BUILD.md, docs/RELEASE.md и legacy-electron/.github/workflows/release.yml.

Задача — финальный аудит перед публичным релизом:
- Проверь MIT-атрибуцию: LICENSE, README, About, Cargo.toml metadata, установщик.
- Проверь, что legacy-electron/ не попадает в релизный артефакт.
- Проверь подпись/checksum обновлений, HTTPS, лимиты, обработку ошибок.
- Проверь установку/удаление/portable, автозапуск, обновление с предыдущей версии.
- Проверь отсутствие секретов в репозитории и логах.
- Составь чек-лист релиза и шаблон release notes.
- Не делай git push; при необходимости — локальный commit "docs: add release audit checklist".
```

---

## 15. Этап 6 — исправления по фидбеку (29.11.2026)

**Статус: выполнен.** Коммит `feat(ui): polish ui, fix artwork, detection, rpc button and window chrome`.
Работа шла по пяти независимым зонам (UI/вёрстка, окно и хром, иконки, рабочий стол/детект, обложки и RPC);
первая редакция потока рабочего стола была сведена вручную после аудита (см. §15.1).

### 15.1 Что реально было сломано

| Проблема | Причина в коде | Фикс |
|---|---|---|
| История: нет обложек у браузерных видео/музыки | `NowPlayingView::artwork_url` заполнялся только провайдером; YouTube-видео без точного совпадения названия в поиске оставалось без `i.ytimg.com` | `metadata::resolve` для YouTube сначала читает страницу самого ролика (`youtube_id_from_url` → `og:title` + `i.ytimg.com/vi/<id>/hqdefault.jpg`), поиск — только запасной путь |
| Вместо обложки — логотип платформы | UI держал `platform_icon` и обложку в разных свойствах, но при неудачной загрузке показывал пустую плитку `♪`; иконка платформы стоит только в строке источника (`track-icon`), в `large_image` не попадает | `apply_artwork` при ошибке сохраняет последнюю удачную обложку; `clear_artwork` сбрасывает её при смене трека; `large_image` — только публичный HTTPS из резолвера (§6.2) |
| Вместо обычного Actify — кнопка «Actify-rs» | `ACTIFY_BUTTON_URL = ORIGINAL_REPOSITORY`, `buttons_for` жёстко писал `"Actify"` | `ACTIFY_BUTTON_URL = FORK_REPOSITORY`, `ACTIFY_BUTTON_LABEL = "Actify-rs"`, превью в UI использует `share-url` |
| Видео YouTube определялось как музыка («слушает браузер») | `browser_platform_hint` проверял `youtube` до разбора хоста: `youtube.com/watch` с заголовком «… — YouTube Music» уходил в `YouTubeMusic`, а без совпадения названия падал в `Браузер` | `youtube_host_platform`: `music.youtube.com` → музыка, любой другой `youtube.com`/`youtu.be` → видео; проверка идёт до текстовых правил |
| Браузерные сессии вообще не получали URL/вкладки | В `app.rs` поллер SMTC не использовал `browser::host`, `browser_context_for_track` и UIA — мёртвый код; `track.source_url` был `null` | `windows::desktop` опрашивает окна + UIA каждые 900 мс; `apply_browser_context` дополняет SMTC-снимок контекстом и провайдером до резолвера |
| VS Code не определялся | `ide::*` и `prefer_development` не вызывались ни из `app.rs`, ни из `smtc.rs` | `Resolver::adopt_development`: IDE побеждает, если его окно foreground или ничего не играет (кроме паузы), как в legacy `prefer_development` |
| Локаль не переключалась | `Language`-команда сохраняла конфиг, но UI не получал новую локаль | `dispatch` выводит локаль из `Event::ConfigChanged` и полностью перерисовывает строки, настройки, платформы и «Сейчас играет» |
| Прогресс «не двигался» | тикер прибавлял 250 мс к `progress_ms` независимо от снимков, при скрытом окне останавливался, а метка считалась от старого снимка | тикер считает `progress_at(Instant::now())` от `captured_at`; UI трогается только при смене целой секунды; live (`duration == 0` или Twitch/Kick) показывает `LIVE` вместо полосы |
| Кривые иконки платформ | смесь 128 и 256 px, разная оптическая масса, `intellij` подменялся логотипом JetBrains | `scripts/normalize-platform-icons.ps1`: все 31 PNG → 96×96, глиф ≤ 85 %, прозрачный фон, `IconTile` рисует подложку `#232830`; `intellij` = IntelliJ IDEA, удалены `intellij-idea`, `jetbrains-fallback`, `trovo` |
| Нет иконки в панели задач | winit не получал `window_icon`, `AppUserModelID` не выставлялся | `windows::win32`: `SetCurrentProcessExplicitAppUserModelID("peshk0v.ActifyRs")`, `LoadImageW` ресурса 1 + `WM_SETICON`/`SetClassLongPtrW`; `assets/actify.rc` встраивается через `embed-resource` |
| Прямой белый угол у скруглённого окна | `no-frame` + software renderer: winit создаёт непрозрачное окно, фон Slint-окна светлый (`fluent-light`), скругление `Rectangle` не режет окно | `SetWindowRgn(CreateRoundRectRgn(...))` с радиусом 14 px × DPI + `DWMWA_WINDOW_CORNER_PREFERENCE = ROUND`; применяется тем же таймером, что и иконка (HWND появляется только в event loop) |
| При перетаскивании за заголовок появляется классический заголовок Windows | `WindowMoveArea` запускает системный `SC_MOVE`, а winit держит `WS_CAPTION` в стиле даже у окна без декораций — Windows рисует заголовок с кнопками поверх клиентской области | заголовок тянется вручную (`begin-window-drag`/`move-window`/`end-window-drag` + `SetWindowPos`), стиль окна дополнительно нормализуется в `WS_POPUP` без `WS_CAPTION`/`WS_BORDER`/`WS_SYSMENU`/`WS_THICKFRAME` |

### 15.2 Что сознательно не сделано (остаточные риски)

- **CDP не подключён к поллеру.** UIA даёт URL адресной строки и вкладки, но не позицию/длительность
  страницы; скорость чтения `audio/video` и точную позицию YouTube без `--remote-debugging-port`
  взять неоткуда. Позиция после паузы берётся из SMTC (`GetTimelineProperties`), поэтому для
  Chrome-видео прогресс начинается с 0:00 и идёт от `captured_at`.
- **UIA видит только адресную строку окна в фокусе.** Фоновые вкладки Chrome не отдают URL, поэтому
  провайдер браузерных сессий определяется по контексту (окно/вкладки) и только затем уточняется URL.
- **Иконка и скругление зависят от имени класса окна winit** (`"Window Class"`); если оно изменится
  при обновлении winit, в логе будет `win32.icon_failed`.
- **`--diagnostics` читает SMTC без рабочего стола**: в нём `source_url` пуст, а `platform` остаётся
  `browser` / `youtube-video` по AUMID. Полная картина видна в живом окне и в логе `track.browser_platform`.
- Радиус скругления (14 px) продублирован в `ui/app.slint` и `windows::win32::WINDOW_RADIUS` —
  при смене править оба места.

### 15.3 Поток данных после Этапа 6

```
SMTC (350 мс, поток actify-smtc) ──┐
                                   ├─> ядро (actify-core, 100 мс)
Окна + UIA + IDE (900 мс, actify-desktop) ─┘   │
   apply_browser_context: URL/вкладка → провайдер│
   Resolver::adopt_development: IDE → primary   │
                                                 ├─> MetadataWorker (страница → поиск → cross-provider)
                                                 ├─> PresenceManager (Discord IPC)
                                                 └─> dispatch (UI, тикер 250 мс)
```

`DesktopSnapshot` не попадает в Discord напрямую: только через `Track` в `Resolver`, чтобы
дедупликация подписи и лимиты Discord остались одними.

### 15.4 UI-сетка

| Элемент | Значение |
|---|---|
| Окно | 780×478 (контент 774×472), `no-frame`, радиус 14 px |
| Title bar | 46 px, логотип 34 px, кнопки 29×24, padding 7 / 14 |
| Сайдбар | 176 px, padding 19 / 10 / 12, пункт 38 px, gap 5 |
| Контент | padding 25 px, заголовок 25 px, отступ до подсказки 7 px, до контента 23 px |
| Платформы | группа gap 18 px, заголовок 26 px, строка 58 px, иконка 30 px в подложке 8 px |
| Настройки | карточка 58 px, padding 14 px, gap 10 px, заголовок группы 9 + 8 px |
| Превью Discord | две карточки, `DiscordCards` 244 px, арт 72 / 50 px, прогресс 23 px |
| Прогресс | 4 px, 23 px с подписями, live — красная точка + `LIVE` |

### 15.5 Метрики после Этапа 6

| Метрика | Значение |
|---|---|
| Память, окно открыто (Working Set / Private) | 46,6 / 11,5 МБ |
| Память, окно скрыто (после 30 с) | 45,2 / 11,0 МБ |
| CPU в фоне (16 логических ядер, 15–20 с окно) | ≈ 0,9 % одного ядра |
| Потоки / handles | 21–22 / 446–479 (без роста за прогон) |
| Тесты | 328 unit + 5 + 6 + 8 + 2 + 5 интеграционных, 0 падений |
| Иконка exe | ресурс 1, `ExtractAssociatedIcon` = 32×32, пиксели `actify.png` |
| Лог | `win32.icon_applied`, `desktop.started interval_ms=900` |

---

## Приложение A. Карта legacy-файлов
| Файл | Что читать в первую очередь |
|---|---|
| `legacy-electron/electron/main.cjs` | `CONFIG_DEFAULTS`, `DEFAULT_DISCORD_CLIENT_IDS`, `PLATFORM_DEFINITIONS`, `browserPlatformHint`, `resolveTrackInfoUncached`, `handleTrack`, `setPresence`, `checkForUpdates`, `applyUpdate`, `createWindow`, `createTray`, `applyLoginItemSetting` |
| `legacy-electron/electron/preload.cjs` | Весь файл (29 строк) |
| `legacy-electron/media-bridge/Program.cs` | `PlatformFromSource`, `ReadCurrentAsync`, `BrowserContextForTrack`, `PublishedCandidates`, `ParseDevelopmentTitle`, `--self-test` |
| `legacy-electron/media-bridge/BrowserCdp.cs` | Весь файл (195 строк) |
| `legacy-electron/src/main.jsx` | `platformDefaults`, `copy`, компоненты `Artwork`, `PlatformIcon`, `Progress`, `DiscordPreview`, `App` |
| `legacy-electron/src/styles.css` | Палитра, размеры окна, каскад (финальные значения) |
| `legacy-electron/build/installer.nsh` | Кастомная финальная страница, 4 опции, uninstall |
| `legacy-electron/scripts/test-platforms.cjs` | Все кейсы и антирегрессионные маркеры |
| `legacy-electron/.github/workflows/release.yml` | CI/CD и артефакты |

## Приложение B. Константы и тайминги

| Константа | Значение |
|---|---|
| Интервал опроса SMTC | 350 мс |
| Grace при `null` | 30 000 мс |
| Автоочистка паузы | 60 000 мс |
| Детект перемотки | drift > 1500 мс |
| Debounce параллельной публикации | 120 мс |
| Retry presence | 350 / 900 / 1800 / 3500 / 6000 мс |
| Переподключение Discord | 5 000 мс |
| Таймаут классификации браузера | 1 400 мс |
| Кэш метаданных | 5 мин (успех), 1.5 с (пусто) |
| Кэш artwork | 15 мин (успех), 30 с (провал) |
| Кэш Bing | 6 ч |
| HTTP timeout CDP | 350 мс |
| Кэш портов CDP | 10 с |
| Кэш контекстов CDP | 600 мс |
| WebSocket timeout CDP | 450 мс |
| Порты CDP | 9222–9240 |
| Лимит CDP-целей | 24 |
| Лог | 8 МБ, оставлять 75% |
| Temp | 512 МБ, 24 ч |
| Лимит обновления | 512 МБ |
| Лимит Discord URL | 512 символов |
| Максимум кнопок | 2 |
| Таймаут чтения SMTC thumbnail | 3 000 мс |
| Шаг супервизора SMTC | 250 мс |
| Backoff пересоздания SMTC | 2 000 → 30 000 мс |
| Бюджет обхода UIA | 120 мс |
| Лимит кэша метаданных | 256 записей |
| Лимит кэша обложек | 512 записей |
| Локальные thumbnails | 64 файла, SHA-256, 8 МБ на файл |
| Окно приложения | 780×478 (контент 774×472 + рамка) |


## Приложение C. Чек-лист паритета

- [x] Все 31 платформа определяются (`tests/platforms.rs`).
- [x] URL важнее заголовка (Kick/Twitch, Yandex/Kinopoisk).
- [ ] SMTC title/artist/album/position/duration/paused — покрыто unit-тестами, живой сессией не проверялось.
- [x] Обложка: SMTC, Yandex, Apple, YouTube, SoundCloud, video pages (`tests/parsers.rs`, `artwork`).
- [x] Listen/Watch ссылки и `safeActivityUrl`.
- [x] Discord type 0/2/3, details/state/assets/buttons/timestamps, instance=false (`presence::payload`).
- [x] Пауза: скрытие по умолчанию, опция показа.
- [x] IDE: VS Code и 11 JetBrains (`ide_tracks_cover_all_twelve_processes`).
- [x] Браузер: Chrome/Edge/Firefox/Opera/Brave/Vivaldi/Yandex.
- [ ] CDP: порты, таймауты, скоринг — живой браузер не проверялся.
- [x] Трей, закрытие в трей, автозапуск, `--hidden` (smoke: 0 видимых окон).
- [x] Конфиг, миграция, blocklists, hidden activities.
- [ ] Обновления stable/beta, установщик, portable, uninstall — проверено только `--diagnostics`.
- [x] About: peshk0v / goshkow / MIT.
- [x] RAM ≤ 50 МБ в фоне (30,7 МБ), ≤ 60 МБ с окном.
- [x] Нет Electron/Node/.NET/WebView2 в релизе.
- [x] `cargo fmt`, `clippy -D warnings`, `cargo test`, `cargo build --release` зелёные.

