Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
# Own taskbar identity so the window gets its own taskbar button with our
# icon instead of grouping under the Windows PowerShell icon.
try {
  Add-Type -TypeDefinition @"
using System.Runtime.InteropServices;
public static class SammyAppId {
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
  public static extern int SetCurrentProcessExplicitAppUserModelID(string appId);
}
"@
  [void][SammyAppId]::SetCurrentProcessExplicitAppUserModelID("LightLoLHelper.Settings")
} catch {}

$dir = Join-Path $env:APPDATA "lightlolhelper"
$path = Join-Path $dir "config.json"
$defaults = @{
  bg = @(12, 18, 28); fg = @(238, 244, 250); dim = @(157, 178, 200)
  opacity = 230; fontScale = 1.0; fontFamily = 'Segoe UI'; boxW = 0; boxH = 0; autoBorderless = $false
  ghosts = $true; goldDiff = $true; csPm = $true; goldPm = $true; kda = $true; kp = $true; meta = $true
}
$cfg = $defaults.Clone()
if (Test-Path $path) {
  try {
    $j = Get-Content $path -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($k in @('opacity','fontScale','fontFamily','boxW','boxH','autoBorderless','ghosts','goldDiff','csPm','goldPm','kda','kp','meta')) {
      if ($null -ne $j.$k) { $cfg[$k] = $j.$k }
    }
    foreach ($c in @('bg','fg','dim')) {
      if ($null -ne $j.$c -and $j.$c.Count -eq 3) { $cfg[$c] = @([int]$j.$c[0], [int]$j.$c[1], [int]$j.$c[2]) }
    }
  } catch {}
}

function To-Color($rgb) { return [System.Drawing.Color]::FromArgb([int]$rgb[0], [int]$rgb[1], [int]$rgb[2]) }

$form = New-Object System.Windows.Forms.Form
$form.Text = "lightlolhelper - appearance"
$form.Size = New-Object System.Drawing.Size(420, 840)
$form.StartPosition = "CenterScreen"
$form.TopMost = $true
$form.FormBorderStyle = "FixedDialog"
$form.MaximizeBox = $false
$form.ShowInTaskbar = $false
$iconPath = @((Join-Path $PSScriptRoot "icon.ico"), (Join-Path $PSScriptRoot "..\assets\icon.ico")) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iconPath) { try { $form.Icon = New-Object System.Drawing.Icon $iconPath } catch {} }

$y = 14
function Add-Label($text, $yy) {
  $l = New-Object System.Windows.Forms.Label
  $l.Text = $text; $l.Location = New-Object System.Drawing.Point(16, $yy); $l.AutoSize = $true
  $form.Controls.Add($l); return $l
}

# Color buttons
$btnBg = New-Object System.Windows.Forms.Button
$btnBg.Text = "Background color"; $btnBg.Location = New-Object System.Drawing.Point(16, $y); $btnBg.Size = New-Object System.Drawing.Size(150, 28)
$btnBg.BackColor = To-Color $cfg.bg; $btnBg.ForeColor = [System.Drawing.Color]::White
$form.Controls.Add($btnBg)
$btnFg = New-Object System.Windows.Forms.Button
$btnFg.Text = "Text color"; $btnFg.Location = New-Object System.Drawing.Point(176, $y); $btnFg.Size = New-Object System.Drawing.Size(150, 28)
$btnFg.BackColor = To-Color $cfg.fg; $btnFg.ForeColor = [System.Drawing.Color]::Black
$form.Controls.Add($btnFg)
$btnDim = New-Object System.Windows.Forms.Button
$btnDim.Text = "Secondary text color"; $btnDim.Location = New-Object System.Drawing.Point(16, ($y + 36)); $btnDim.Size = New-Object System.Drawing.Size(150, 28)
$btnDim.BackColor = To-Color $cfg.dim; $btnDim.ForeColor = [System.Drawing.Color]::Black
$form.Controls.Add($btnDim)

function Pick-Color($which, $btn) {
  $dlg = New-Object System.Windows.Forms.ColorDialog
  $dlg.Color = $btn.BackColor
  if ($dlg.ShowDialog() -eq "OK") {
    $c = $dlg.Color
    $cfg[$which] = @([int]$c.R, [int]$c.G, [int]$c.B)
    $btn.BackColor = $c
    Update-Preview
  }
}
$btnBg.Add_Click({ Pick-Color 'bg' $btnBg })
$btnFg.Add_Click({ Pick-Color 'fg' $btnFg })
$btnDim.Add_Click({ Pick-Color 'dim' $btnDim })

$y += 78
# Opacity
Add-Label "Opacity: 100% (30-255)" $y | Out-Null
$tbOpacity = New-Object System.Windows.Forms.TrackBar
$tbOpacity.Minimum = 30; $tbOpacity.Maximum = 255
$tbOpacity.Value = [int]$cfg.opacity
$tbOpacity.Location = New-Object System.Drawing.Point(16, ($y + 18)); $tbOpacity.Size = New-Object System.Drawing.Size(360, 40)
$tbOpacity.TickFrequency = 25
$form.Controls.Add($tbOpacity)
$lblOpacity = New-Object System.Windows.Forms.Label
$lblOpacity.Location = New-Object System.Drawing.Point(300, $y); $lblOpacity.AutoSize = $true
$form.Controls.Add($lblOpacity)

$y += 70
# Font scale
Add-Label "Font size" $y | Out-Null
$tbFont = New-Object System.Windows.Forms.TrackBar
$tbFont.Minimum = 10; $tbFont.Maximum = 20
$tbFont.Value = [int]([math]::Round($cfg.fontScale * 10))
$tbFont.Location = New-Object System.Drawing.Point(16, ($y + 18)); $tbFont.Size = New-Object System.Drawing.Size(360, 40)
$form.Controls.Add($tbFont)
$lblFont = New-Object System.Windows.Forms.Label
$lblFont.Location = New-Object System.Drawing.Point(300, $y); $lblFont.AutoSize = $true
$form.Controls.Add($lblFont)

$y += 70
# Font family preset
Add-Label "Font" $y | Out-Null
$cbFont = New-Object System.Windows.Forms.ComboBox
$cbFont.DropDownStyle = "DropDownList"
$fontPresets = @('Segoe UI','Arial','Tahoma','Verdana','Trebuchet MS','Calibri','Candara','Consolas','Georgia','Bahnschrift')
foreach ($fp in $fontPresets) { [void]$cbFont.Items.Add($fp) }
if ($fontPresets -contains [string]$cfg.fontFamily) { $cbFont.SelectedItem = [string]$cfg.fontFamily } else { $cbFont.SelectedItem = 'Segoe UI' }
$cbFont.Location = New-Object System.Drawing.Point(200, ($y - 3)); $cbFont.Size = New-Object System.Drawing.Size(160, 24)
$form.Controls.Add($cbFont)
$cbFont.Add_SelectedIndexChanged({ Update-Preview })
$y += 42

# Panel size (0 = auto)
Add-Label "Panel width (0 = auto)" $y | Out-Null
$numW = New-Object System.Windows.Forms.NumericUpDown
$numW.Minimum = 0; $numW.Maximum = 1200; $numW.Value = [int][double]$cfg.boxW; $numW.Increment = 10
$numW.Location = New-Object System.Drawing.Point(200, ($y - 3)); $numW.Size = New-Object System.Drawing.Size(80, 24)
$form.Controls.Add($numW)
Add-Label "Panel height (0 = auto)" ($y + 30) | Out-Null
$numH = New-Object System.Windows.Forms.NumericUpDown
$numH.Minimum = 0; $numH.Maximum = 900; $numH.Value = [int][double]$cfg.boxH; $numH.Increment = 10
$numH.Location = New-Object System.Drawing.Point(200, ($y + 27)); $numH.Size = New-Object System.Drawing.Size(80, 24)
$form.Controls.Add($numH)
$y += 58

# Checkboxes
$checks = @{}
$items = @(
  @('cs_pm', 'csPm', 'CS per minute'),
  @('gold_pm', 'goldPm', 'Gold per minute'),
  @('meta', 'meta', 'Level / time / champion'),
  @('kda', 'kda', 'KDA'),
  @('kp', 'kp', 'Kill participation %'),
  @('ghosts', 'ghosts', 'Ghosts (minimap last-seen markers)'),
  @('gold_diff', 'goldDiff', 'Gold difference (items + CS estimate)')
)
$x = 16
foreach ($it in $items) {
  $cb = New-Object System.Windows.Forms.CheckBox
  $cb.Text = $it[2]; $cb.Checked = [bool]$cfg[$it[1]]; $cb.AutoSize = $true
  $cb.Location = New-Object System.Drawing.Point($x, $y)
  $form.Controls.Add($cb)
  $checks[$it[1]] = $cb
  $y += 26
}

$y += 8
# Preview — mirrors the panel: same rows, label left / value right, same colours
Add-Label "Preview" $y | Out-Null
$preview = New-Object System.Windows.Forms.Panel
$preview.Location = New-Object System.Drawing.Point(16, ($y + 20))
$preview.Size = New-Object System.Drawing.Size(370, 98)
$preview.BorderStyle = "FixedSingle"
$form.Controls.Add($preview)
$pvRows = [ordered]@{
  csPm   = @('CS / min', '8.0')
  goldPm = @('Gold / min', '176')
  meta   = @('Level', '9 17:42 Vayne')
  kda    = @('KDA', '3/1/2')
  kp     = @('Kill participation', '71%')
}
$pvCtl = @{}
$rowIdx = 0
foreach ($k in $pvRows.Keys) {
  $ll = New-Object System.Windows.Forms.Label
  $ll.AutoSize = $true; $ll.Location = New-Object System.Drawing.Point(10, (4 + $rowIdx * 18))
  $preview.Controls.Add($ll)
  $vv = New-Object System.Windows.Forms.Label
  $vv.AutoSize = $false; $vv.Size = New-Object System.Drawing.Size(190, 16)
  $vv.TextAlign = "MiddleRight"; $vv.Location = New-Object System.Drawing.Point(170, (4 + $rowIdx * 18))
  $preview.Controls.Add($vv)
  $pvCtl[$k] = @($ll, $vv)
  $rowIdx++
}

function Blend-Color($rgb, [double]$alpha, $behind) {
  $r = [int]([math]::Round([double]$rgb[0] * $alpha + [double]$behind.R * (1 - $alpha)))
  $g = [int]([math]::Round([double]$rgb[1] * $alpha + [double]$behind.G * (1 - $alpha)))
  $b = [int]([math]::Round([double]$rgb[2] * $alpha + [double]$behind.B * (1 - $alpha)))
  return [System.Drawing.Color]::FromArgb($r, $g, $b)
}

function Update-Preview {
  $lblOpacity.Text = [string]$tbOpacity.Value
  $lblFont.Text = ("{0:N1}x" -f ($tbFont.Value / 10.0))
  $alpha = [double]$tbOpacity.Value / 255.0
  $behind = $form.BackColor
  $preview.BackColor = Blend-Color $cfg.bg $alpha $behind
  # Panel font size is 19.5 * fontScale; preview is a miniature (~0.55x).
  $scale = [double]$tbFont.Value / 10.0
  $fs = [single](19.5 * $scale * 0.55)
  if ($fs -lt 6) { $fs = [single]6 }
  if ($fs -gt 12) { $fs = [single]12 }
  $pvFam = if ($cbFont.SelectedItem) { [string]$cbFont.SelectedItem } else { 'Segoe UI' }
  $pvFont = New-Object System.Drawing.Font -ArgumentList $pvFam, $fs, ([System.Drawing.FontStyle]::Regular)
  $step = [int][math]::Max(16, [math]::Ceiling($fs * 2.6))
  $row = 0
  foreach ($k in $pvRows.Keys) {
    $on = [bool]$checks[$k].Checked
    $pvCtl[$k][0].Visible = $on
    $pvCtl[$k][1].Visible = $on
    if ($on) {
      $pvCtl[$k][0].Text = $pvRows[$k][0]
      $pvCtl[$k][1].Text = $pvRows[$k][1]
      $pvCtl[$k][0].ForeColor = Blend-Color $cfg.dim $alpha $behind
      $pvCtl[$k][1].ForeColor = Blend-Color $cfg.fg $alpha $behind
      $pvCtl[$k][0].Font = $pvFont
      $pvCtl[$k][1].Font = $pvFont
      $pvCtl[$k][0].Top = 4 + $row * $step
      $pvCtl[$k][1].Top = 4 + $row * $step
      $row++
    }
  }
}
$tbOpacity.Add_ValueChanged({ Update-Preview })
$tbFont.Add_ValueChanged({ Update-Preview })
foreach ($k in $checks.Keys) { $checks[$k].Add_CheckedChanged({ Update-Preview }) }

$y = 746
$btnSave = New-Object System.Windows.Forms.Button
$btnSave.Text = "Save & apply"; $btnSave.Location = New-Object System.Drawing.Point(16, $y); $btnSave.Size = New-Object System.Drawing.Size(130, 30)
$form.Controls.Add($btnSave)
$btnReset = New-Object System.Windows.Forms.Button
$btnReset.Text = "Reset defaults"; $btnReset.Location = New-Object System.Drawing.Point(156, $y); $btnReset.Size = New-Object System.Drawing.Size(130, 30)
$form.Controls.Add($btnReset)
$btnUpdate = New-Object System.Windows.Forms.Button
$btnUpdate.Text = "Check for updates"; $btnUpdate.Location = New-Object System.Drawing.Point(296, $y); $btnUpdate.Size = New-Object System.Drawing.Size(108, 30)
$form.Controls.Add($btnUpdate)
$btnUpdate.Add_Click({
  $exe = $null
  $sv = Get-Process lightlolhelper -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($sv -and $sv.Path) { $exe = $sv.Path }
  if (-not $exe) {
    $cand = Join-Path (Split-Path $PSScriptRoot) 'lightlolhelper.exe'
    if (Test-Path $cand) { $exe = $cand } else { $cand2 = Join-Path $PSScriptRoot '..\target\release\lightlolhelper.exe'; if (Test-Path $cand2) { $exe = $cand2 } }
  }
  if ($exe) { Start-Process -FilePath $exe -ArgumentList '--update' } else { [System.Windows.Forms.MessageBox]::Show('Could not find lightlolhelper.exe.') }
})

$btnSave.Add_Click({
  $cfg['opacity'] = [int]$tbOpacity.Value
  $cfg['fontScale'] = [math]::Round($tbFont.Value / 10.0, 2)
  $cfg['fontFamily'] = if ($cbFont.SelectedItem) { [string]$cbFont.SelectedItem } else { 'Segoe UI' }
  $cfg['boxW'] = [double]$numW.Value
  $cfg['boxH'] = [double]$numH.Value
  foreach ($k in $checks.Keys) { $cfg[$k] = [bool]$checks[$k].Checked }
  if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
  $out = [ordered]@{
    bg = @([int]$cfg.bg[0], [int]$cfg.bg[1], [int]$cfg.bg[2])
    fg = @([int]$cfg.fg[0], [int]$cfg.fg[1], [int]$cfg.fg[2])
    dim = @([int]$cfg.dim[0], [int]$cfg.dim[1], [int]$cfg.dim[2])
    opacity = [int]$cfg.opacity
    fontScale = [double]$cfg.fontScale
    fontFamily = [string]$cfg.fontFamily
    boxW = [double]$cfg.boxW
    boxH = [double]$cfg.boxH
    ghosts = [bool]$checks['ghosts'].Checked
    goldDiff = [bool]$checks['goldDiff'].Checked
    csPm = [bool]$checks['csPm'].Checked
    goldPm = [bool]$checks['goldPm'].Checked
    kda = [bool]$checks['kda'].Checked
    kp = [bool]$checks['kp'].Checked
    meta = [bool]$checks['meta'].Checked
  }
  $json = $out | ConvertTo-Json -Depth 3
  [System.IO.File]::WriteAllText($path, $json, (New-Object System.Text.UTF8Encoding($false)))
  $form.Text = "lightlolhelper - saved"
})
$btnReset.Add_Click({
  $cfg['bg'] = @(12, 18, 28); $cfg['fg'] = @(238, 244, 250); $cfg['dim'] = @(157, 178, 200)
  $tbOpacity.Value = 230; $tbFont.Value = 10
  $cfg['fontFamily'] = 'Segoe UI'; $cbFont.SelectedItem = 'Segoe UI'
  $cfg['boxW'] = 0; $cfg['boxH'] = 0
  $numW.Value = 0; $numH.Value = 0
  foreach ($k in $checks.Keys) { $checks[$k].Checked = $true }
  $btnBg.BackColor = To-Color $cfg.bg; $btnFg.BackColor = To-Color $cfg.fg; $btnDim.BackColor = To-Color $cfg.dim
  Update-Preview
})

Update-Preview
[void]$form.ShowDialog()
