@echo off
cd /d "%~dp0"
rem Installs everything needed to build Weather (Tauri) on Windows,
rem using winget:
rem   Rust (rustup, with the MSVC toolchain)
rem   Node.js LTS (npm is only needed for the Tauri CLI)
rem   Microsoft C++ Build Tools (the MSVC compiler Tauri links with)
rem   WebView2 runtime (already present on most Windows machines;
rem   winget simply reports it as installed there)
rem
rem The C++ Build Tools step is the big one, a few GB, and shows a
rem UAC prompt. The rest are quick. Run this once, then build.bat.

setlocal

where winget >nul 2>nul
if errorlevel 1 (
    echo winget was not found. Install App Installer from the
    echo Microsoft Store first, then run this script again.
    pause
    exit /b 1
)

echo Installing Rust...
winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
echo.
echo Installing Node.js...
winget install --id OpenJS.NodeJS.LTS -e --accept-source-agreements --accept-package-agreements
echo.
echo Installing the Microsoft C++ Build Tools...
echo This one is a few GB and can take a while.
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
echo.
echo Installing the WebView2 runtime...
winget install --id Microsoft.EdgeWebView2Runtime -e --accept-source-agreements --accept-package-agreements

if exist "%USERPROFILE%\.cargo\bin\rustup.exe" "%USERPROFILE%\.cargo\bin\rustup.exe" default stable-x86_64-pc-windows-msvc

echo.
echo Done. Close this window and open a NEW terminal before running
echo build.bat: programs installed just now are not on the PATH of
echo windows that were already open.
pause
exit /b 0
