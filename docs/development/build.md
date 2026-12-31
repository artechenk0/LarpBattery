# Сборка на Windows 11 x64

Установите rustup и Visual Studio Build Tools с MSVC x64 и Windows SDK. Для запуска Full нужен Microsoft Edge WebView2 Runtime. В Git-репозитории потребуется Node.js 24 или 26 с npm. PowerShell 5.1 или 7 открывайте в корне проекта.

## Первая сборка из Git

```powershell
.\build.ps1 dev
.\target\debug\BatteryShow.exe --demo
```

Скрипт выбирает Rust из `rust-toolchain.toml`, собирает интерфейс через Vite и завершает работу после компиляции EXE. После правок запустите сборку снова.

| Команда | Результат |
|---|---|
| `.\build.ps1 dev` | Собранный интерфейс и отладочный `target/debug/BatteryShow.exe`. При первом запуске устанавливает зависимости npm. После изменения lock-файла выполните `npm ci --prefix frontend` |
| `.\build.ps1 test` | Сборка интерфейса, Playwright и тесты Rust для Shell и Full |
| `.\build.ps1 check` | Всё из test, проверка форматирования и Clippy |
| `.\build.ps1 release` | Всё из check, сборка Full, проверка типа PE и импортов DLL. EXE и SHA-256 находятся в `target/portable` |
| `.\build.ps1 clean` | Удаляет сборки Cargo в target и интерфейс frontend/dist |

При запуске через `Build.cmd` скрипт проверяет Full и собирает `battery-probe` без Playwright. Для тестов через `.\build.ps1 test` скрипт устанавливает Chromium через Playwright. Чтобы использовать установленный браузер, задайте путь к EXE через `BATTERYSHOW_BROWSER`. Для диагностического EXE Shell выполните `.\scripts\build.ps1 -Build Shell`.

## Сборка из архива

Для специального ZIP с `SOURCE_ID.txt` и готовым `frontend/dist` Node.js не нужен. Обычный архив GitHub требует тех же инструментов, что и Git-репозиторий.

Распакуйте архив целиком и запустите `Build.cmd` или выполните из корня проекта в PowerShell

```powershell
.\scripts\build.ps1
```

Скрипт выбирает версию Rust из `rust-toolchain.toml`, запускает проверки и копирует результат в `target\portable\BatteryShow.exe`. При сборке из репозитория он выполняет `npm ci` и `npm run build`. При наличии `SOURCE_ID.txt` использует собранный интерфейс из архива. Для правок интерфейса в распакованном архиве сначала повторите `npm ci` и `npm run build` в `frontend`.

Команда `.\scripts\build.ps1 -Build Both` дополнительно проверяет нативную оболочку без WebView. Она находится в `target\diagnostics\shell` и служит для диагностики. В `target\debug` собирается консольный `battery-probe.exe`. Не запускайте программу диагностики при работающем основном экземпляре.

## Отдельная проверка Full

После сборки `frontend/dist` запустите из корня

```powershell
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p batteryshow-windows --bin BatteryShow --release --locked
```
