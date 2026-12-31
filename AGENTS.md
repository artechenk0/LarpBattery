# Работа с BatteryShow

BatteryShow показывает заряд периферии на панели задач Windows 11 x64. Выбери строку по задаче. Проверяй поведение по исходникам текущей ветки, статус по [ROADMAP](ROADMAP.md). Команды выполняй из корня.

| Задача | С чего начать | Что запустить |
| --- | --- | --- |
| Функция или рефакторинг | [Порядок работы](docs/workflows/changes.md), [границы пакетов](docs/architecture/overview.md), [правила Rust](CONTRIBUTING.md#стандарт-rust-кода) | [Проверки затронутых компонентов](docs/workflows/changes.md#проверки-кода) |
| Ядро | [Требования](docs/specifications/product.md), [batteryshow-core](crates/batteryshow-core/src/) | `cargo test -p batteryshow-core --locked` |
| Ошибка | [Воспроизведение и регрессия](docs/workflows/changes.md#исправление-ошибки) | Регрессионный тест до и после правки, затем проверки компонента |
| React или Tauri | [Спецификация UI](docs/specifications/interface.md), [интерфейс](docs/workflows/changes.md#интерфейс) | [demo-driver, TypeScript и Playwright](docs/development/testing.md#react-и-playwright), для Tauri также проверка Windows |
| Win32, профиль или служба | [Потоки и ресурсы](docs/architecture/overview.md#потоки-и-ресурсы) | `.\build.ps1 check` и [сценарии Windows](docs/development/testing.md#приёмка-на-windows-11) |
| Новое устройство | [Контракт](docs/architecture/sources.md), [новая модель](docs/workflows/hardware.md#новая-модель) | `cargo test --workspace --locked --no-default-features` и тесты адаптера |
| Диагностика | [Bluetooth и USB](docs/workflows/hardware.md#диагностика), [замеры](docs/diagnostics/devices.md) | Выбери команду для конкретного подключения |
| Документация | [Проверка ссылок и текста](docs/workflows/changes.md#документация) | `node scripts/check-docs.mjs` и `git diff --check` |
| Выпуск | [Сборка](docs/development/build.md), [процедура выпуска](docs/workflows/release.md) | `node scripts/release/version.mjs --check`, `.\build.ps1 release` и приёмка |

Ядро не зависит от Windows и UI. Системные вызовы остаются в `batteryshow-windows`. React получает готовое представление через Tauri. Не переноси в него правила устройств. В демо исключи доступ к оборудованию и обычному профилю. Для G435 отличай [явный Refresh от фонового опроса](docs/specifications/product.md#опрос-g435-lightspeed).

Следуй [правилам обновления документов и оформления PR](CONTRIBUTING.md). В ответе укажи изменения, выполненные команды и результаты. Отдельно перечисли, что требует Windows 11 или оборудования. В журнал вноси только наблюдения.
