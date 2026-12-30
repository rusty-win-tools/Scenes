use crate::{
    apply::{Wallpaper, commit},
    pictures::{self, Recovery},
    scene::*,
    studio::image_frame,
};
use anyhow::{Result, bail};
use image::{DynamicImage, ImageFormat};
use pulse_ui::egui::{Rect, pos2, vec2};
use std::{
    cell::{Cell, RefCell},
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

fn fixture() -> Status {
    let panel = |id: &str, x| Screen {
        id: id.into(),
        x,
        y: 0,
        width: 1600,
        height: 900,
        wallpaper: format!("{id}-previous.png").into(),
    };
    Status {
        at: LocalTime {
            day: 0,
            minute: 600,
        },
        power: Some(Power::Plugged),
        desktop: Desktop {
            screens: vec![panel("internal", 0), panel("wide", -1600)],
            style: Style::Center,
            color: [33, 66, 99],
            blocked: None,
        },
    }
}

fn scene(name: &str, start: u16, end: u16) -> Scene {
    let photo = |path: &str| Photo {
        path: path.into(),
        digest: "ab".repeat(32),
    };
    Scene {
        name: name.into(),
        base: Some(photo("blue.png")),
        overrides: [("wide".into(), photo("coast.jpg"))].into(),
        rule: Rule {
            enabled: true,
            start,
            end,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn sunday_overnight_belongs_to_its_start_day() {
    let mut rule = scene("Night", 22 * 60, 6 * 60).rule;
    rule.days.fill(false);
    rule.days[6] = true;
    let is_active = |day, minute| rule.active(LocalTime { day, minute }, &fixture());
    assert!(!is_active(6, 1319));
    assert!(is_active(6, 1320));
    assert!(is_active(0, 359));
    assert!(!is_active(0, 360));
    assert!(!is_active(6, 120));
    assert!(!is_active(0, 1320));
}

#[test]
fn all_day_window_runs_24_hours_not_two_calendar_days() {
    let mut rule = scene("Long", 480, 480).rule;
    rule.days.fill(false);
    rule.days[1] = true;
    let active = |day, minute| rule.active(LocalTime { day, minute }, &fixture());
    assert!(!active(1, 479));
    assert!(active(1, 480));
    assert!(active(2, 479));
    assert!(!active(2, 480));
}

#[test]
fn schedule_projects_winner_changes_not_hidden_lower_priority_edges() {
    let scenes = vec![
        scene("Call", 660, 780),
        scene("Work", 540, 750),
        scene("Afternoon", 780, 900),
    ];
    let s = fixture();
    assert_eq!(winner(&scenes, s.at, &s), Some(1));
    let upcoming = upcoming(&scenes, &s);
    assert_eq!(
        &upcoming[..4],
        &[
            (
                LocalTime {
                    day: 0,
                    minute: 660
                },
                Some(0)
            ),
            (
                LocalTime {
                    day: 0,
                    minute: 780
                },
                Some(2)
            ),
            (
                LocalTime {
                    day: 0,
                    minute: 900
                },
                None
            ),
            (
                LocalTime {
                    day: 1,
                    minute: 540
                },
                Some(1)
            ),
        ]
    );
}

#[test]
fn layout_and_ac_power_gate_the_rule_when_unknown_or_undocked() {
    let mut s = fixture();
    let mut rule = scene("Studio", 0, 0).rule;
    rule.setup = Setup::Connected("wide".into());
    rule.power = Some(Power::Plugged);
    assert!(rule.active(s.at, &s));
    s.power = None;
    assert!(!rule.active(s.at, &s));
    s.power = Some(Power::Plugged);
    s.desktop.screens.pop();
    assert!(!rule.active(s.at, &s));
    rule.setup = Setup::Single;
    assert!(rule.active(s.at, &s));
    rule.setup = Setup::Multiple;
    assert!(!rule.active(s.at, &s));
}

#[test]
fn session_applies_only_on_transition_and_never_fights_external_edits() {
    let mut s = fixture();
    let mut session = Session::new(s.desktop.clone());
    let scenes = [scene("Focus", 500, 700)];
    assert_eq!(session.transition(&scenes, &s).unwrap(), Some(0));
    assert_eq!(session.transition(&scenes, &s).unwrap(), None);
    s.at.minute = 700;
    assert_eq!(session.transition(&scenes, &s).unwrap(), None);
    s.at.minute = 601;
    assert_eq!(session.transition(&scenes, &s).unwrap(), Some(0));
    s.desktop.color[0] = 7;
    assert!(session.transition(&scenes, &s).is_err());
}

#[test]
fn per_display_assignment_and_restore_bind_to_id_not_order() {
    let old = fixture().desktop;
    let mut now = old.clone();
    now.screens.reverse();
    now.screens[0].x = 1600;
    let profile = scene("Sea", 0, 0);
    let applied = profile.plan(&now).unwrap();
    assert_eq!(applied.screens[0].wallpaper, Path::new("coast.jpg"));
    assert_eq!(applied.screens[1].wallpaper, Path::new("blue.png"));
    assert_eq!(old.restore_onto(&applied).unwrap(), now);
    now.screens[0].id = "new-model".into();
    assert_eq!(
        profile.plan(&now).unwrap().screens[0].wallpaper,
        Path::new("blue.png")
    );
    assert!(old.restore_onto(&now).is_err());
    now.screens.pop();
    assert!(old.restore_onto(&now).is_err());
}

struct FakeWindows {
    state: RefCell<Status>,
    writes: Cell<usize>,
    reject: Option<PathBuf>,
}

impl Wallpaper for FakeWindows {
    fn read(&self) -> Result<Status> {
        Ok(self.state.borrow().clone())
    }
    fn set_color(&self, color: [u8; 3]) -> Result<()> {
        self.writes.set(self.writes.get() + 1);
        self.state.borrow_mut().desktop.color = color;
        Ok(())
    }
    fn set_style(&self, style: Style) -> Result<()> {
        self.writes.set(self.writes.get() + 1);
        self.state.borrow_mut().desktop.style = style;
        Ok(())
    }
    fn set_image(&self, id: &str, path: &Path) -> Result<()> {
        self.writes.set(self.writes.get() + 1);
        if self.reject.as_deref() == Some(path) {
            bail!("Display rejected picture.");
        }
        self.state
            .borrow_mut()
            .desktop
            .screens
            .iter_mut()
            .find(|s| s.id == id)
            .unwrap()
            .wallpaper = path.into();
        Ok(())
    }
    fn settle(&self) {}
}

#[test]
fn failure_on_second_display_rolls_back_first_picture_and_global_settings() {
    let before = fixture().desktop;
    let target = scene("Sea", 0, 0).plan(&before).unwrap();
    let fake = FakeWindows {
        state: fixture().into(),
        writes: Cell::new(0),
        reject: Some("coast.jpg".into()),
    };
    let result = commit(&fake, &before, &target, |_| true, || Ok(before.clone()));
    assert!(result.unwrap_err().to_string().contains("restored"));
    assert_eq!(fake.read().unwrap().desktop, before);
}

#[test]
fn blocked_modes_changed_context_and_failed_checkpoint_issue_no_writes() {
    let mut before = fixture().desktop;
    let target = scene("Sea", 0, 0).plan(&before).unwrap();
    let fake = FakeWindows {
        state: fixture().into(),
        writes: Cell::new(0),
        reject: None,
    };
    assert!(commit(&fake, &before, &target, |_| false, || panic!()).is_err());
    assert!(commit(&fake, &before, &target, |_| true, || bail!("disk full")).is_err());
    fake.state.borrow_mut().desktop.screens.pop();
    assert!(commit(&fake, &before, &target, |_| true, || panic!()).is_err());
    before.style = Style::Span;
    assert!(before.validate().is_err());
    before.style = Style::Fill;
    before.blocked = Some("Slideshow".into());
    assert!(commit(&fake, &before, &target, |_| true, || panic!()).is_err());
    assert_eq!(fake.writes.get(), 0);
}

#[test]
fn fill_crops_fit_letterboxes_and_center_preserves_source_scale() {
    let area = Rect::from_min_max(pos2(0., 0.), pos2(160., 90.));
    let screen = vec2(1600., 900.);
    let source = vec2(800., 800.);
    let bounds = |mode| image_frame(mode, source, screen, area);
    assert_eq!(
        bounds(Style::Fill),
        Rect::from_min_max(pos2(0., -35.), pos2(160., 125.))
    );
    assert_eq!(
        bounds(Style::Fit),
        Rect::from_min_max(pos2(35., 0.), pos2(125., 90.))
    );
    assert_eq!(bounds(Style::Center).size(), vec2(80., 80.));
    assert_eq!(bounds(Style::Stretch), area);
}

struct Files(PathBuf);

impl Files {
    fn new(case: &str) -> Result<Self> {
        let folder = PathBuf::from(format!(".scene-{case}-{}", std::process::id()));
        fs::create_dir(&folder)?;
        Ok(Self(std::env::current_dir()?.join(folder)))
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn picture(path: &Path, width: u32) -> Result<()> {
    let mut bytes = Cursor::new(vec![]);
    DynamicImage::new_rgb8(width, 20).write_to(&mut bytes, ImageFormat::Png)?;
    fs::write(path, bytes.into_inner())?;
    Ok(())
}

#[test]
fn recovery_prefers_original_then_verified_backup_and_refuses_corruption() -> Result<()> {
    let files = Files::new("backup")?;
    let dir = files.0.clone();
    let original = dir.join("original.png");
    picture(&original, 32)?;
    let mut desk = fixture().desktop;
    for screen in &mut desk.screens {
        screen.wallpaper.clone_from(&original);
    }
    let point = Recovery::capture(&dir, &desk)?;
    pictures::save(&dir.join(pictures::RECOVERY), &point)?;
    let loaded = Recovery::load(&dir)?.unwrap();
    assert_eq!(loaded.plan(&dir, &desk, true)?, desk);
    fs::write(&original, b"changed")?;
    let recovered = loaded.plan(&dir, &desk, true)?;
    let path = &recovered.screens[0].wallpaper;
    assert_ne!(path, &original);
    assert_eq!(pictures::preview(path.clone())?.size, [32, 20]);
    fs::write(path, b"damaged")?;
    assert!(loaded.plan(&dir, &desk, true).is_err());
    Ok(())
}

#[test]
fn scheduled_transitions_keep_one_pre_session_recovery_point() -> Result<()> {
    use crate::apply::{Action, run};
    let files = Files::new("schedule")?;
    let dir = &files.0;
    let original = dir.join("original.png");
    picture(&original, 24)?;
    let mut status = fixture();
    for s in &mut status.desktop.screens {
        s.wallpaper.clone_from(&original);
    }
    let before = status.desktop.clone();
    let fake = FakeWindows {
        state: status.into(),
        writes: Cell::new(0),
        reject: None,
    };
    let mut profiles = vec![scene("Morning", 0, 660), scene("Evening", 660, 0)];
    for (i, s) in profiles.iter_mut().enumerate() {
        let path = dir.join(format!("{i}.png"));
        picture(&path, 30 + i as u32)?;
        s.base = Some(pictures::preview(path)?.photo);
        s.overrides.clear();
    }
    for index in 0..2 {
        let expected = fake.read()?.desktop;
        fake.state.borrow_mut().at.minute = if index == 0 { 600 } else { 720 };
        let action = Action::Scheduled {
            profiles: profiles.clone(),
            index,
            first: index == 0,
        };
        let applied = run(&fake, dir, &expected, action)?;
        assert_eq!(applied.desktop, profiles[index].plan(&expected)?);
    }
    let point = Recovery::load(dir)?.unwrap();
    assert_eq!(point.original, before);
    let restored = run(&fake, dir, &fake.read()?.desktop, Action::Restore(point))?;
    assert_eq!(restored.desktop, before);
    picture(&dir.join("0.png"), 64)?;
    let writes = fake.writes.get();
    assert!(run(&fake, dir, &before, Action::Manual(profiles.remove(0))).is_err());
    assert_eq!(fake.writes.get(), writes);
    Ok(())
}
