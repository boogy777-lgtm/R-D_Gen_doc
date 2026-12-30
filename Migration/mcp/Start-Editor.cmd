@echo off
setlocal
cd /d "%~dp0" || exit /b 1
if not exist "Demo\Workspace" (
  echo Run Prepare-Demo.cmd first.
  exit /b 2
)
start "" ".\rdgen-desktop.exe" --workspace "%CD%\Demo\Workspace"
