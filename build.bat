@echo off
cd /d "%~dp0"
rem Build Weather (Tauri) from source on Windows.
rem
rem Needs Rust (cargo), Node.js + npm, the MSVC C++ build tools and
rem the WebView2 runtime. install-prerequisites.bat installs all of
rem them; run it once first.

setlocal

rem rustup puts cargo in the user profile. A terminal opened before
rem Rust was installed will not have it on PATH yet, so add it here.
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

where cargo >nul 2>nul
if errorlevel 1 (
    echo Rust was not found. Run install-prerequisites.bat first.
    goto :failed
)
where npm >nul 2>nul
if errorlevel 1 (
    echo Node.js was not found. Run install-prerequisites.bat first.
    goto :failed
)

if not exist node_modules (
    echo Installing the Tauri CLI...
    call npm install
    if errorlevel 1 goto :failed
)

echo Building Weather...
call npx tauri build --no-bundle
if errorlevel 1 goto :failed

echo.
echo Built: src-tauri\target\release\weather.exe
pause
exit /b 0

:failed
echo.
echo Build failed.
pause
exit /b 1
