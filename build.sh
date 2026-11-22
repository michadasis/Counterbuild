#!/usr/bin/env sh
# Cross-compiles Counterbuild.exe for 64-bit Windows from Linux or macOS.
# Needs the Windows target and a MinGW linker:
#   rustup target add x86_64-pc-windows-gnu
#   sudo apt install mingw-w64        (or: brew install mingw-w64)
set -e
cd "$(dirname "$0")"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER:-x86_64-w64-mingw32-gcc}"
cargo build --release --target x86_64-pc-windows-gnu
cp target/x86_64-pc-windows-gnu/release/counterbuild.exe Counterbuild.exe
echo "Built Counterbuild.exe"
