# RoMulti — Rust core

Rust-версия ядра мульти-лаунчера (UI: Slint). C#-версия (RoMulti.zip) остаётся полной —
сюда портировано ядро: аккаунты, куки, мультизапуск, темы, выбор клиента.

## Данные — общие с C#-версией

`%APPDATA%\RoMulti\accounts.json` и `settings.json` читаются обеими сборками:
аккаунты, куки (DPAPI CurrentUser) и пути подхватятся автоматически.
Обратно в C#-версию можно вернуться в любой момент.

## Что внутри

- Мьютекс `ROBLOX_singletonMutex` + `ROBLOX_singletonEvent` держатся всё время работы.
- Перед каждым запуском из запущенных клиентов закрываются хендлы `ROBLOX_singleton*` (NtQuerySystemInformation deep-scan).
- Запуск напрямую: `RobloxPlayerBeta.exe <roblox-player uri>`, без лаунчера.
- Auth-тикет: `auth.roblox.com/v1/authentication-ticket` с CSRF-ретраем.
- Клиент: приоритет Bloxstrap → Fishstrap → Voidstrap → Froststrap → Roblox, можно указать свой путь.
- HTTP — WinINet (системный TLS/прокси), аватарки — через thumbnails + зеркало (не нужен доступ к rbxcdn).

## Сборка

Нужен Rust (rustup.rs). Visual Studio НЕ нужен — цель `x86_64-pc-windows-gnu` идёт с собственным линкером.

```
build.bat
```

Или вручную: `cargo build --release` — exe появится в `target\release\RoMulti.exe`.

## Не портировано (пока в C#-версии)

Группы, плейтайм, звуковые пакеты, обход DPI (GoodbyeDPI), добавление аккаунта через встроенный браузер,
RunAs, приоритеты процессов, трекинг.
