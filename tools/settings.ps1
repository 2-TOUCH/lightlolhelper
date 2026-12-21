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
  [void][SammyAppId]::SetCurrentProcessExplicitAppUserModelID("LightLoLHelper")
} catch {}

$dir = Join-Path $env:APPDATA "lightlolhelper"
$path = Join-Path $dir "config.json"
$defaults = @{
  bg = @(12, 18, 28); fg = @(238, 244, 250); dim = @(157, 178, 200)
  opacity = 230; fontScale = 1.0; fontFamily = 'Segoe UI'; boxW = 0; boxH = 0; autoBorderless = $false
  ghosts = $true; ghostOpacity = 255; spellTimers = $true; spellOpacity = 230; spellFg = @(238, 244, 250); spellScale = 1.0; chatOcr = $true
  goldDiff = $true; csPm = $true; goldPm = $true; kda = $true; kp = $true; meta = $true
}
$cfg = $defaults.Clone()
if (Test-Path $path) {
  try {
    $j = Get-Content $path -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($k in @('opacity','fontScale','fontFamily','boxW','boxH','autoBorderless','ghosts','ghostOpacity','spellTimers','spellOpacity','spellScale','chatOcr','goldDiff','csPm','goldPm','kda','kp','meta')) {
      if ($null -ne $j.$k) { $cfg[$k] = $j.$k }
    }
    foreach ($c in @('bg','fg','dim','spellFg')) {
      if ($null -ne $j.$c -and $j.$c.Count -eq 3) { $cfg[$c] = @([int]$j.$c[0], [int]$j.$c[1], [int]$j.$c[2]) }
    }
  } catch {}
}

function To-Color($rgb) { return [System.Drawing.Color]::FromArgb([int]$rgb[0], [int]$rgb[1], [int]$rgb[2]) }
function Blend-Color($rgb, [double]$alpha, $behind) {
  $r = [int]([math]::Round([double]$rgb[0] * $alpha + [double]$behind.R * (1 - $alpha)))
  $g = [int]([math]::Round([double]$rgb[1] * $alpha + [double]$behind.G * (1 - $alpha)))
  $b = [int]([math]::Round([double]$rgb[2] * $alpha + [double]$behind.B * (1 - $alpha)))
  return [System.Drawing.Color]::FromArgb($r, $g, $b)
}

$iconsDir = Join-Path $dir "icons"
$miniIconsDir = Join-Path $dir "minimap_icons"
$script:previewBehind = [System.Drawing.Color]::FromArgb(32, 36, 42)
$script:previewChampPath = ""
$script:previewSpellPath = ""
$script:previewGhostPath = ""
function Find-PreviewIcons {
  if ($script:previewChampPath -eq "") {
    if (Test-Path $iconsDir) {
      $c = Get-ChildItem $iconsDir -Filter 'champ_*.png' -ErrorAction SilentlyContinue | Select-Object -First 1
      if ($c) { $script:previewChampPath = $c.FullName }
      foreach ($nm in @('spell_SummonerFlash.png','spell_SummonerDot.png','spell_SummonerTeleport.png')) {
        $sp = Get-ChildItem $iconsDir -Filter 'spell_*.png' -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq $nm } | Select-Object -First 1
        if ($sp) { $script:previewSpellPath = $sp.FullName; break }
      }
      if ($script:previewSpellPath -eq "") {
        $sp = Get-ChildItem $iconsDir -Filter 'spell_*.png' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($sp) { $script:previewSpellPath = $sp.FullName }
      }
    }
    # Real learned minimap icon crops (the actual ghost asset) if present.
    if (Test-Path $miniIconsDir) {
      $g = Get-ChildItem $miniIconsDir -Filter '*.png' -ErrorAction SilentlyContinue | Select-Object -First 1
      if ($g) { $script:previewGhostPath = $g.FullName }
    }
    if ($script:previewGhostPath -eq "") { $script:previewGhostPath = $script:previewChampPath }
  }
}
function Get-PreviewGhostIcon {
  Find-PreviewIcons
  if ($script:previewGhostPath -ne "" -and (Test-Path $script:previewGhostPath)) {
    try { return New-Object System.Drawing.Bitmap $script:previewGhostPath } catch {}
  }
  return $null
}
function Get-PreviewChampIcon {
  Find-PreviewIcons
  if ($script:previewChampPath -ne "" -and (Test-Path $script:previewChampPath)) {
    try { return New-Object System.Drawing.Bitmap $script:previewChampPath } catch {}
  }
  return $null
}
function Get-PreviewSpellIcon {
  Find-PreviewIcons
  if ($script:previewSpellPath -ne "" -and (Test-Path $script:previewSpellPath)) {
    try { return New-Object System.Drawing.Bitmap $script:previewSpellPath } catch {}
  }
  return $null
}
function Get-AlphaAttrs([single]$a) {
  $cm = New-Object System.Drawing.Imaging.ColorMatrix
  $cm.Matrix33 = $a
  $ia = New-Object System.Drawing.Imaging.ImageAttributes
  $ia.SetColorMatrix($cm)
  return $ia
}

$form = New-Object System.Windows.Forms.Form
$form.Text = "lightlolhelper - appearance"
$form.Size = New-Object System.Drawing.Size(960, 760)
$form.StartPosition = "CenterScreen"
$form.TopMost = $true
$form.FormBorderStyle = "Sizable"
$form.MaximizeBox = $true
$form.AutoScroll = $true
$form.MinimumSize = New-Object System.Drawing.Size(420, 500)
# Own taskbar tab (with our AppUserModelID + icon from the top of this script),
# so minimizing goes to the taskbar and clicking the tab restores it normally.
$form.ShowInTaskbar = $true
$iconPath = @((Join-Path $PSScriptRoot "icon.ico"), (Join-Path $PSScriptRoot "..\assets\icon.ico")) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iconPath) { try { $form.Icon = New-Object System.Drawing.Icon $iconPath } catch {} }

function New-Group($text, $x, $y, $w, $h) {
  $g = New-Object System.Windows.Forms.GroupBox
  $g.Text = $text
  $g.Location = New-Object System.Drawing.Point($x, $y)
  $g.Size = New-Object System.Drawing.Size($w, $h)
  $form.Controls.Add($g)
  return $g
}

# ---------------------------------------------------------------------------
# Appearance (global panel: colours, opacity, font, size)
# ---------------------------------------------------------------------------
$grpLook = New-Group "Appearance" 12 8 446 312

$btnBg = New-Object System.Windows.Forms.Button
$btnBg.Text = "Background color"; $btnBg.Location = New-Object System.Drawing.Point(14, 26); $btnBg.Size = New-Object System.Drawing.Size(150, 28)
$btnBg.BackColor = To-Color $cfg.bg; $btnBg.ForeColor = [System.Drawing.Color]::White
$grpLook.Controls.Add($btnBg)
$btnFg = New-Object System.Windows.Forms.Button
$btnFg.Text = "Text color"; $btnFg.Location = New-Object System.Drawing.Point(170, 26); $btnFg.Size = New-Object System.Drawing.Size(150, 28)
$btnFg.BackColor = To-Color $cfg.fg; $btnFg.ForeColor = [System.Drawing.Color]::Black
$grpLook.Controls.Add($btnFg)
$btnDim = New-Object System.Windows.Forms.Button
$btnDim.Text = "Secondary text color"; $btnDim.Location = New-Object System.Drawing.Point(14, 62); $btnDim.Size = New-Object System.Drawing.Size(150, 28)
$btnDim.BackColor = To-Color $cfg.dim; $btnDim.ForeColor = [System.Drawing.Color]::Black
$grpLook.Controls.Add($btnDim)

$lblOpacity = New-Object System.Windows.Forms.Label
$lblOpacity.Location = New-Object System.Drawing.Point(14, 100); $lblOpacity.AutoSize = $true
$grpLook.Controls.Add($lblOpacity)
$tbOpacity = New-Object System.Windows.Forms.TrackBar
$tbOpacity.Minimum = 30; $tbOpacity.Maximum = 255
$tbOpacity.Value = [int]$cfg.opacity
$tbOpacity.Location = New-Object System.Drawing.Point(14, 118); $tbOpacity.Size = New-Object System.Drawing.Size(360, 36)
$tbOpacity.TickFrequency = 25
$grpLook.Controls.Add($tbOpacity)

$lblFont = New-Object System.Windows.Forms.Label
$lblFont.Location = New-Object System.Drawing.Point(14, 160); $lblFont.AutoSize = $true
$grpLook.Controls.Add($lblFont)
$tbFont = New-Object System.Windows.Forms.TrackBar
$tbFont.Minimum = 10; $tbFont.Maximum = 20
$tbFont.Value = [int]([math]::Round($cfg.fontScale * 10))
$tbFont.Location = New-Object System.Drawing.Point(14, 178); $tbFont.Size = New-Object System.Drawing.Size(360, 36)
$grpLook.Controls.Add($tbFont)

$lblFam = New-Object System.Windows.Forms.Label
$lblFam.Text = "Font"; $lblFam.Location = New-Object System.Drawing.Point(14, 226); $lblFam.AutoSize = $true
$grpLook.Controls.Add($lblFam)
$cbFont = New-Object System.Windows.Forms.ComboBox
$cbFont.DropDownStyle = "DropDownList"
$fontPresets = @('Segoe UI','Arial','Tahoma','Verdana','Trebuchet MS','Calibri','Candara','Consolas','Georgia','Bahnschrift')
foreach ($fp in $fontPresets) { [void]$cbFont.Items.Add($fp) }
if ($fontPresets -contains [string]$cfg.fontFamily) { $cbFont.SelectedItem = [string]$cfg.fontFamily } else { $cbFont.SelectedItem = 'Segoe UI' }
$cbFont.Location = New-Object System.Drawing.Point(170, 222); $cbFont.Size = New-Object System.Drawing.Size(160, 24)
$grpLook.Controls.Add($cbFont)

$lblW = New-Object System.Windows.Forms.Label
$lblW.Text = "Panel width (0 = auto)"; $lblW.Location = New-Object System.Drawing.Point(14, 254); $lblW.AutoSize = $true
$grpLook.Controls.Add($lblW)
$numW = New-Object System.Windows.Forms.NumericUpDown
$numW.Minimum = 0; $numW.Maximum = 1200; $numW.Value = [int][double]$cfg.boxW; $numW.Increment = 10
$numW.Location = New-Object System.Drawing.Point(200, 251); $numW.Size = New-Object System.Drawing.Size(80, 24)
$grpLook.Controls.Add($numW)
$lblH = New-Object System.Windows.Forms.Label
$lblH.Text = "Panel height (0 = auto)"; $lblH.Location = New-Object System.Drawing.Point(14, 282); $lblH.AutoSize = $true
$grpLook.Controls.Add($lblH)
$numH = New-Object System.Windows.Forms.NumericUpDown
$numH.Minimum = 0; $numH.Maximum = 900; $numH.Value = [int][double]$cfg.boxH; $numH.Increment = 10
$numH.Location = New-Object System.Drawing.Point(200, 279); $numH.Size = New-Object System.Drawing.Size(80, 24)
$grpLook.Controls.Add($numH)

# ---------------------------------------------------------------------------
# One box per panel row: check mark + its own live preview
# ---------------------------------------------------------------------------
$checks = @{}
$rowBoxes = @()
$rowDefs = @(
  @('cs_pm', 'csPm', 'CS per minute', 'CS / min', '8.0'),
  @('gold_pm', 'goldPm', 'Gold per minute', 'Gold / min', '176'),
  @('meta', 'meta', 'Level / time / champion', 'Level', '9  17:42  Vayne'),
  @('kda', 'kda', 'KDA', 'KDA', '3/1/2'),
  @('kp', 'kp', 'Kill participation', 'Kill participation', '71%'),
  @('gold_diff', 'goldDiff', 'Gold difference (items + CS estimate)', 'Gold diff (est)', '+3.3k')
)
$ry = 8
foreach ($rd in $rowDefs) {
  $box = New-Group $rd[2] 470 $ry 446 58
  $cb = New-Object System.Windows.Forms.CheckBox
  $cb.Text = "Show"; $cb.Checked = [bool]$cfg[$rd[1]]; $cb.AutoSize = $true
  $cb.Location = New-Object System.Drawing.Point(10, 24)
  $box.Controls.Add($cb)
  $checks[$rd[1]] = $cb

  $pv = New-Object System.Windows.Forms.Panel
  $pv.Location = New-Object System.Drawing.Point(128, 17); $pv.Size = New-Object System.Drawing.Size(310, 28)
  $pv.BorderStyle = "FixedSingle"
  $box.Controls.Add($pv)
  $ll = New-Object System.Windows.Forms.Label
  $ll.AutoSize = $true; $ll.Location = New-Object System.Drawing.Point(4, 6)
  $ll.Text = $rd[3]
  $pv.Controls.Add($ll)
  $vv = New-Object System.Windows.Forms.Label
  $vv.AutoSize = $false; $vv.Size = New-Object System.Drawing.Size(120, 20)
  $vv.TextAlign = "MiddleRight"; $vv.Location = New-Object System.Drawing.Point(184, 3)
  $vv.Text = $rd[4]
  $pv.Controls.Add($vv)
  $rowBoxes += ,@($rd[1], $pv, $ll, $vv)
  $ry += 62
}

# ---------------------------------------------------------------------------
# Minimap ghosts box
# ---------------------------------------------------------------------------
$grpGhosts = New-Group "Minimap ghosts" 470 ($ry + 4) 446 142
$cbGhosts = New-Object System.Windows.Forms.CheckBox
$cbGhosts.Text = "Show ghost markers"; $cbGhosts.Checked = [bool]$cfg.ghosts; $cbGhosts.AutoSize = $true
$cbGhosts.Location = New-Object System.Drawing.Point(10, 22)
$grpGhosts.Controls.Add($cbGhosts)
$checks['ghosts'] = $cbGhosts
$ghostPv = New-Object System.Windows.Forms.Panel
$ghostPv.Location = New-Object System.Drawing.Point(252, 12); $ghostPv.Size = New-Object System.Drawing.Size(184, 62)
$ghostPv.BorderStyle = "FixedSingle"
$grpGhosts.Controls.Add($ghostPv)
$ghostPv.Add_Paint({
  param($s, $e)
  if (-not $ghostPv.Visible) { return }
  $g = $e.Graphics
  $alphaG = [double]$tbGhostOpacity.Value / 255.0
  $behind = $script:previewBehind
  # In-game a ghost is the champion icon clipped into a circle + gold age text,
  # rendered with the ghost opacity as the window's constant alpha.
  $img = Get-PreviewChampIcon
  if ($img) {
    $clip = New-Object System.Drawing.Drawing2D.GraphicsPath
    $clip.AddEllipse(10, 16, 30, 30)
    $g.SetClip($clip)
    $ia = Get-AlphaAttrs ([single]$alphaG)
    $dest = New-Object System.Drawing.Rectangle 10, 16, 30, 30
    $g.DrawImage($img, $dest, 0, 0, $img.Width, $img.Height, [System.Drawing.GraphicsUnit]::Pixel, $ia)
    $ia.Dispose()
    $g.ResetClip()
    $clip.Dispose()
  } else {
    $ring = Blend-Color @(200, 220, 255) $alphaG $behind
    $pen = New-Object System.Drawing.Pen $ring, 2
    $g.DrawEllipse($pen, 14, 20, 22, 22)
    $pen.Dispose()
  }
  $txt = Blend-Color @(247, 196, 70) $alphaG $behind
  $brush = New-Object System.Drawing.SolidBrush $txt
  $fscale = [double]$tbFont.Value / 10.0
  $fsz = [single]([Math]::Max(6.0, [Math]::Min(14.0, 9.0 * (0.5 + 0.5 * $fscale))))
  $fam = if ($cbFont.SelectedItem) { [string]$cbFont.SelectedItem } else { 'Segoe UI' }
  $font = New-Object System.Drawing.Font $fam, $fsz, ([System.Drawing.FontStyle]::Bold)
  $g.DrawString('3s', $font, $brush, 46, [single](16 + (30 - $fsz * 1.4) / 2))
  $font.Dispose(); $brush.Dispose()
})
$lblGhostOpacity = New-Object System.Windows.Forms.Label
$lblGhostOpacity.Location = New-Object System.Drawing.Point(10, 72); $lblGhostOpacity.AutoSize = $true
$grpGhosts.Controls.Add($lblGhostOpacity)
$tbGhostOpacity = New-Object System.Windows.Forms.TrackBar
$tbGhostOpacity.Minimum = 30; $tbGhostOpacity.Maximum = 255
$tbGhostOpacity.Value = [int]$cfg.ghostOpacity
$tbGhostOpacity.Location = New-Object System.Drawing.Point(10, 90); $tbGhostOpacity.Size = New-Object System.Drawing.Size(360, 36)
$tbGhostOpacity.TickFrequency = 25
$grpGhosts.Controls.Add($tbGhostOpacity)

# ---------------------------------------------------------------------------
# Spell timer strip box: check mark, own opacity, own text colour, own preview
# ---------------------------------------------------------------------------
$grpSpells = New-Group "Spell timers" 12 330 446 300
$cbSpells = New-Object System.Windows.Forms.CheckBox
$cbSpells.Text = "Show spell timer buttons"; $cbSpells.Checked = [bool]$cfg.spellTimers; $cbSpells.AutoSize = $true
$cbSpells.Location = New-Object System.Drawing.Point(10, 22)
$grpSpells.Controls.Add($cbSpells)
$checks['spellTimers'] = $cbSpells

$spellPv = New-Object System.Windows.Forms.Panel
$spellPv.Location = New-Object System.Drawing.Point(252, 14); $spellPv.Size = New-Object System.Drawing.Size(184, 62)
$spellPv.BorderStyle = "FixedSingle"
$grpSpells.Controls.Add($spellPv)
$spellPv.Add_Paint({
  param($s, $e)
  if (-not $spellPv.Visible) { return }
  $g = $e.Graphics
  $alphaSpell = [double]$tbSpellOpacity.Value / 255.0
  $behind = $script:previewBehind
  $rowAmber = Blend-Color @(196, 120, 32) $alphaSpell $behind
  $rowSlate = Blend-Color @(44, 62, 88) $alphaSpell $behind
  $fgText = Blend-Color $cfg.spellFg $alphaSpell $behind
  $champImg = Get-PreviewChampIcon
  $spellImg = Get-PreviewSpellIcon
  # Two sample buttons like the in-game strip: running (amber) with
  # champion + spell icons and countdown, idle (slate) with icons only.
  $rows = @(
    @(3, 26, $rowAmber, '4:32'),
    @(32, 26, $rowSlate, '')
  )
  $fscale = [double]$tbFont.Value / 10.0
  $fsz = [single]([Math]::Max(6.0, [Math]::Min(12.0, 8.5 * (0.5 + 0.5 * $fscale))))
  $fam = if ($cbFont.SelectedItem) { [string]$cbFont.SelectedItem } else { 'Segoe UI' }
  $font = New-Object System.Drawing.Font $fam, $fsz, ([System.Drawing.FontStyle]::Bold)
  foreach ($r in $rows) {
    $ry0 = $r[0]; $rh = $r[1]
    $b = New-Object System.Drawing.SolidBrush $r[2]
    $g.FillRectangle($b, 4, $ry0, 176, $rh)
    $b.Dispose()
    $iy = $ry0 + [int](($rh - 22) / 2)
    $ia = Get-AlphaAttrs ([single]$alphaSpell)
    if ($champImg) { $g.DrawImage($champImg, (New-Object System.Drawing.Rectangle 8, $iy, 22, 22), 0, 0, $champImg.Width, $champImg.Height, [System.Drawing.GraphicsUnit]::Pixel, $ia) }
    if ($spellImg) { $g.DrawImage($spellImg, (New-Object System.Drawing.Rectangle 33, $iy, 22, 22), 0, 0, $spellImg.Width, $spellImg.Height, [System.Drawing.GraphicsUnit]::Pixel, $ia) }
    $ia.Dispose()
    if ($r[3] -ne '') {
      $tb = New-Object System.Drawing.SolidBrush $fgText
      $ty = $ry0 + [single]((($rh - $font.Height) / 2))
      $g.DrawString($r[3], $font, $tb, 66, $ty)
      $tb.Dispose()
    }
  }
  $font.Dispose()
})

$lblSpellOpacity = New-Object System.Windows.Forms.Label
$lblSpellOpacity.Location = New-Object System.Drawing.Point(10, 92); $lblSpellOpacity.AutoSize = $true
$grpSpells.Controls.Add($lblSpellOpacity)
$tbSpellOpacity = New-Object System.Windows.Forms.TrackBar
$tbSpellOpacity.Minimum = 30; $tbSpellOpacity.Maximum = 255
$tbSpellOpacity.Value = [int]$cfg.spellOpacity
$tbSpellOpacity.Location = New-Object System.Drawing.Point(10, 110); $tbSpellOpacity.Size = New-Object System.Drawing.Size(360, 36)
$tbSpellOpacity.TickFrequency = 25
$grpSpells.Controls.Add($tbSpellOpacity)

$lblSpellSize = New-Object System.Windows.Forms.Label
$lblSpellSize.Location = New-Object System.Drawing.Point(10, 152); $lblSpellSize.AutoSize = $true
$grpSpells.Controls.Add($lblSpellSize)
$tbSpellSize = New-Object System.Windows.Forms.TrackBar
$tbSpellSize.Minimum = 50; $tbSpellSize.Maximum = 200
$tbSpellSize.Value = [int]([math]::Round([double]$cfg.spellScale * 100))
$tbSpellSize.Location = New-Object System.Drawing.Point(10, 170); $tbSpellSize.Size = New-Object System.Drawing.Size(360, 36)
$tbSpellSize.TickFrequency = 25
$grpSpells.Controls.Add($tbSpellSize)

$btnSpellFg = New-Object System.Windows.Forms.Button
$btnSpellFg.Text = "Countdown text color"; $btnSpellFg.Location = New-Object System.Drawing.Point(10, 220); $btnSpellFg.Size = New-Object System.Drawing.Size(170, 28)
$btnSpellFg.BackColor = To-Color $cfg.spellFg; $btnSpellFg.ForeColor = [System.Drawing.Color]::Black
$grpSpells.Controls.Add($btnSpellFg)
$lblSpellNote = New-Object System.Windows.Forms.Label
$lblSpellNote.Text = "Strip only. Drag strip to move; drag its corner to resize."; $lblSpellNote.Location = New-Object System.Drawing.Point(10, 252); $lblSpellNote.AutoSize = $true
$grpSpells.Controls.Add($lblSpellNote)

$cbChatOcr = New-Object System.Windows.Forms.CheckBox
$cbChatOcr.Text = "Chat OCR (auto-start timers from chat spell lines)"; $cbChatOcr.Checked = [bool]$cfg.chatOcr; $cbChatOcr.AutoSize = $true
$cbChatOcr.Location = New-Object System.Drawing.Point(10, 276)
$grpSpells.Controls.Add($cbChatOcr)
$checks['chatOcr'] = $cbChatOcr

# ---------------------------------------------------------------------------
# Live preview update
# ---------------------------------------------------------------------------
function Update-Preview {
  $alpha = [double]$tbOpacity.Value / 255.0
  $alphaSpell = [double]$tbSpellOpacity.Value / 255.0
  $behind = $script:previewBehind
  # Row preview font follows the Font size slider (clamped so rows never clip).
  $fscale = [double]$tbFont.Value / 10.0
  $pvFam = if ($cbFont.SelectedItem) { [string]$cbFont.SelectedItem } else { 'Segoe UI' }
  $rowPt = [single]([Math]::Max(6.0, [Math]::Min(11.0, 8.0 * (0.6 + 0.4 * $fscale))))
  $fkey = "$pvFam|$rowPt"
  if ($script:rowFontKey -ne $fkey) {
    if ($script:rowFont) { try { $script:rowFont.Dispose() } catch {} }
    $script:rowFont = New-Object System.Drawing.Font $pvFam, $rowPt, ([System.Drawing.FontStyle]::Regular)
    $script:rowFontKey = $fkey
  }
  $lblOpacity.Text = "Opacity: $([int]$tbOpacity.Value) (30-255)"
  $lblFont.Text = ("Font size: {0:N1}x" -f ($tbFont.Value / 10.0))
  $lblGhostOpacity.Text = "Ghost opacity: $([int]$tbGhostOpacity.Value) (30-255)"
  $lblSpellOpacity.Text = "Strip opacity: $([int]$tbSpellOpacity.Value) (30-255)"
  $lblSpellSize.Text = ("Strip size: {0:N2}x (0.50-2.00)" -f ($tbSpellSize.Value / 100.0))
  $pvBg = Blend-Color $cfg.bg $alpha $behind
  foreach ($rb in $rowBoxes) {
    $on = [bool]$checks[$rb[0]].Checked
    $rb[1].Visible = $on
    if ($on) {
      $rb[1].BackColor = $pvBg
      $rb[2].Font = $script:rowFont
      $rb[3].Font = $script:rowFont
      $rb[2].ForeColor = Blend-Color $cfg.dim $alpha $behind
      $rb[3].ForeColor = Blend-Color $cfg.fg $alpha $behind
    }
  }
  $onG = [bool]$cbGhosts.Checked
  $ghostPv.Visible = $onG
  if ($onG) {
    $ghostPv.BackColor = Blend-Color $cfg.bg $alpha $behind
    $ghostPv.Invalidate()
  }
  $onS = [bool]$cbSpells.Checked
  $spellPv.Visible = $onS
  if ($onS) {
    $spellPv.BackColor = Blend-Color $cfg.bg $alphaSpell $behind
    $spellPv.Invalidate()
  }
}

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
$btnSpellFg.Add_Click({ Pick-Color 'spellFg' $btnSpellFg })

$tbOpacity.Add_ValueChanged({ Update-Preview })
$tbFont.Add_ValueChanged({ Update-Preview })
$tbSpellOpacity.Add_ValueChanged({ Update-Preview })
$tbGhostOpacity.Add_ValueChanged({ Update-Preview })
$tbSpellSize.Add_ValueChanged({ Update-Preview })
$cbFont.Add_SelectedIndexChanged({ Update-Preview })
foreach ($k in $checks.Keys) { $checks[$k].Add_CheckedChanged({ Update-Preview }) }

# ---------------------------------------------------------------------------
# Buttons
# ---------------------------------------------------------------------------
$by = 330 + 300 + 14
$btnSave = New-Object System.Windows.Forms.Button
$btnSave.Text = "Save & apply"; $btnSave.Location = New-Object System.Drawing.Point(16, $by); $btnSave.Size = New-Object System.Drawing.Size(130, 30)
$form.Controls.Add($btnSave)
$btnReset = New-Object System.Windows.Forms.Button
$btnReset.Text = "Reset defaults"; $btnReset.Location = New-Object System.Drawing.Point(156, $by); $btnReset.Size = New-Object System.Drawing.Size(130, 30)
$form.Controls.Add($btnReset)
$btnUpdate = New-Object System.Windows.Forms.Button
$btnUpdate.Text = "Check for updates"; $btnUpdate.Location = New-Object System.Drawing.Point(296, $by); $btnUpdate.Size = New-Object System.Drawing.Size(140, 30)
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
  $cfg['spellOpacity'] = [int]$tbSpellOpacity.Value
  $cfg['ghostOpacity'] = [int]$tbGhostOpacity.Value
  $cfg['spellScale'] = [math]::Round($tbSpellSize.Value / 100.0, 2)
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
    ghostOpacity = [int]$tbGhostOpacity.Value
    spellTimers = [bool]$checks['spellTimers'].Checked
    spellOpacity = [int]$tbSpellOpacity.Value
    spellFg = @([int]$cfg.spellFg[0], [int]$cfg.spellFg[1], [int]$cfg.spellFg[2])
    spellScale = [double]$cfg.spellScale
    chatOcr = [bool]$checks['chatOcr'].Checked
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
  $cfg['spellFg'] = @(238, 244, 250)
  $tbOpacity.Value = 230; $tbFont.Value = 10; $tbSpellOpacity.Value = 230; $tbSpellSize.Value = 100; $tbGhostOpacity.Value = 255
  $cfg['fontFamily'] = 'Segoe UI'; $cbFont.SelectedItem = 'Segoe UI'
  $cfg['boxW'] = 0; $cfg['boxH'] = 0
  $numW.Value = 0; $numH.Value = 0
  foreach ($k in $checks.Keys) { $checks[$k].Checked = $true }
  $btnBg.BackColor = To-Color $cfg.bg; $btnFg.BackColor = To-Color $cfg.fg; $btnDim.BackColor = To-Color $cfg.dim
  $btnSpellFg.BackColor = To-Color $cfg.spellFg
  Update-Preview
})

Update-Preview
[void]$form.ShowDialog()
