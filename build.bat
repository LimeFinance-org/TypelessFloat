@echo off
setlocal
cd /d "%~dp0"

set "CARGO_CMD=cargo"
rustup toolchain list 2>nul | findstr /i "stable-x86_64-pc-windows-gnu" >nul
if not errorlevel 1 (
  set "CARGO_CMD=cargo +stable-x86_64-pc-windows-gnu"
)

echo Building TypelessFloat (Rust release)...
%CARGO_CMD% build --release
if errorlevel 1 (
  echo Build failed.
  exit /b 1
)

copy /y "%~dp0target\release\TypelessFloat.exe" "%~dp0TypelessFloat.exe" >nul
if errorlevel 1 (
  echo Failed to copy output binary.
  exit /b 1
)

echo Built: %~dp0TypelessFloat.exe
