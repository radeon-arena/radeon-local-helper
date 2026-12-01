# Split docs\<terms>.txt (Chinese, a line of dashes, English) into one file per installer language.
# Run by the Inno Setup preprocessor (rlh.iss) at compile time. ASCII only: Windows PowerShell 5.1
# reads BOM-less scripts as ANSI, so the Chinese file name is built from code points.
$ErrorActionPreference = 'Stop'
$name = -join ([char[]](0x4F7F, 0x7528, 0x6761, 0x6B3E)) + '.txt'
$src = Join-Path $PSScriptRoot "..\docs\$name"
$text = [IO.File]::ReadAllText($src, [Text.Encoding]::UTF8)
$parts = [regex]::Split($text, '(?m)^-{10,}\s*$')
if ($parts.Count -ne 2) { throw "expected Chinese and English terms separated by a line of dashes in $src" }
$out = Join-Path $PSScriptRoot '..\target\installer-terms'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$bom = New-Object Text.UTF8Encoding $true
[IO.File]::WriteAllText((Join-Path $out 'terms-zh.txt'), $parts[0].Trim() + "`r`n", $bom)
[IO.File]::WriteAllText((Join-Path $out 'terms-en.txt'), $parts[1].Trim() + "`r`n", $bom)
