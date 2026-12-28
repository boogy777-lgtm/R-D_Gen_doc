@echo off
setlocal
cd /d "%~dp0" || exit /b 1
if exist "Demo" (
  echo Demo already exists. No changes were made.
  exit /b 2
)
mkdir "Demo" || exit /b 1
"rdgen.exe" init --workspace "%CD%\Demo\Workspace" --json || exit /b 1
copy /b "ST-001.md" "Demo\Workspace\docs\ST-001.md" >nul || exit /b 1
powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; $p=(Get-Location).Path.Replace('\','/'); $cmd=@(($p+'/rdgen-mcp.exe'),'--workspace',($p+'/Demo/Workspace')); $s=@{type='local';command=$cmd;protocol='legacy';codemode=$false}; $oc=@{experimental=@{mcp_apps=$true};mcp=@{servers=@{demo=$s}}}; $utf8=New-Object System.Text.UTF8Encoding($false); [IO.File]::WriteAllText(($p+'/Demo/opencode.json'),($oc|ConvertTo-Json -Depth 10),$utf8); $ds=@{serverName='demo';transport='stdio';command=$cmd[0];args=@($cmd[1],$cmd[2])}; [IO.File]::WriteAllText(($p+'/Demo/dsh-client.json'),($ds|ConvertTo-Json -Depth 10),$utf8)" || exit /b 1
echo Open "%CD%\Demo" in OpenCode Desktop.
exit /b 0
