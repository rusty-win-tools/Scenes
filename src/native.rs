use crate::{
    apply::Wallpaper,
    scene::{Desktop, LocalTime, Power, Screen, Status, Style},
};
use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, thread, time::Duration};
use windows::{
    Win32::{
        Foundation::COLORREF,
        System::{
            Com::*,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            SystemInformation::GetLocalTime,
        },
        UI::Shell::*,
    },
    core::{HSTRING, PWSTR},
};

pub struct Windows(IDesktopWallpaper);

pub fn with_shell<T>(run: impl FnOnce(&Windows) -> Result<T>) -> Result<T> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)
            .context("Windows desktop wallpaper controls unavailable")
            .and_then(|api| run(&Windows(api)));
        CoUninitialize();
        result
    }
}

fn take_string(value: PWSTR) -> Result<String> {
    if value.is_null() {
        return Ok(String::new());
    }
    unsafe {
        let text = value.to_string();
        CoTaskMemFree(Some(value.0.cast()));
        Ok(text?)
    }
}

impl Wallpaper for Windows {
    fn read(&self) -> Result<Status> {
        let api = &self.0;
        unsafe {
            let state = api.GetStatus()?;
            let blocked = if state.contains(DSS_DISABLED_BY_REMOTE_SESSION) {
                Some("Wallpaper changes are unavailable in this remote session.".into())
            } else if state.contains(DSS_SLIDESHOW) {
                Some("Slideshow detected. Choose a static Picture in Windows first.".into())
            } else {
                None
            };
            let style = match api.GetPosition()? {
                DWPOS_CENTER => Style::Center,
                DWPOS_TILE => Style::Tile,
                DWPOS_STRETCH => Style::Stretch,
                DWPOS_FIT => Style::Fit,
                DWPOS_FILL => Style::Fill,
                DWPOS_SPAN => Style::Span,
                _ => bail!("Windows reported an unsupported wallpaper layout."),
            };
            let [red, green, blue, _] = api.GetBackgroundColor()?.0.to_le_bytes();
            let mut screens = vec![];
            for index in 0..api.GetMonitorDevicePathCount()? {
                let id = take_string(api.GetMonitorDevicePathAt(index)?)?;
                ensure!(!id.is_empty(), "Windows reported a display without an ID.");
                let monitor = HSTRING::from(&id);
                let rect = api.GetMonitorRECT(&monitor)?;
                // Windows also enumerates old, disconnected paths with an empty rectangle.
                if rect.right <= rect.left || rect.bottom <= rect.top {
                    continue;
                }
                let wallpaper = take_string(api.GetWallpaper(&monitor)?)?.into();
                screens.push(Screen {
                    id,
                    x: rect.left,
                    y: rect.top,
                    width: rect.right.abs_diff(rect.left),
                    height: rect.bottom.abs_diff(rect.top),
                    wallpaper,
                });
            }
            ensure!(
                !screens.is_empty(),
                "Windows did not report a connected desktop display."
            );
            screens.sort_by_key(|s| (s.x != 0 || s.y != 0, s.x, s.y));
            let desktop = Desktop {
                screens,
                style,
                color: [red, green, blue],
                blocked,
            };
            let t = GetLocalTime();
            let at = LocalTime {
                day: (usize::from(t.wDayOfWeek) + 6) % 7,
                minute: t.wHour * 60 + t.wMinute,
            };
            let mut battery = SYSTEM_POWER_STATUS::default();
            let power = GetSystemPowerStatus(&mut battery)
                .ok()
                .and(match battery.ACLineStatus {
                    0 => Some(Power::Battery),
                    1 => Some(Power::Plugged),
                    _ => None,
                });
            Ok(Status { desktop, at, power })
        }
    }

    fn set_color(&self, [red, green, blue]: [u8; 3]) -> Result<()> {
        unsafe {
            self.0
                .SetBackgroundColor(COLORREF(u32::from_le_bytes([red, green, blue, 0])))?;
        }
        Ok(())
    }

    fn set_style(&self, style: Style) -> Result<()> {
        let position = match style {
            Style::Center => DWPOS_CENTER,
            Style::Tile => DWPOS_TILE,
            Style::Stretch => DWPOS_STRETCH,
            Style::Fit => DWPOS_FIT,
            Style::Fill => DWPOS_FILL,
            Style::Span => bail!("Spanning wallpapers are not supported."),
        };
        unsafe {
            self.0.SetPosition(position)?;
        }
        Ok(())
    }

    fn set_image(&self, id: &str, path: &Path) -> Result<()> {
        let path = path.to_str().context("Invalid picture path")?;
        ensure!(
            !id.is_empty() && !path.is_empty() && !path.contains('\0'),
            "Missing display or picture."
        );
        unsafe {
            self.0
                .SetWallpaper(&HSTRING::from(id), &HSTRING::from(path))?;
        }
        Ok(())
    }

    fn settle(&self) {
        thread::sleep(Duration::from_millis(200));
    }
}
