// LightLoLHelper single-file installer: download -> run -> installed & started.
// No admin rights; installs to %LOCALAPPDATA%\Programs\LightLoLHelper.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const VERSION: &str = env!("CARGO_PKG_VERSION");

// Payload embedded at build time (built by tools\make-installer.ps1 after the
// main exe exists in target\release).
const APP_EXE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../target/release/lightlolhelper.exe"
));
const SETTINGS_PS1: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/settings.ps1"));
const UNINSTALL_PS1: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/uninstall.ps1"));
const README: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../README.md"));
const THIRD_PARTY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../THIRD-PARTY.txt"));
const ICON: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/icon.ico"));

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn msg(text: &str, caption: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(caption).as_ptr(), flags) }
}

struct Options {
    pin_taskbar: bool,
}

/// WinForms options dialog (hidden PowerShell), returns None if cancelled.
fn ask_options(dest: &str) -> Option<Options> {
    let out = std::env::temp_dir().join("lightlolhelper-setup-options.txt");
    let _ = std::fs::remove_file(&out);
    let out_ps = out.display().to_string().replace('\'', "''");
    let ps = format!(
        r#"Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = 'LightLoLHelper Setup {ver}'
$form.Size = New-Object System.Drawing.Size(420, 225)
$form.StartPosition = 'CenterScreen'
$form.TopMost = $true
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$lbl = New-Object System.Windows.Forms.Label
$lbl.Text = "Install LightLoLHelper for all users to:`n{dest}`n`nDesktop + Start Menu shortcuts will be created, and League of Legends`nwill be set to Borderless mode (required for the overlay to work)."
$lbl.Location = New-Object System.Drawing.Point(16, 14); $lbl.AutoSize = $true
$form.Controls.Add($lbl)
$cbPin = New-Object System.Windows.Forms.CheckBox
$cbPin.Text = 'Pin LightLoLHelper to the taskbar'; $cbPin.Checked = $true; $cbPin.AutoSize = $true
$cbPin.Location = New-Object System.Drawing.Point(16, 112)
$form.Controls.Add($cbPin)
$ok = New-Object System.Windows.Forms.Button
$ok.Text = 'Install'; $ok.Location = New-Object System.Drawing.Point(190, 150); $ok.Size = New-Object System.Drawing.Size(90, 28)
$ok.DialogResult = 'OK'
$form.Controls.Add($ok); $form.AcceptButton = $ok
$cancel = New-Object System.Windows.Forms.Button
$cancel.Text = 'Cancel'; $cancel.Location = New-Object System.Drawing.Point(290, 150); $cancel.Size = New-Object System.Drawing.Size(90, 28)
$cancel.DialogResult = 'Cancel'
$form.Controls.Add($cancel)
$form.ShowIcon = $false
$r = $form.ShowDialog()
if ($r -eq 'OK') {{
  $res = "cancelled=0`npin=" + [int]$cbPin.Checked + "`nborderless=1"
}} else {{
  $res = "cancelled=1"
}}
[System.IO.File]::WriteAllText('{out}', $res)
"#,
        ver = VERSION,
        dest = dest.replace('\'', "''"),
        out = out_ps
    );
    let tmp = std::env::temp_dir().join("lightlolhelper-setup-options.ps1");
    let _ = std::fs::write(&tmp, ps);
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&tmp)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = std::fs::remove_file(&tmp);
    let txt = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    if txt.trim().is_empty() || txt.contains("cancelled=1") {
        return None;
    }
    Some(Options {
        pin_taskbar: txt.contains("pin=1"),
    })
}

fn main() {
    let silent = std::env::args().any(|a| a == "--silent" || a == "/S");
    // Machine-wide install (installer is elevated): C:\Program Files\LightLoLHelper.
    // All-users Start Menu is indexed by Windows Search and its app list works.
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    let dest = PathBuf::from(&pf).join("LightLoLHelper");

    let opts = if silent {
        Options {
            pin_taskbar: false,
        }
    } else {
        match ask_options(&dest.display().to_string()) {
            Some(o) => o,
            None => return,
        }
    };

    let _ = std::fs::create_dir_all(&dest);

    // Stop a running copy so files can be replaced.
    let _ = Command::new("taskkill")
        .args(["/IM", "lightlolhelper.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(500));

    let write = |name: &str, data: &[u8]| -> bool { std::fs::write(dest.join(name), data).is_ok() };
    let ok = write("lightlolhelper.exe", APP_EXE)
        && write("settings.ps1", SETTINGS_PS1.as_bytes())
        && write("uninstall.ps1", UNINSTALL_PS1.as_bytes())
        && write("README.md", README.as_bytes())
        && write("THIRD-PARTY.txt", THIRD_PARTY.as_bytes())
        && write("icon.ico", ICON);
    if !ok {
        msg(
            "Install failed: could not write files to the install folder.",
            "LightLoLHelper Setup",
            0x10,
        );
        return;
    }

    // Shortcuts, Add/Remove Programs entry, optional borderless + pin attempt.
    let status_file = std::env::temp_dir().join("lightlolhelper-setup-status.txt");
    let _ = std::fs::remove_file(&status_file);
    let status_ps = status_file.display().to_string().replace('\'', "''");
    let ps = format!(
        r#"$ErrorActionPreference='SilentlyContinue'
$dest = '{dest}'
$exe = Join-Path $dest 'lightlolhelper.exe'
$icon = Join-Path $dest 'icon.ico'
$ws = New-Object -ComObject WScript.Shell
$publicDesktop = Join-Path $env:PUBLIC 'Desktop'
$allUsersStartMenu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
if (-not (Test-Path $allUsersStartMenu)) {{ $allUsersStartMenu = [Environment]::GetFolderPath('Programs') }}
function Make-Link($path, $arguments) {{
  $l = $ws.CreateShortcut($path)
  $l.TargetPath = $exe
  $l.Arguments = $arguments
  $l.WorkingDirectory = $dest
  $l.IconLocation = $icon
  $l.Save()
}}
Make-Link (Join-Path $publicDesktop 'LOL Helper.lnk') ''
Make-Link (Join-Path $allUsersStartMenu 'LOL Helper.lnk') ''
# Clean up legacy shortcuts/folders from earlier versions (old name without space).
$userPrograms = [Environment]::GetFolderPath('Programs')
$userDesktop = [Environment]::GetFolderPath('Desktop')
$legacy = @(
  (Join-Path $publicDesktop 'LightLoLHelper.lnk'),
  (Join-Path $allUsersStartMenu 'LightLoLHelper.lnk'),
  (Join-Path $userPrograms 'LightLoLHelper.lnk'),
  (Join-Path $userPrograms 'LightLoLHelper Settings.lnk'),
  (Join-Path $userDesktop 'LightLoLHelper.lnk'),
  (Join-Path $allUsersStartMenu 'LightLoLHelper Settings.lnk')
)
foreach ($p in $legacy) {{ if (Test-Path $p) {{ Remove-Item $p -Force }} }}
$legacyFolder = Join-Path $userPrograms 'LightLoLHelper'
if (Test-Path $legacyFolder) {{ Remove-Item $legacyFolder -Recurse -Force }}
$legacyInstall = Join-Path $env:LOCALAPPDATA 'Programs\LightLoLHelper'
if (Test-Path $legacyInstall) {{ Remove-Item $legacyInstall -Recurse -Force }}
# App Paths so typing 'lightlolhelper' in Run finds it
$ap = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\App Paths\lightlolhelper.exe'
New-Item -Path $ap -Force | Out-Null
Set-ItemProperty -Path $ap -Name '(default)' -Value $exe
Set-ItemProperty -Path $ap -Name 'Path' -Value $dest
# Remove legacy per-user registry entries
foreach ($k in @('HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\lightlolhelper.exe','HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LightLoLHelper')) {{ if (Test-Path $k) {{ Remove-Item $k -Recurse -Force }} }}
# Add/Remove Programs entry (all users)
$uninstallKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LightLoLHelper'
New-Item -Path $uninstallKey -Force | Out-Null
$sizeKb = [int]((Get-ChildItem $dest | Measure-Object Length -Sum).Sum / 1KB)
Set-ItemProperty -Path $uninstallKey -Name 'DisplayName' -Value 'LOL Helper'
Set-ItemProperty -Path $uninstallKey -Name 'DisplayVersion' -Value '{ver}'
Set-ItemProperty -Path $uninstallKey -Name 'Publisher' -Value '2-TOUCH'
Set-ItemProperty -Path $uninstallKey -Name 'InstallLocation' -Value $dest
Set-ItemProperty -Path $uninstallKey -Name 'DisplayIcon' -Value $icon
Set-ItemProperty -Path $uninstallKey -Name 'UninstallString' -Value ('powershell -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $dest 'uninstall.ps1') + '" -Elevate')
Set-ItemProperty -Path $uninstallKey -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name 'NoRepair' -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name 'EstimatedSize' -Value $sizeKb -Type DWord
$pinStatus = 'skipped'
if ({do_pin}) {{
  $pinStatus = 'manual'
  try {{
    $shell = New-Object -ComObject Shell.Application
    $item = $shell.Namespace($programs).ParseName('LOL Helper.lnk')
    $item.InvokeVerb('taskbarpin')
    Start-Sleep -Milliseconds 800
    $pinnedFile = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\LightLoLHelper.lnk'
    if (Test-Path $pinnedFile) {{ $pinStatus = 'pinned' }}
  }} catch {{}}
}}
if ({do_border}) {{
  try {{
    $cfgPath = Join-Path $env:APPDATA 'lightlolhelper\config.json'
    New-Item -ItemType Directory -Force -Path (Split-Path $cfgPath) | Out-Null
    if (Test-Path $cfgPath) {{
      $j = Get-Content $cfgPath -Raw -Encoding UTF8 | ConvertFrom-Json
      $j | Add-Member -NotePropertyName autoBorderless -NotePropertyValue $true -Force
      $json = $j | ConvertTo-Json -Depth 6
    }} else {{ $json = '{{"autoBorderless": true}}' }}
    [System.IO.File]::WriteAllText($cfgPath, $json, (New-Object System.Text.UTF8Encoding($false)))
  }} catch {{}}
  try {{
    $gameCfg = 'C:\Riot Games\League of Legends\Config\game.cfg'
    if ((Test-Path $gameCfg) -and -not (Get-Process 'League of Legends' -ErrorAction SilentlyContinue)) {{
      $t = Get-Content $gameCfg -Raw
      if ($t -match 'WindowMode=0') {{
        $bak = $gameCfg + '.pre-lightlolhelper.bak'
        if (-not (Test-Path $bak)) {{ Copy-Item $gameCfg $bak -Force }}
        $t = $t -replace 'WindowMode=0', 'WindowMode=2'
        [System.IO.File]::WriteAllText($gameCfg, $t, (New-Object System.Text.UTF8Encoding($false)))
      }}
    }}
  }} catch {{}}
}}
[System.IO.File]::WriteAllText('{status}', "pin=$pinStatus")
"#,
        dest = dest.display().to_string().replace('\'', "''"),
        ver = VERSION,
        do_pin = if opts.pin_taskbar { "$true" } else { "$false" },
        do_border = "$true",
        status = status_ps
    );
    let tmp = std::env::temp_dir().join("lightlolhelper-setup-links.ps1");
    let _ = std::fs::write(&tmp, ps);
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&tmp)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = std::fs::remove_file(&tmp);
    let pin_status = std::fs::read_to_string(&status_file).unwrap_or_default();
    let _ = std::fs::remove_file(&status_file);

    // Launch the installed app at normal (non-elevated) integrity via Explorer.
    let _ = Command::new("explorer.exe")
        .arg(dest.join("lightlolhelper.exe"))
        .spawn();
    std::thread::sleep(std::time::Duration::from_millis(800));

    if !silent {
        let mut text = format!(
            "LightLoLHelper {} is installed and running.\n\nInstalled for all users in C:\\Program Files\\LightLoLHelper.\nUninstall it any time from Settings > Apps.",
            VERSION
        );
        if opts.pin_taskbar && !pin_status.contains("pin=pinned") {
            text.push_str(
                "\n\nWindows 11 doesn't allow installers to pin apps to the taskbar automatically.\nTo pin it: right-click 'LOL Helper' in the Start Menu -> Pin to taskbar.\n(Don't pin the running Settings window - Windows would pin PowerShell instead and show a generic icon.)",
            );
        }
        msg(&text, "LightLoLHelper Setup", 0x40);
    }
}
