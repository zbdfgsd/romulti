# RoMulti — Rust core

Rust-версия ядра мульти-лаунчера (UI: Slint). C#-версия (RoMulti.zip) остаётся полной —
сюда портировано ядро: аккаунты, куки, мультизапуск, группы, плейтайм, темы,
звуковые пакеты, выбор клиента, обход DPI (GoodbyeDPI), трекинг в Discord.

## Данные — общие с C#-версией

`%APPDATA%\RoMulti\accounts.json` и `settings.json` читаются обеими сборками:
аккаунты, куки (DPAPI CurrentUser) и пути подхватятся автоматически.
Обратно в C#-версию можно вернуться в любой момент.

## Что внутри

- Мьютекс `ROBLOX_singletonMutex` + `ROBLOX_singletonEvent` держатся всё время работы.
- Перед каждым запуском из запущенных клиентов закрываются хендлы `ROBLOX_singleton*` (NtQuerySystemInformation deep-scan).
- Запуск напрямую: `RobloxPlayerBeta.exe <roblox-player uri>`, без лаунчера.
- Auth-тикет: `auth.roblox.com/v1/authentication-ticket` с CSRF-хэндшейком (до 3 ротаций токена).
- Клиент: приоритет пользовательского пути → Bloxstrap → Fishstrap → Voidstrap → Froststrap → Roblox.
- HTTP — WinINet (системный TLS/прокси), аватарки — через thumbnails + зеркало (не нужен доступ к rbxcdn).
- Кастомный фреймлесс-заголовок: переиспользуемый компонент `WindowControls`
  (минимум/максимум/закрыть) прижат к правому верхнему углу без отступов,
  одинаковые хит-зоны и ховеры в главном окне и во всех диалогах;
  перетаскивание за заголовок — нативное (HWND через raw-window-handle).
- Звуки интерфейса — синтез на месте (WAV в памяти): чистый синус + тихая 2-я гармоника,
  двухполюсный lowpass, плавные атака/затухание, нормализация по пику с лимитером.
  Четыре набора: SILK / CRISP / DEEP / AIRY — все мягкие, различаются высотой и характером.

## Сборка

Нужен Rust (rustup.rs). Visual Studio НЕ нужен — цель `x86_64-pc-windows-gnu` идёт с собственным линкером.

```
build.bat
```

Или вручную: `rustup target add x86_64-pc-windows-gnu`, затем `cargo build --release` —
exe появится в `target\x86_64-pc-windows-gnu\release\RoMulti.exe` (цель закреплена в `.cargo/config.toml`).

## Не портировано (пока в C#-версии)

Добавление аккаунта через встроенный браузер, RunAs, приоритеты процессов.
