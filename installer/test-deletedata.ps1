$setup = "$(Join-Path $PSScriptRoot "..\target\installer\AMDLocalLLMHelper-Setup-0.1.0.exe")"
$app = "$env:LOCALAPPDATA\Programs\AMDLocalLLMHelper"
$data = "$env:LOCALAPPDATA\AMDLocalLLMHelper"
$keep = "$env:LOCALAPPDATA\AMDLocalLLMHelper.keep-test"
if (Get-Process lemond,llama-server,alh -ErrorAction SilentlyContinue) { "processes still running, abort"; exit 1 }
Rename-Item $data $keep
New-Item -ItemType Directory "$data\logs" | Out-Null; Set-Content "$data\logs\dummy.log" "x"
Start-Process $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=addpath' -Wait
"installed=" + (Test-Path "$app\alh.exe")
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/DELETEDATA' -Wait
for ($i=0; $i -lt 60 -and (Test-Path "$app\alh.exe"); $i++) { Start-Sleep 1 }
Start-Sleep 3
"after /DELETEDATA: app=" + (Test-Path $app) + " data=" + (Test-Path $data)
if (Test-Path $data) { Remove-Item -Recurse -Force $data }
Rename-Item $keep $data
"restored real data=" + (Test-Path "$data\state.json")
