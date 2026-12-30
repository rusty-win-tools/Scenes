use crate::{
    pictures::{self, RECOVERY, Recovery},
    scene::{Desktop, Scene, Status, Style, winner},
};
use anyhow::{Context, Result, bail, ensure};
use std::path::Path;

pub trait Wallpaper {
    fn read(&self) -> Result<Status>;
    fn set_color(&self, color: [u8; 3]) -> Result<()>;
    fn set_style(&self, style: Style) -> Result<()>;
    fn set_image(&self, id: &str, path: &Path) -> Result<()>;
    fn settle(&self);
}

pub enum Action {
    Manual(Scene),
    Scheduled {
        profiles: Vec<Scene>,
        index: usize,
        first: bool,
    },
    Restore(Recovery),
}

fn paint(api: &impl Wallpaper, goal: &Desktop, rollback: bool) -> Result<Status> {
    let mut issues = vec![];
    let mut check = |result: Result<()>| -> Result<()> {
        if let Err(e) = result {
            if !rollback {
                return Err(e);
            }
            issues.push(format!("{e:#}"));
        }
        Ok(())
    };
    check(api.set_color(goal.color).context("Background color"))?;
    check(api.set_style(goal.style).context("Wallpaper layout"))?;
    for (i, screen) in goal.screens.iter().enumerate() {
        check(
            api.set_image(&screen.id, &screen.wallpaper)
                .with_context(|| screen.label(i)),
        )?;
    }
    ensure!(issues.is_empty(), "{}", issues.join("; "));
    for _ in 0..3 {
        api.settle();
        let status = api.read()?;
        if status.desktop == *goal {
            return Ok(status);
        }
    }
    bail!("Windows did not confirm the requested pictures, color and layout.")
}

pub fn commit(
    api: &impl Wallpaper,
    expected: &Desktop,
    desired: &Desktop,
    approved: impl FnOnce(&Status) -> bool,
    checkpoint: impl FnOnce() -> Result<Desktop>,
) -> Result<Status> {
    expected.validate()?;
    desired.validate()?;
    ensure!(expected.same_screens(desired), "Display IDs changed.");
    let current = api.read()?;
    ensure!(
        current.desktop == *expected,
        "The desktop changed since review. Refresh and try again."
    );
    ensure!(
        approved(&current),
        "A different schedule rule is now active. Review the schedule."
    );
    if desired == expected {
        return Ok(current);
    }
    let previous = checkpoint().context("Could not prepare rollback; nothing was changed")?;
    previous.validate()?;
    ensure!(
        previous.same_screens(expected),
        "Restore point does not cover every target display."
    );
    match paint(api, desired, false) {
        Ok(status) => Ok(status),
        Err(error) => {
            let restored = api.read().and_then(|now| {
                if now.desktop == *expected {
                    return Ok(false);
                }
                // A partial write can temporarily leave a monitor with no picture.
                ensure!(
                    now.desktop.blocked.is_none() && previous.same_screens(&now.desktop),
                    "The display set or wallpaper mode changed during the operation."
                );
                paint(api, &previous, true).map(|_| true)
            });
            match restored {
                Ok(false) => bail!("Apply failed: {error:#}. The previous desktop is unchanged."),
                Ok(true) => bail!(
                    "Apply failed: {error:#}. Previous pictures and settings restored from local copies."
                ),
                Err(e) => bail!(
                    "Apply failed: {error:#}. Rollback not confirmed: {e:#}. Check Windows and the Recovery page."
                ),
            }
        }
    }
}

pub fn run(api: &impl Wallpaper, dir: &Path, expected: &Desktop, action: Action) -> Result<Status> {
    let (desired, replace_point) = match &action {
        Action::Manual(scene) => (scene.plan(expected)?, true),
        Action::Scheduled {
            profiles,
            index,
            first,
        } => (profiles[*index].plan(expected)?, *first),
        Action::Restore(point) => (point.plan(dir, expected, true)?, false),
    };
    ensure!(
        api.read()?.desktop == *expected,
        "Desktop changed. Refresh and review before applying."
    );
    let point = Recovery::capture(dir, expected).context("Cannot secure the previous desktop")?;
    let fallback = point.plan(dir, expected, false)?;
    match &action {
        Action::Manual(scene) => pictures::verify(scene, expected)?,
        Action::Scheduled {
            profiles, index, ..
        } => pictures::verify(&profiles[*index], expected)?,
        Action::Restore(_) => {}
    }
    commit(
        api,
        expected,
        &desired,
        |status| match &action {
            Action::Scheduled {
                profiles, index, ..
            } => winner(profiles, status.at, status) == Some(*index),
            _ => true,
        },
        || {
            if replace_point {
                pictures::save(&dir.join(RECOVERY), &point)?;
            }
            Ok(fallback)
        },
    )
}
