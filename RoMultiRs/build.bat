@echo off
setlocal
cd /d "%~dp0"
title RoMulti (rust) - build
where cargo >nul 2>nul
if errorlevel 1 (
  echo [RoMulti] Rust toolchain not found.
  echo Install rustup from https://rustup.rs and run this again.
  echo Or just use the prebuilt RoMulti.exe shipped next to this file.
  pause
  exit /b 1
)
echo [RoMulti] target: x86_64-pc-windows-gnu (no Visual Studio needed)
rustup target add x86_64-pc-windows-gnu
if errorlevel 1 ( pause & exit /b 1 )
cargo build --release
if errorlevel 1 (
  echo.
  echo [RoMulti] BUILD FAILED - copy the error text above and send it over.
  pause
  exit /b 1
)
copy /y "target\x86_64-pc-windows-gnu\release\RoMulti.exe" "RoMulti.exe" >nul
echo.
echo [RoMulti] Done! RoMulti.exe is ready.
pause
