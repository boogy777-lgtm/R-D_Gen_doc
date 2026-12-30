@echo off
setlocal
cd /d "%~dp0" || exit /b 1
if exist "Demo" (
  echo Demo already exists. No changes were made.
  exit /b 2
)
".\GenDoc_CLI.exe" --demo Demo || exit /b 1
echo Run Start-Editor.cmd and keep the editor open.
echo Then open "%CD%\Demo" in OpenCode Desktop.
exit /b 0
