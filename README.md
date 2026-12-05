# romulti

RoMulti — мульти-лаунчер Roblox (Rust + Slint UI, есть полная C#-версия).

Актуальные исходники — в [`RoMultiRs/`](RoMultiRs/), готовая сборка —
[`RoMulti-v1.1-fixed.zip`](RoMulti-v1.1-fixed.zip) (исходники + собранный `RoMulti.exe`).

Кратко о исправлениях: восстановлен и переписан `src/sound.rs` (мягкие UI-звуки:
синус + тихая 2-я гармоника, lowpass, плавные атака/затухание, нормализация с
лимитером), исправлена регрессия CSRF-хэндшейка auth-билета, устранены гонки на
`Rc<RefCell>` из фоновых потоков, безопасное воспроизведение WAV (`'static` буферы
вместо висячего указателя в `SND_ASYNC`), атомарное сохранение JSON, сохранение
повреждённых JSON рядом (`*.json.corrupt`), HTTP 0 больше не маскирует сбои,
корректная распаковка 64-битных файлов GoodbyeDPI. Полный список — в
[`RoMultiRs/BUILD_INSTRUCTIONS.txt`](RoMultiRs/BUILD_INSTRUCTIONS.txt).

Сборка: `rustup target add x86_64-pc-windows-gnu`, затем `cargo build --release`
в каталоге `RoMultiRs` (или просто `build.bat`). Visual Studio не нужен.
