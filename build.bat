@echo off
rem Builds Counterbuild.exe on Windows. Needs Rust from https://rustup.rs
cargo build --release || exit /b 1
copy /y target\release\counterbuild.exe Counterbuild.exe >nul
echo Built Counterbuild.exe
