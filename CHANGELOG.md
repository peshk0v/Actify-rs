# Changelog

Все заметные изменения Actify-rs. Формат основан на
[Keep a Changelog](https://keepachangelog.com/ru/1.1.0/), версии — semver.
Релизные заметки берут секцию `## [<version>]` (см. `scripts/release-notes.ps1`).

## [Unreleased]

## [0.1.0] - 2026-11-29

### Добавлено

- Нативный интерфейс Slint: «Сейчас играет», «Платформы», «Настройки»,
  «О программе»; локализация RU/EN, трей и запуск в фоне.
- Определение 31 платформы: музыка, видео, стримы и 12 IDE.
- Discord Rich Presence: несколько клиентов, повторные попытки, дедупликация.
- Блоклисты доменов и скрытые активности: нормализация, матчинг поддоменов,
  применение до публикации.
- Автозапуск через `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
  (`Actify-rs` с `--hidden`), миграция и удаление legacy-записей Electron.
- Обновления через GitHub Releases: stable/beta, semver, проверка SHA-256,
  helper `actify-updater.exe` с ожиданием PID и очисткой temp.
- NSIS-установщик per-user с четырьмя опциями и локалями ru/en.
- Portable ZIP: `actify-rs.exe`, `actify-updater.exe`, `LICENSE`, `README.md`.
- Ручной GitHub Actions workflow: версия вводится при запуске, сборка и
  публикация Release с ассетами и checksums.

### Исправлено

- Иконки платформ встроены в бинарник: portable/установленная сборка не зависит
  от каталога `assets`.
- Legacy-конфиг с `updateRepository = goshkow/Actify` мигрирует на форк
  `peshk0v/Actify-rs`, чтобы не обновляться чужой сборкой.
- `hiddenActivities` дедуплицируются и проверяются при загрузке конфига.
- Блокировка домена работает и когда мост не заполнил `site`, но есть `sourceUrl`.
