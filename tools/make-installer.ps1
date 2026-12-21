# Build the single-file installer: release\LightLoLHelper-Setup-<ver>.exe
# (embeds the built app exe + settings + uninstaller + icon + docs).
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $SkipBuild) {
  Push-Location $root
  cargo build --release
  if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'cargo build failed' }
  Pop-Location
}
if (-not (Test-Path (Join-Path $root 'target\release\lightlolhelper.exe'))) {
  throw 'target\release\lightlolhelper.exe missing; build the app first'
}
Push-Location (Join-Path $root 'installer')
cargo build --release
if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'installer build failed' }
Pop-Location
$rel = Join-Path $root 'release'
New-Item -ItemType Directory -Force -Path $rel | Out-Null
$src = Join-Path $root 'installer\target\release\lightlolhelper-setup.exe'
$dst = Join-Path $rel 'LightLoLHelper-Setup-1.0.1.exe'
Copy-Item $src $dst -Force
Write-Output "installer: $dst ($((Get-Item $dst).Length) bytes)"
