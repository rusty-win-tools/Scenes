<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Scenes: Match desktop backgrounds and themes to context"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Scenes</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Scenes/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Scenes/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Scenes/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Scenes/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#make-and-apply-a-scene">Make and apply a scene</a> &middot; <a href="#privacy-and-shortcuts">Shortcuts</a> &middot; <a href="#build-and-test">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Scenes/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Compose static Windows wallpapers for a desk, preview them on the current display layout, and choose when to use them. A scene combines a default picture, optional per-monitor pictures, a background color, a layout and an optional weekly rule. It is not a Windows theme pack.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Scenes/releases/latest/download/Scenes-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Scenes/releases/latest/download/Scenes-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Scenes/releases/latest/download/Scenes-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Scenes/releases/latest/download/Scenes-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Scenes** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Scenes.exe`. Keep `rusty-scenes-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Scenes.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Scenes-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Scenes/releases/latest/download/SHA256SUMS.txt) from the same release.

## Make and apply a scene

1. In **Studio**, choose **New**, enter a name and **Choose picture…**, or drop one image into the window. The initial assignment is the default for all displays.
2. Select a display in the preview or assignment list to give it another picture. **Use default** removes that override. Assignments follow Windows monitor device IDs, not screen numbers; the primary is shown first. Offline overrides are kept until removed. An unfamiliar display uses the default.
3. Compare **Fill** (crop), **Fit** (letterbox), **Center** (original size) and **Stretch**. The preview uses thumbnails on the current Windows display rectangles. Fit and Center can reveal the background color. Windows handles final cropping, color, orientation, transparency and scaling; the preview is approximate.
4. Optionally enable a weekly rule. **Save scene** creates or updates the selected profile; use **New** for a different profile. Selecting, saving, deleting or previewing a scene does **not** change Windows.
5. For a manual change, select the saved profile, choose **Apply…**, review the picture paths, layout and color, then confirm. This applies to **all connected displays** regardless of the rule. Windows has one global wallpaper layout and background color.

## Schedule

Choose start days, a local start and end time, an optional power condition and an optional display condition (one, several or a particular connected display). Click a time field to type a number or drag to adjust it. Start is inclusive and end exclusive. For example, Friday 22:00–06:00 ends on Saturday morning. Equal times mean 24 hours from the selected start day. Unknown power status does not match an AC- or battery-only rule.

**Schedule** previews the next six changes over the coming week using the current power and display context. **Move up/down** sets priority: the first matching saved rule wins. If none matches, the existing wallpaper stays. Manual-only scenes never participate.

Automation starts **paused every launch**. Choose **Start schedule…** and approve the listed rules and pictures for this session. The current winner can apply immediately; subsequent changes occur when the winning rule changes or becomes active again. The app checks the Windows local clock and context about every 15 seconds while its window processes updates. Sleep, minimization, a modal dialog or a busy worker can delay checks. On resume it evaluates the current time, not missed intervals. There is no background service, startup entry or Task Scheduler job.

Pause before editing or restoring. An external wallpaper, display arrangement or monitor-set change, failed apply or failed context check pauses automation for review. After docking or undocking, refresh and approve the new setup. **Pause schedule** and closing Scenes leave the wallpaper in place.

## Compatibility and recovery

- Windows 10/11 desktop with `IDesktopWallpaper` available. Start with **Settings → Personalization → Background → Picture** on every connected monitor. Select a local, readable static wallpaper first if needed. Solid-color-only backgrounds, Span, active slideshows, remote restrictions and managed or disabled desktops are unsupported. Do not use with Spotlight: Windows may expose it as an ordinary picture, and Scenes cannot preserve or restore the rotating service.
- Local JPEG, PNG and BMP files, up to 64 MiB, 40 megapixels and 16,384 pixels per side. Use a local drive letter, not a network path or cloud-only placeholder. Keep original files available. The image is decoded and checked against its saved SHA-256 fingerprint before use. If you replace it, select the updated file again and save. Press **F5** to reload display information and previews.
- Before a change, Scenes checks the reviewed desktop, prepares verified copies of the previous pictures, and rechecks the desktop and any applicable rule. A manual change or the first change in a schedule session replaces the persistent recovery point. Later scheduled changes preserve that pre-session point.
- **Recovery → Review restore…** applies the previous pictures, color and layout to the same set of connected monitor IDs, even if reordered. It prefers unchanged originals and uses local backup copies for missing or changed originals. The current desktop must also be a supported, readable picture setup so it can be backed up. Reconnect the saved displays or set a valid static Picture before retrying.
- Windows changes are not atomic. Scenes reads back the result, attempts rollback from local copies on a partial failure, and reports unconfirmed results. Policies, unsupported files or an intervening display change can prevent rollback. Check Windows Settings if verification fails. No registry edits, icon rearrangement, lock-screen changes, accent-color changes or system theme switches.

## Privacy and shortcuts

`%LOCALAPPDATA%\Rusty\Scenes.WinUI` stores `scenes.json` (names, file paths, fingerprints, monitor IDs and rules), `recovery.json`, local picture copies in `recovery-images`, appearance and a session lock. Files are not encrypted. Backups are shared by content; older copies may remain after changing scenes or deleting profiles. They are not automatically deleted because Windows may still use one. To clear all recovery data, first set a picture outside that folder in Windows, close Scenes, then remove `recovery.json` and `recovery-images` only if you no longer need recovery. If settings are damaged, preserve and move the affected JSON file while Scenes is closed.

No account, network service, uploads or desktop capture. **Ctrl+N** new · **Ctrl+O** choose picture · **Ctrl+S** save in Studio · **F5** refresh · **Ctrl+B** compact sidebar · **Esc** dismiss a dialog. Light/dark sidebar controls affect this app only.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Scenes.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Scenes.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyScenes.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Scenes.exe` in the build output. Keep `rusty-scenes-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build and test

Use stable Rust MSVC, Visual Studio C++ build tools and the Windows SDK (`rc.exe`). The classic app uses the vendored `pulse_ui` (eframe/egui), `rfd` for file selection, `image` for local decoding and the `windows` crate for native controls.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

Use `-Architecture x64` or `-Architecture arm64` with matching toolchains. The release script writes to `dist`. Tests use generated picture files, clock and display fixtures, and a fake wallpaper adapter, never the live Windows desktop.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
