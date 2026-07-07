# Build a self-contained distribution folder: dist\LightLoLHelper\
#   lightlolhelper.exe  settings.ps1  icon.ico  README.md  THIRD-PARTY.txt
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $SkipBuild) {
  Push-Location $root
  cargo build --release
  if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'cargo build failed' }
  Pop-Location
}
$out = Join-Path $root 'dist\LightLoLHelper'
New-Item -ItemType Directory -Force -Path $out | Out-Null
Copy-Item (Join-Path $root 'target\release\lightlolhelper.exe') (Join-Path $out 'lightlolhelper.exe') -Force
Copy-Item (Join-Path $root 'tools\settings.ps1') (Join-Path $out 'settings.ps1') -Force
Copy-Item (Join-Path $root 'assets\icon.ico') (Join-Path $out 'icon.ico') -Force
Copy-Item (Join-Path $root 'README.md') (Join-Path $out 'README.md') -Force
if (Test-Path (Join-Path $root 'docs')) {
  Copy-Item (Join-Path $root 'docs') (Join-Path $out 'docs') -Recurse -Force
}
Copy-Item (Join-Path $root 'THIRD-PARTY.txt') (Join-Path $out 'THIRD-PARTY.txt') -Force
Write-Output "dist ready: $out"
Get-ChildItem $out | Select-Object Name, Length | Format-Table -AutoSize
