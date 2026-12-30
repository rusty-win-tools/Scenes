![Rusty Scenes](docs/images/banner.svg)

# Rusty Scenes

Compose static Windows wallpapers for a desk, preview them on the current display layout, and choose when to use them. A scene combines a default picture, optional per-monitor pictures, a background color, a layout and an optional weekly rule. It is not a Windows theme pack.

[Download the latest Windows release](https://github.com/rusty-win-tools/Scenes/releases/latest) · Extract the ZIP and run `Scenes.exe` as your normal user.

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

`%LOCALAPPDATA%\Scenes` stores `scenes.json` (names, file paths, fingerprints, monitor IDs and rules), `recovery.json`, local picture copies in `recovery-images`, appearance and a session lock. Files are not encrypted. Backups are shared by content; older copies may remain after changing scenes or deleting profiles. They are not automatically deleted because Windows may still use one. To clear all recovery data, first set a picture outside that folder in Windows, close Scenes, then remove `recovery.json` and `recovery-images` only if you no longer need recovery. If settings are damaged, preserve and move the affected JSON file while Scenes is closed.

No account, network service, uploads or desktop capture. **Ctrl+N** new · **Ctrl+O** choose picture · **Ctrl+S** save in Studio · **F5** refresh · **Ctrl+B** compact sidebar · **Esc** dismiss a dialog. Light/dark sidebar controls affect this app only.

## Build and test

Use stable Rust MSVC, Visual Studio C++ build tools and the Windows SDK (`rc.exe`). The app uses the vendored `pulse_ui` (eframe/egui), `rfd` for file selection, `image` for local decoding and the `windows` crate for native controls.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

Use `-Architecture x64` or `-Architecture arm64` with matching toolchains. The release script writes to `dist`. Tests use generated picture files, clock and display fixtures, and a fake wallpaper adapter, never the live Windows desktop.
