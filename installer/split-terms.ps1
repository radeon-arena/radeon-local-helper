# Split docs\terms-of-use.txt (two sections separated by a line of dashes: English and Chinese)
# into one file per installer language. Run by the Inno Setup preprocessor (rlh.iss) at compile time.
# Keep this script ASCII only: Windows PowerShell 5.1 reads BOM-less scripts as ANSI.
$ErrorActionPreference = 'Stop'
$src = Join-Path $PSScriptRoot '..\docs\terms-of-use.txt'
$text = [IO.File]::ReadAllText($src, [Text.Encoding]::UTF8)
$parts = [regex]::Split($text, '(?m)^-{10,}\s*$')
if ($parts.Count -ne 2) { throw "expected English and Chinese terms separated by a line of dashes in $src" }
$cjk = '[\u4e00-\u9fff]'
$zh = @($parts | Where-Object { $_ -match $cjk })
$en = @($parts | Where-Object { $_ -notmatch $cjk })
if ($zh.Count -ne 1 -or $en.Count -ne 1) { throw "could not tell the English and Chinese sections apart in $src" }
$out = Join-Path $PSScriptRoot '..\target\installer-terms'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$bom = New-Object Text.UTF8Encoding $true
[IO.File]::WriteAllText((Join-Path $out 'terms-zh.txt'), $zh[0].Trim() + "`r`n", $bom)
[IO.File]::WriteAllText((Join-Path $out 'terms-en.txt'), $en[0].Trim() + "`r`n", $bom)
