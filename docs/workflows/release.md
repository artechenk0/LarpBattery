# Сборка и выпуск

Для проверки EXE без смены версии выполните `.\build.ps1 release` из корня на Windows. [Подготовка среды и варианты сборки](../development/build.md). Скрипт [verify-exe.ps1](../../scripts/release/verify-exe.ps1) проверяет формат и импорты через dumpbin. Запуск демо с WebView2 входит в проверку CI.

## Новая версия

Сверьте [манифест приложения](../../crates/batteryshow-windows/Cargo.toml) и lock-файлы командой `node scripts/release/version.mjs --check`. Проверьте номер в [README](../../README.md) и ограничения в [дорожной карте](../../ROADMAP.md). Следующий номер ниже приведён для примера.

Из чистой ветки main выполните, например, `.\release.ps1 0.1.2`. Скрипт проверяет, что версия новее текущей в Cargo.toml пакета batteryshow-windows, синхронизирует конфигурацию Tauri, npm и оба lock-файла, запускает release и создаёт локальный коммит и аннотированный тег. При ошибке сборки изменения версии остаются для проверки. Перед коммитом настройте имя и почту Git. Скрипт ничего не отправляет.

Пройдите [приёмку](../development/testing.md#приёмка-на-windows-11) на полученном EXE. Сверьте `git show --stat HEAD` и `node scripts/release/version.mjs --check v0.1.2`. Не отправляйте тег при ошибках.

После приёмки команда `git push --atomic origin main refs/tags/v0.1.2` отправит ветку и тег. Отправка тега запускает автоматическую публикацию. Ограничьте создание тегов выпуска в настройках GitHub доверенными участниками.

## GitHub Actions

[Сценарий CI](../../.github/workflows/check.yml) запускается для pull request, при отправке в main и вручную через Actions. Ручной запуск позволяет собрать Shell дополнительно. Linux проверяет Rust, аудит зависимостей и интерфейс. Windows получает проверенный frontend/dist, проверяет обе конфигурации, собирает Full и проверяет запуск окна WebView2 в режиме --demo. Артефакт Windows называется `BatteryShow-<SHA коммита>`. В обычных проверках кешируются скачанные зависимости. При сборке тега кеши отключены.

Только отправка тега вида `vX.Y.Z`, совпадающего с версией приложения, запускает публикацию после успешных проверок. Задание release проверяет SHA-256 и создаёт GitHub Release с EXE, контрольной суммой и описанием изменений.

Убедитесь, что в [Releases](https://github.com/artechenk0/LarpBattery/releases) доступны оба файла. Сверьте скачанный EXE с опубликованной суммой по [инструкции](../user/getting-started.md). Обновите ссылку в README и статус в ROADMAP по факту публикации.

## Исходный ZIP для переноса

На Linux с Python 3.9+ выполните

```sh
npm ci --prefix frontend
python3 scripts/release/package-source.py
```

[Скрипт](../../scripts/release/package-source.py) пересобирает интерфейс и создаёт архив в `target/transfer`. Проверьте наличие `SOURCE_ID.txt`, `docs/development/build.md` и `frontend/dist`. Для проверки архива распакуйте его в пустую папку на Windows и запустите `Build.cmd`. В GitHub Release этот ZIP автоматически не попадает.
