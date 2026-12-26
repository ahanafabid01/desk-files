@echo off
rem Tests and builds DeskFiles.exe and its installer, DeskFilesSetup.exe. Needs Rust and Inno Setup 7;
rem looks in F:\Rust and F:\InnoSetup first, then wherever they are installed.
setlocal
cd /d "%~dp0"
if exist F:\Rust\cargo\bin\cargo.exe set RUSTUP_HOME=F:\Rust\rustup
if exist F:\Rust\cargo\bin\cargo.exe set CARGO_HOME=F:\Rust\cargo
if exist F:\Rust\cargo\bin\cargo.exe set "PATH=F:\Rust\cargo\bin;%PATH%"
for /f "tokens=2 delims== " %%v in ('findstr /b version Cargo.toml') do set VERSION=%%~v
cargo test --quiet || exit /b 1
cargo build --release --quiet || exit /b 1
if not exist target\stamp.exe rustc --edition 2021 -O -o target\stamp.exe tools\stamp.rs || exit /b 1
copy /y target\release\DeskFiles.exe target\DeskFiles.exe >nul || exit /b 1
target\stamp.exe target\DeskFiles.exe tools\app.manifest tools\app.ico %VERSION% || exit /b 1
rem A running exe can be renamed but not overwritten.
move /y target\DeskFiles.exe DeskFiles.exe >nul 2>nul && goto done
move /y DeskFiles.exe target\DeskFiles.old.exe >nul || (echo Close Desk Files, then build again. & exit /b 1)
move /y target\DeskFiles.exe DeskFiles.exe >nul || exit /b 1
:done
if not defined ISCC set ISCC=F:\InnoSetup\ISCC.exe
if not exist "%ISCC%" set "ISCC=%ProgramFiles%\Inno Setup 7\ISCC.exe"
"%ISCC%" /Qp /DVERSION=%VERSION% tools\setup.iss || exit /b 1
echo Built DeskFiles.exe and DeskFilesSetup.exe
