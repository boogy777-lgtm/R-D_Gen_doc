@echo off
setlocal
cd /d "%~dp0" || exit /b 1
if not exist Workspace mkdir Workspace
cd Workspace || exit /b 1
start "" "..\rdgen-desktop.exe"
