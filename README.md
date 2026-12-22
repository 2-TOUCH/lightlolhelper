# LightLoLHelper

<img src="docs/screenshots/icon.png" alt="LightLoLHelper icon" width="96" align="right">

A very lightweight League of Legends overlay (Rust, Win32 GDI, ~20 MB RAM):
a compact CS/min, Gold/min and Kill participation panel plus minimap
"last seen" enemy champion ghost markers.

## Screenshots

![Overlay panel in a live game](docs/screenshots/panel.png)

![Settings window](docs/screenshots/settings.png)

| App icon |
| --- |
| ![Icon](docs/screenshots/icon.png) |

## Features

- Panel with CS/min, Gold/min, Kill participation (all rows optional; uniform font).
- Exact CS via a small pixel reader of the in-game HUD (API creep score is
  floored to the nearest 10, so the pixel value overrides it when sane).
- Minimap last-seen ghosts: enemy champion portraits shown at their last
  position after 3 s out of sight, removed when seen again, on death, or after
  30 s. Detection uses colour correlation plus the red enemy-icon ring.
- Gear button on the panel opens the settings window (colors, opacity, font
  size, panel width/height, which rows to show, optional auto-borderless).
- Panel is draggable (drag anywhere) and resizable (drag the bottom-right
  corner); position and size are saved in `%APPDATA%\lightlolhelper`.
- Single instance; logging to `%APPDATA%\lightlolhelper\logs`.

## Requirements

- Windows 10/11 x64.
- League of Legends in **Borderless** mode — required for any external overlay
  to draw over the game. The app enforces this automatically: while the game is
  not running it rewrites `WindowMode` to borderless in `game.cfg` (a backup is
  kept in `%APPDATA%\lightlolhelper\game.cfg.bak`), and the installer sets it
  during install.

## Install (Windows)

1. Download [LightLoLHelper-Setup-1.0.2.exe](https://github.com/2-TOUCH/lightlolhelper/releases/download/v1.0.2/LightLoLHelper-Setup-1.0.2.exe)
   from the [Releases page](https://github.com/2-TOUCH/lightlolhelper/releases) and run it
   (if SmartScreen warns because it is unsigned: More info → Run anyway).
2. In the setup dialog pick your option — **Pin LightLoLHelper to the taskbar** —
   then click Install and accept the administrator prompt. It installs for all
   users to `C:\Program Files\LightLoLHelper`, sets League of Legends to
   Borderless mode, creates a Public Desktop shortcut and an all-users Start
   Menu entry (so Windows Search finds it), adds an entry in Settings → Apps,
   and starts the overlay. (Windows 11 blocks installers from
   pinning to the taskbar programmatically; to pin it yourself, right-click
   **LOL Helper** in the Start Menu → Pin to taskbar. The settings window
   has no taskbar button because it is hosted by PowerShell.)
3. Uninstall from Settings → Apps (LightLoLHelper → Uninstall) or run
   `uninstall.ps1` in the installed folder (add `-RemoveSettings` to delete
   `%APPDATA%\lightlolhelper` too).

Portable alternative: [LightLoLHelper-1.0.2-win64.zip](https://github.com/2-TOUCH/lightlolhelper/releases/download/v1.0.2/LightLoLHelper-1.0.2-win64.zip)
— unzip and run `install.bat` (same result, no single exe).

## Run

1. Start `lightlolhelper.exe` (settings window opens with it and closes when
   the overlay exits).
2. Start a League game. The panel appears while the game window is focused and
   hides otherwise.
3. Configure from the settings window (gear button on the panel).

## Updates

The app has a visible taskbar button ("LOL Helper") — clicking it opens the
settings window, right-click Close quits the overlay. **Settings → Check for
updates** (or the automatic check shortly after launch, skipped during a game)
queries the latest GitHub release and, if newer, downloads the setup exe and
launches it to update in place. (Automatic checking requires the GitHub
repository to be public; for a private repo set `GITHUB_TOKEN` in the
environment.)

## macOS

LightLoLHelper is Windows-only: the overlay is built on Win32 GDI, layered
windows and Windows job objects, and League of Legends does not run natively on
macOS. There is no macOS build or installer; Linux/Steam Deck support is not
provided either.

## Riot compliance

This app does **not** inject code, hook DirectX, or read game memory. It only
uses Riot's official local Live Client Data API (`https://127.0.0.1:2999`) and
captures its own screen pixels for the CS counter and minimap. It is a
third-party application and is not endorsed by Riot Games.

## Build

- Rust toolchain targeting `x86_64-pc-windows-gnu` (windres needed for the
  version resource) and `cargo build --release`.
- `powershell -File tools\make-dist.ps1` creates the plain `dist\LightLoLHelper\` folder.
- `powershell -File tools\make-release.ps1` builds `release\LightLoLHelper-1.0.2-win64.zip`
  (ready-to-install) and `release\LightLoLHelper-1.0.2-source.zip`.
- `powershell -File tools\make-installer.ps1` builds the single-file installer
  `release\LightLoLHelper-Setup-1.0.2.exe` (embeds the app + settings + uninstaller).
- Release assets are built locally with these scripts and uploaded with
  `gh release upload`.

## Known limitations

- Exclusive fullscreen games cannot be overlaid by external windows.
- Minimap detection depends on the minimap size/scale configured in game; it
  reads `MinimapScale`/`FlipMiniMap` from `game.cfg`.
- The settings window is a PowerShell WinForms script shipped next to the exe.
