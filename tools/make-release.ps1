# Build a release ZIP and a source ZIP under .\release\
#   LightLoLHelper-<version>-win64.zip  (ready to extract + run install.bat)
#   LightLoLHelper-<version>-source.zip (source tree for building yourself)
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$ver = '1.0.1'
if (-not $SkipBuild) {
  Push-Location $root
  cargo build --release
  if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'cargo build failed' }
  Pop-Location
}

$rel = Join-Path $root 'release'
$stage = Join-Path $rel 'stage\LightLoLHelper'
if (Test-Path (Join-Path $rel 'stage')) { Remove-Item (Join-Path $rel 'stage') -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item (Join-Path $root 'target\release\lightlolhelper.exe') (Join-Path $stage 'lightlolhelper.exe') -Force
Copy-Item (Join-Path $root 'tools\settings.ps1') (Join-Path $stage 'settings.ps1') -Force
Copy-Item (Join-Path $root 'assets\icon.ico') (Join-Path $stage 'icon.ico') -Force
Copy-Item (Join-Path $root 'tools\install.ps1') (Join-Path $stage 'install.ps1') -Force
Copy-Item (Join-Path $root 'tools\uninstall.ps1') (Join-Path $stage 'uninstall.ps1') -Force
Copy-Item (Join-Path $root 'tools\install.bat') (Join-Path $stage 'install.bat') -Force
Copy-Item (Join-Path $root 'README.md') (Join-Path $stage 'README.md') -Force
Copy-Item (Join-Path $root 'THIRD-PARTY.txt') (Join-Path $stage 'THIRD-PARTY.txt') -Force
if (Test-Path (Join-Path $root 'docs')) {
  Copy-Item (Join-Path $root 'docs') (Join-Path $stage 'docs') -Recurse -Force
}

$zip = Join-Path $rel "LightLoLHelper-$ver-win64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $stage -DestinationPath $zip -Force
Write-Output "release zip: $zip ($((Get-Item $zip).Length) bytes)"

# Source zip: everything git tracks (HEAD) except the release folder.
$srcZip = Join-Path $rel "LightLoLHelper-$ver-source.zip"
if (Test-Path $srcZip) { Remove-Item $srcZip -Force }
Push-Location $root
git archive --format=zip --prefix="LightLoLHelper-$ver/" -o $srcZip HEAD
Pop-Location
Write-Output "source zip: $srcZip ($((Get-Item $srcZip).Length) bytes)"
