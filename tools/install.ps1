<#
LightLoLHelper installer (Windows, per-user, no admin needed).

Usage:
  Right-click install.bat -> Run, or:
  powershell -ExecutionPolicy Bypass -File install.ps1 [-Dest <dir>] [-NoShortcuts] [-NoLaunch] [-StartWithWindows]
#>
param(
  [string]$Dest = (Join-Path $env:LOCALAPPDATA "Programs\LightLoLHelper"),
  [switch]$NoShortcuts,
  [switch]$NoLaunch,
  [switch]$StartWithWindows
)
$ErrorActionPreference = 'Stop'
$src = $PSScriptRoot

Write-Host "Installing LightLoLHelper to $Dest ..."
New-Item -ItemType Directory -Force -Path $Dest | Out-Null

# Stop a running copy first so the exe can be replaced.
Get-Process lightlolhelper -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

$files = @('lightlolhelper.exe', 'settings.ps1', 'icon.ico', 'README.md', 'THIRD-PARTY.txt', 'install.ps1', 'uninstall.ps1')
foreach ($f in $files) {
  $p = Join-Path $src $f
  if (Test-Path $p) { Copy-Item $p (Join-Path $Dest $f) -Force }
}
$docs = Join-Path $src 'docs'
if (Test-Path $docs) { Copy-Item $docs (Join-Path $Dest 'docs') -Recurse -Force }

if (-not $NoShortcuts) {
  $exe = Join-Path $Dest 'lightlolhelper.exe'
  $ws = New-Object -ComObject WScript.Shell
  $desktop = [Environment]::GetFolderPath('Desktop')
  $startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'LightLoLHelper'
  New-Item -ItemType Directory -Force -Path $startMenu | Out-Null

  $lnk = $ws.CreateShortcut((Join-Path $desktop 'LightLoLHelper.lnk'))
  $lnk.TargetPath = $exe
  $lnk.WorkingDirectory = $Dest
  $lnk.IconLocation = (Join-Path $Dest 'icon.ico')
  $lnk.Description = 'LightLoLHelper - League of Legends overlay'
  $lnk.Save()

  $lnk2 = $ws.CreateShortcut((Join-Path $startMenu 'LightLoLHelper.lnk'))
  $lnk2.TargetPath = $exe
  $lnk2.WorkingDirectory = $Dest
  $lnk2.IconLocation = (Join-Path $Dest 'icon.ico')
  $lnk2.Save()

  $lnk3 = $ws.CreateShortcut((Join-Path $startMenu 'LightLoLHelper Settings.lnk'))
  $lnk3.TargetPath = $exe
  $lnk3.Arguments = '--settings'
  $lnk3.WorkingDirectory = $Dest
  $lnk3.IconLocation = (Join-Path $Dest 'icon.ico')
  $lnk3.Save()
  Write-Host "Shortcuts created (Desktop + Start Menu)."
}

if ($StartWithWindows) {
  $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
  New-Item -Path $runKey -Force | Out-Null
  Set-ItemProperty -Path $runKey -Name 'LightLoLHelper' -Value ('"' + (Join-Path $Dest 'lightlolhelper.exe') + '"')
  Write-Host "Auto-start enabled."
}

Write-Host "Installed. Files in: $Dest"
if (-not $NoLaunch) {
  Start-Process -FilePath (Join-Path $Dest 'lightlolhelper.exe')
  Write-Host "LightLoLHelper started."
} else {
  Write-Host "Launch skipped (-NoLaunch). Run lightlolhelper.exe to start."
}
