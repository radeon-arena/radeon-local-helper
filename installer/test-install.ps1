$ErrorActionPreference = 'Continue'
$setup = "$(Join-Path $PSScriptRoot "..\target\installer\AMDLocalLLMHelper-Setup-0.1.0.exe")"
$app = "$env:LOCALAPPDATA\Programs\AMDLocalLLMHelper"
$uk = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6C3E7A52-4B1D-4F2E-9C3A-5E1B2C7D9A10}_is1'
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\AMD Local LLM Helper"
function State($tag) {
  $p = (Get-ItemProperty HKCU:\Environment).Path
  "[$tag] app=" + (Test-Path "$app\alh.exe") + " gui=" + (Test-Path "$app\alh-gui.exe") + " desktop=" + (Test-Path "$env:USERPROFILE\Desktop\AMD Local LLM Helper.lnk") + " uninstallKey=" + (Test-Path $uk) + " menu=" + ((Get-ChildItem $menu -ErrorAction SilentlyContinue | Measure-Object).Count) + " PATH=" + ($p -split ';' -contains $app) + " data=" + (Test-Path "$env:LOCALAPPDATA\AMDLocalLLMHelper")
  "[$tag] procs: " + ((Get-Process lemond,llama-server,alh -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name):$($_.Id)" }) -join ' ')
}
State 'before'
$t = Measure-Command { Start-Process $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/TASKS=addpath,desktopicon' -Wait }
"install took $([int]$t.TotalSeconds)s"
State 'installed'
& "$app\alh.exe" whoami
& "$app\alh.exe" status
Get-ChildItem $menu | Select-Object -ExpandProperty Name
# 图形界面启动器：应在后台拉起本地服务（测试时不弹窗口），并能取到界面
$env:ALH_GUI_NO_WINDOW = "1"
# 不用 -Wait：PowerShell 会连后台拉起的本地服务一起等
$g = Start-Process "$app\alh-gui.exe" -PassThru
for ($i=0; $i -lt 40 -and -not $g.HasExited; $i++) { Start-Sleep -Milliseconds 500 }
Remove-Item Env:ALH_GUI_NO_WINDOW
$d = Get-Content "$env:LOCALAPPDATA\AMDLocalLLMHelper\daemon.json" | ConvertFrom-Json
"ui page: " + (Invoke-WebRequest -UseBasicParsing "$($d.url)/ui").StatusCode
State 'serving'
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Wait
for ($i=0; $i -lt 60 -and (Test-Path "$app\alh.exe"); $i++) { Start-Sleep 1 }
Start-Sleep 3
State 'uninstalled'
