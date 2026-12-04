# Builds the release exe. The GNU Rust toolchain needs a MinGW assembler/dlltool on PATH;
# MSYS2's mingw64 provides one. (With the MSVC toolchain + VS Build Tools you don't need this.)
$ErrorActionPreference = "Stop"
$mingw = "C:\msys64\mingw64\bin"
if ((rustc -vV | Select-String "host: .*gnu") -and (Test-Path $mingw)) { $env:PATH = "$mingw;$env:PATH" }
cargo build --release -p spot-rust
Write-Host "`nBuilt: $((cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory)\release\spot-rust.exe"
