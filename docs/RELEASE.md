# Ручной релиз Actify-rs

Релиз полностью ручной: workflow `.github/workflows/release.yml` запускается
только через `workflow_dispatch`. Тег, версия в `Cargo.toml` и имена артефактов
берутся из одного введённого значения, поэтому они не расходятся.

## Как выпустить релиз

1. Открыть <https://github.com/peshk0v/Actify-rs/actions>.
2. Выбрать workflow **Release (manual)**.
3. Нажать **Run workflow**, выбрать ветку (обычно `master`).
4. В поле **Version without the leading v** ввести версию:
   - стабильная — `0.1.0`, `0.2.0`;
   - beta — `0.2.0-beta.1` (такой релиз автоматически станет prerelease).
5. При необходимости включить **Mark the GitHub Release as a pre-release**
   (для beta это произойдёт и без галочки).
6. Нажать **Run workflow** и дождаться окончания job.
7. Проверить <https://github.com/peshk0v/Actify-rs/releases>: релиз `v<version>`
   должен содержать три ассета.

Никакой пуш тега не нужен: `softprops/action-gh-release` создаёт тег
`v<version>` на коммите, с которого запущен workflow.

## Что делает workflow

| Шаг | Действие |
|---|---|
| Validate version | проверяет semver, подставляет версию в `[package] Cargo.toml`, сверяет через `cargo metadata` |
| fmt / clippy / test | `cargo fmt --check`, `clippy -D warnings`, `cargo test --all` |
| build | `cargo build --release --bins` → `actify-rs.exe`, `actify-updater.exe` |
| sign (optional) | подписывает бинарники, если заданы secrets (см. ниже) |
| NSIS | устанавливает/находит `makensis`, собирает per-user `Setup.exe` |
| portable | `scripts/package-portable.ps1` → ZIP с exe, helper, LICENSE, README |
| checksums | `scripts/checksums.ps1` → `checksums.txt` (SHA-256) |
| notes | `scripts/release-notes.ps1` → секция `CHANGELOG.md` или fallback |
| Release | создаёт тег `v<version>`, публикует ассеты; `prerelease` = input или наличие `-` в версии |

Важно: версия **не читается автоматически** из `Cargo.toml`. Workflow меняет её
на введённую до сборки. Если в `Cargo.toml` была другая версия, это не ошибка —
она будет перезаписана только в рабочей копии runner, без коммита.

## Состав релиза

```
v0.2.0
├── Actify-rs-0.2.0-x64-Setup.exe
├── Actify-rs-0.2.0-win-x64-portable.zip
└── checksums.txt
```

- `Setup.exe` — per-user NSIS: 4 опции, ru/en, uninstall с подтверждением
  удаления конфига.
- `portable.zip` — `actify-rs.exe`, `actify-updater.exe`, `LICENSE`, `README.md`.
- `checksums.txt` — SHA-256 обоих архивов; приложение требует его при обновлении.

## После релиза

```powershell
# скачать ассеты и проверить
Get-FileHash .\Actify-rs-0.2.0-x64-Setup.exe -Algorithm SHA256
Get-Content .\checksums.txt
```

Checksums должны совпасть. `Get-AuthenticodeSignature` покажет `Status`:
`Valid` — подпись есть, `NotSigned` — ожидаемо без сертификата.

## Beta и стабильный канал

- Пользователь с `includeBetaUpdates=false` видит только релизы без
  prerelease-суффикса.
- Пользователь с beta-каналом видит и `-beta.N`, и стабильные; выбирается
  старшая semver-версия.
- Откат канала (beta → stable) выполняется установкой стабильного Setup.exe
  поверх: конфиг сохраняется, `launchAtStartup` не сбрасывается.
- Обновление выполняется только «вперёд» по semver; понижение версии через
  updater не поддерживается.

## Подпись и SmartScreen

Без подписи Windows покажет SmartScreen «Windows protected your PC» на первом
запуске Setup.exe и, возможно, предупреждение для `actify-rs.exe`. Это ожидаемо
для нового неподписанного издателя; репутация накапливается по хешу файла.

Что снижает риск:

- подпись EV/OV-сертификатом через secrets `WINDOWS_CERTIFICATE` (base64 `.pfx`)
  и `WINDOWS_CERTIFICATE_PASSWORD`; workflow подпишет exe, helper и Setup.exe;
- timestamp (`/tr http://timestamp.digicert.com`), чтобы подпись жила после
  истечения сертификата;
- публикация checksums и неизменяемых ассетов;
- отсутствие самоподписанных сертификатов в релизе.

Что **не** решает проблему: переименование файла, «сборка из исходников» в
описании, повторная загрузка того же файла. SmartScreen смотрит на подпись и
репутацию, а не на текст релиза.

## Обновление на стороне приложения

1. «Проверить обновления» → GitHub API
   `repos/<updateRepository>/releases?per_page=20`.
2. Фильтр draft/prerelease, выбор старшей semver-версии.
3. Выбор ассета: `*-Setup.exe` для установленной версии, `*portable.zip` для
   portable.
4. Скачивание `checksums.txt`, проверка SHA-256, затем скачивание ассета
   (лимит 512 МБ, только `https://github.com` и `*.githubusercontent.com`).
5. Запуск `actify-updater.exe`: он ждёт завершения PID, проверяет SHA-256 ещё
   раз, запускает Setup.exe `/S /D=<каталог>` или распаковывает ZIP с защитой от
   path traversal, перезапускает приложение и удаляет `%TEMP%\Actify-update-*`.

Release notes отображаются как текст и **никогда не исполняются**.

## Откат релиза

- Снять релиз с публикации: Releases → Edit → снять «Set as the latest release»
  или удалить релиз; тег `v<version>` удалять только если на него нет ссылок.
- Выпустить исправление с бо́льшей версией — предпочтительный путь, потому что
  updater не понижает версию.
- Перезапуск workflow с той же версией обновит существующий релиз (тег уже
  существует); для нового содержимого нужна новая версия.

## Чек-лист ручного QA

Установка (чистая Windows 10/11, обычный пользователь):

- [ ] Setup.exe запускается без UAC и ставится в `%LOCALAPPDATA%\Programs\Actify-rs`.
- [ ] На финальной странице 4 опции, язык переключается ru/en.
- [ ] «Запустить» открывает приложение; повторный запуск показывает окно первого экземпляра.
- [ ] «Автозапуск» создаёт `HKCU\...\Run\Actify-rs` = `"<exe>" --hidden`; после входа в Windows окно не появляется, приложение в трее.
- [ ] Ярлыки рабочего стола и меню «Пуск» создаются/не создаются по галочкам.
- [ ] `uninstall.exe` удаляет ярлыки, Run-запись и legacy `Run\Actify`; конфиг остаётся при «Нет» и удаляется при «Да».

Portable:

- [ ] ZIP распаковывается в папку с пробелами/кириллицей, приложение запускается.
- [ ] Иконки платформ и трей отображаются (ресурсы встроены).
- [ ] Автозапуск указывает на portable exe, а не на временную копию.
- [ ] Обновление заменяет portable exe и не создаёт запись в uninstall-реестре.

Функциональность:

- [ ] Blocklist: добавить `example.com` — активность с `www.example.com` и `sub.example.com` не публикуется; `notexample.com` публикуется.
- [ ] «Скрыть этот трек» исчезает из Discord и сохраняется после перезапуска.
- [ ] Обновление stable → beta и beta → stable (установкой Setup).
- [ ] Проверка обновлений при отсутствии сети показывает ошибку, приложение не падает.
- [ ] Подмена checksums приводит к отказу установки (`ChecksumMismatch` в `updater.log`).
- [ ] Release notes с командами в тексте не выполняются.

Артефакты:

- [ ] В Release три ассета, имена совпадают с `checksums.txt`.
- [ ] `checksums.txt` совпадает с `Get-FileHash`.
- [ ] В установленной папке есть `actify-updater.exe`; в архиве — `LICENSE` и `README.md`.
- [ ] `LICENSE` содержит goshkow, peshk0v и MIT.
