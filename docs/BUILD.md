# Сборка Actify-rs

Документ описывает локальную сборку приложения, упаковку portable-архива и
NSIS-установщика. Автоматический релиз описан в [`RELEASE.md`](RELEASE.md).

## Требования

| Компонент | Версия | Зачем |
|---|---|---|
| Windows | 10/11 x64 | целевая платформа |
| Rust | 1.95+ (проект собран на 1.100) | `Cargo.toml` → `rust-version` |
| NSIS | 3.x (`makensis`) | только для `Setup.exe` |
| PowerShell | 5.1+ | скрипты упаковки |

Rust ставится через [rustup](https://rustup.rs/). NSIS — `winget install NSIS.NSIS`,
`choco install nsis` или установщик с nsis.sourceforge.io; `makensis.exe` должен быть в
`%ProgramFiles(x86)%\NSIS\` или в `PATH`.

Если локальная политика PowerShell запрещает скрипты, запускайте их так:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package-portable.ps1 -Version 0.1.0
```

В GitHub Actions политика не мешает: шаги выполняются в `pwsh`.

## Проверки перед сборкой

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
cargo build --release --bins
```

`--bins` важен: релиз состоит из двух процессов.

| Файл | Назначение |
|---|---|
| `target\release\actify-rs.exe` | основное приложение (GUI + трей) |
| `target\release\actify-updater.exe` | helper обновления: ждёт PID, заменяет файлы, перезапускает |

Helper обязателен рядом с основным exe. В dev-запуске (`cargo run`) его может не
быть: обновление вернёт ошибку `HelperMissing`, само приложение продолжит работу.

## Portable ZIP

```powershell
cargo build --release --bins
.\scripts\package-portable.ps1 -Version 0.1.0
```

Результат: `dist\Actify-rs-0.1.0-win-x64-portable.zip` с файлами:

```
actify-rs.exe
actify-updater.exe
LICENSE
README.md
```

Пользователь распаковывает архив в любую папку и запускает `actify-rs.exe`.
Приложение определяет portable-режим по отсутствию `uninstall.exe` и ключа
`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Actify-rs`; обновление
заменяет сам exe, не запуская установщик.

## NSIS-установщик

```powershell
.\scripts\build-installer.ps1 -Version 0.1.0
```

Результат: `dist\Actify-rs-0.1.0-x64-Setup.exe`. Скрипт сам находит `makensis` и
передаёт в `installer\actify-rs.nsi` версию, четыре числа для ресурса версии,
каталог бинарников и путь вывода.

Свойства установщика:

- per-user, без прав администратора: `RequestExecutionLevel user`;
- каталог по умолчанию `%LOCALAPPDATA%\Programs\Actify-rs`;
- 4 опции на финальной странице: запуск, автозапуск (в трее), ярлык на рабочем
  столе, ярлык в меню «Пуск»;
- локали ru/en (MUI2);
- автозапуск пишется самим приложением: `actify-rs.exe --enable-autostart`
  выставляет `HKCU\...\Run\Actify-rs` = `"<exe>" --hidden` и сохраняет
  `launchAtStartup`/`launchInTrayAtStartup` в конфиг;
- удаление убирает ярлыки, свою Run-запись и legacy-записи Electron;
- конфиг `%APPDATA%\Actify-rs` удаляется только после подтверждения
  (`MB_YESNO`, по умолчанию «Нет»).

## SHA-256

```powershell
.\scripts\checksums.ps1
```

Пишет `dist\checksums.txt` в формате `sha256sum`:

```
<hex>  Actify-rs-0.1.0-x64-Setup.exe
<hex>  Actify-rs-0.1.0-win-x64-portable.zip
```

Проверка вручную:

```powershell
Get-FileHash .\dist\Actify-rs-0.1.0-x64-Setup.exe -Algorithm SHA256
```

## Подпись (опционально)

Сертификат передаётся в окружении, как в GitHub Actions:

```powershell
$env:WINDOWS_CERTIFICATE = [Convert]::ToBase64String([IO.File]::ReadAllBytes('cert.pfx'))
$env:WINDOWS_CERTIFICATE_PASSWORD = '...'
.\scripts\sign-windows.ps1 -Files @(
  'target\release\actify-rs.exe',
  'target\release\actify-updater.exe'
)
# после упаковки
.\scripts\sign-windows.ps1 -Files @('dist\Actify-rs-0.1.0-x64-Setup.exe')
```

Подписывать нужно до расчёта checksums: подпись меняет байты exe. Portable ZIP
собирается уже из подписанных бинарников.

## Ресурсы

- Шрифты и разметка Slint компилируются в бинарник (`build.rs`,
  `EmbedResourcesKind::EmbedFiles`).
- PNG-иконки платформ генерируются build-скриптом в
  `OUT_DIR/platform_icons.rs` и встраиваются через `include_bytes!`, поэтому
  установленное приложение не зависит от каталога `assets`.
- `assets/actify.ico` используется установщиком; `assets/actify.png` — треем и
  заголовком окна.

## Частые проблемы

| Симптом | Причина / решение |
|---|---|
| `makensis not found` | установить NSIS 3.x или добавить в `PATH` |
| установщик показывает «Setup is already running» | остался процесс `ActifyRsSetup`; закрыть и повторить |
| обновление пишет `HelperMissing` | собрано без `--bins` или helper не попал в архив |
| после установки нет иконок платформ | сборка шла из неполного `assets/platform-icons`; пересобрать |
| NSIS ругается на кодировку | `installer/actify-rs.nsi` должен быть UTF-8 **с BOM** |
