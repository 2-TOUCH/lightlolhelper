<#
LightLoLHelper uninstaller.
Removes the machine-wide app, shortcuts, autostart entry, pinned icon and
registry entries (with a UAC prompt if needed). -RemoveSettings also deletes
the current user's %APPDATA%\lightlolhelper settings.
#>
param(
  [switch]$RemoveSettings,
  [switch]$Elevate
)
$ErrorActionPreference = 'SilentlyContinue'
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
  $argList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $PSCommandPath + '"'), '-Elevate')
  if ($RemoveSettings) { $argList += '-RemoveSettings' }
  Start-Process powershell -Verb RunAs -ArgumentList $argList
  exit
}
$Dest = Join-Path $env:ProgramFiles 'LightLoLHelper'

Get-Process lightlolhelper -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400

$publicDesktop = Join-Path $env:PUBLIC 'Desktop'
$allUsersStartMenu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
$userPrograms = [Environment]::GetFolderPath('Programs')
$userDesktop = [Environment]::GetFolderPath('Desktop')
$pinnedDir = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
$shortcuts = @(
  (Join-Path $publicDesktop 'LOL Helper.lnk'),
  (Join-Path $allUsersStartMenu 'LOL Helper.lnk'),
  (Join-Path $publicDesktop 'LightLoLHelper.lnk'),
  (Join-Path $allUsersStartMenu 'LightLoLHelper.lnk'),
  (Join-Path $allUsersStartMenu 'LightLoLHelper Settings.lnk'),
  (Join-Path $userPrograms 'LOL Helper.lnk'),
  (Join-Path $userPrograms 'LightLoLHelper.lnk'),
  (Join-Path $userPrograms 'LightLoLHelper Settings.lnk'),
  (Join-Path $userDesktop 'LOL Helper.lnk'),
  (Join-Path $userDesktop 'LightLoLHelper.lnk'),
  (Join-Path $pinnedDir 'LOL Helper.lnk'),
  (Join-Path $pinnedDir 'LightLoLHelper.lnk')
)
foreach ($s in $shortcuts) { if (Test-Path $s) { Remove-Item $s -Force } }
$startMenu = Join-Path $userPrograms 'LightLoLHelper'
if (Test-Path $startMenu) { Remove-Item $startMenu -Recurse -Force }

$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Get-ItemProperty -Path $runKey -Name 'LightLoLHelper' -ErrorAction SilentlyContinue) {
  Remove-ItemProperty -Path $runKey -Name 'LightLoLHelper' -ErrorAction SilentlyContinue
}

foreach ($k in @(
  'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LightLoLHelper',
  'HKLM:\Software\Microsoft\Windows\CurrentVersion\App Paths\lightlolhelper.exe',
  'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LightLoLHelper',
  'HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\lightlolhelper.exe'
)) { if (Test-Path $k) { Remove-Item $k -Recurse -Force } }

if (Test-Path $Dest) { Remove-Item $Dest -Recurse -Force }
$legacy = Join-Path $env:LOCALAPPDATA 'Programs\LightLoLHelper'
if (Test-Path $legacy) { Remove-Item $legacy -Recurse -Force }
if ($RemoveSettings) {
  $app = Join-Path $env:APPDATA 'lightlolhelper'
  if (Test-Path $app) { Remove-Item $app -Recurse -Force }
  Write-Host "Settings removed."
}
if ($Elevate) { Write-Host "LightLoLHelper uninstalled." }
