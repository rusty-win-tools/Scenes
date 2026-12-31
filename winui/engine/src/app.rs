use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat};
use rusty_scenes_engine::{
    apply::{self, Action, Wallpaper},
    native::with_shell,
    pictures::{self, Recovery},
    scene::{self, Desktop, Scene, Status},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Cursor,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use windows::{
    Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
        },
        System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    },
    core::HSTRING,
};

struct Review {
    expected: Desktop,
    desired: Desktop,
    previous: Option<Recovery>,
    action: Action,
}

struct ScheduleSession {
    session: scene::Session,
    recovery: Option<Recovery>,
}

#[derive(Default)]
pub struct Engine {
    lock: Option<fs::File>,
    library: Vec<Scene>,
    review: Option<Review>,
    revision: u64,
    pending_schedule: Option<ScheduleSession>,
    active: Option<ScheduleSession>,
}

fn local_picture(path: &str) -> Result<()> {
    let bytes = path.as_bytes();
    ensure!(
        bytes.len() > 3
            && bytes[0].is_ascii_alphabetic()
            && &bytes[1..3] == b":\\"
            && path.encode_utf16().count() < 32767
            && !path[3..].contains([':', '/', '*', '?', '"', '<', '>', '|'])
            && !path.chars().any(char::is_control)
            && path[3..]
                .split('\\')
                .all(|s| !s.is_empty() && !s.ends_with(['.', ' '])),
        "Choose an absolute path on a local drive."
    );
    let source = Path::new(path);
    ensure!(
        source
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "bmp"
            )),
        "Choose a single JPEG, PNG or BMP picture."
    );
    ensure!(
        matches!(
            unsafe { GetDriveTypeW(&HSTRING::from(&path[..3])) },
            DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_RAMDISK
        ),
        "Choose a local drive."
    );
    for part in source.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta =
            fs::symlink_metadata(part).context("This picture or folder isn't accessible.")?;
        ensure!(
            meta.file_attributes()
                & (FILE_ATTRIBUTE_REPARSE_POINT
                    | FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN)
                    .0
                == 0,
            "Select the local picture itself, not a link, placeholder or redirected folder."
        );
        ensure!(
            if part == source {
                meta.is_file()
            } else {
                meta.is_dir()
            },
            "Choose a regular image file."
        );
    }
    Ok(())
}

fn local_sources(scene: &Scene, desktop: &Desktop) -> Result<()> {
    for screen in &desktop.screens {
        let image = scene
            .image(&screen.id)
            .context("No picture for this display.")?;
        local_picture(image.path.to_str().context("Unsupported picture path.")?)?;
    }
    Ok(())
}

fn preview_input(request: &Value) -> Result<Value> {
    let inputs: Vec<String> = serde_json::from_value(request["inputs"].clone())?;
    let [path] = inputs.as_slice() else {
        bail!("Choose one picture for the selected display or default.");
    };
    preview(path, request["digest"].as_str())
}

fn preview(path: &str, expected: Option<&str>) -> Result<Value> {
    local_picture(path)?;
    let image = pictures::preview(path.into())?;
    ensure!(
        expected.is_none_or(|hash| hash == image.photo.digest),
        "This picture has changed. Choose the file again to verify the new image."
    );
    let thumb = DynamicImage::ImageRgba8(image.bitmap).thumbnail(540, 380);
    let mut png = Cursor::new(Vec::new());
    thumb.write_to(&mut png, ImageFormat::Png)?;
    Ok(json!({"photo":image.photo,"size":image.size,"png":STANDARD.encode(png.into_inner())}))
}

fn position(profiles: &[Scene], r: &Value) -> Result<usize> {
    let name = r["name"].as_str().context("Choose a scene first.")?;
    profiles
        .iter()
        .position(|s| s.name == name)
        .context("Scene not found. Refresh your library.")
}

fn edit(profiles: &mut Vec<Scene>, r: &Value) -> Result<()> {
    match r["op"].as_str() {
        Some("save") => {
            let mut draft: Scene = serde_json::from_value(r["scene"].clone())?;
            draft.name = draft.name.trim().into();
            draft.validate()?;
            ensure!(
                !draft.name.contains(char::is_control),
                "Use a single line for the name."
            );
            let old = if r["name"].is_null() {
                None
            } else {
                Some(position(profiles, r)?)
            };
            ensure!(
                profiles
                    .iter()
                    .enumerate()
                    .all(|(i, s)| Some(i) == old
                        || s.name.to_lowercase() != draft.name.to_lowercase()),
                "That scene name is already in use."
            );
            if let Some(i) = old {
                profiles[i] = draft;
            } else {
                profiles.push(draft);
            }
        }
        Some("remove") => {
            profiles.remove(position(profiles, r)?);
        }
        Some(op @ ("up" | "down")) => {
            let from = position(profiles, r)?;
            let to = if op == "up" {
                from.saturating_sub(1)
            } else {
                (from + 1).min(profiles.len() - 1)
            };
            profiles.swap(from, to);
        }
        _ => bail!("Unknown scene edit."),
    }
    Ok(())
}

fn schedule(profiles: &[Scene], status: &Status) -> Value {
    let changes: Vec<_> = scene::upcoming(profiles, status)
        .into_iter()
        .take(6)
        .map(|(time, i)| json!({"time":time.label(),"name":i.map(|n|&profiles[n].name)}))
        .collect();
    let rules: Vec<_> = profiles
        .iter()
        .map(|s| s.rule.label(Some(&status.desktop)))
        .collect();
    let matches: Vec<_> = profiles
        .iter()
        .map(|s| s.rule.active(status.at, status))
        .collect();
    json!({"time":status.at.label(),"power":status.power,"rules":rules,"changes":changes,
        "matches":matches,"winner":scene::winner(profiles,status.at,status).map(|i|&profiles[i].name)})
}

fn plans(profiles: &[Scene], desktop: &Desktop) -> Result<Vec<Value>> {
    let rules: Vec<_> = profiles
        .iter()
        .filter(|s| s.rule.enabled)
        .map(|s| {
            let goal = s.plan(desktop)?;
            Ok(json!({"name":s.name,"rule":s.rule.label(Some(desktop)),"desktop":goal}))
        })
        .collect::<Result<_>>()?;
    ensure!(
        !rules.is_empty(),
        "Enable and save at least one weekly rule first."
    );
    Ok(rules)
}

fn next_action(
    session: &mut scene::Session,
    profiles: &[Scene],
    status: &Status,
) -> Result<Option<usize>> {
    status.desktop.validate()?;
    let Some(index) = session.transition(profiles, status)? else {
        return Ok(None);
    };
    Ok((profiles[index].plan(&status.desktop)? != status.desktop).then_some(index))
}

impl Engine {
    fn summary(&mut self, dir: &Path) -> Result<Value> {
        self.review = None;
        self.pending_schedule = None;
        self.revision += 1;
        self.library = pictures::library(dir)?;
        let point = Recovery::load(dir);
        let status = with_shell(|api| api.read());
        let desktop = status.as_ref().ok().map(|s| &s.desktop);
        let blocked = status
            .as_ref()
            .map_err(|e| format!("{e:#}"))
            .and_then(|s| s.desktop.validate().map_err(|e| format!("{e:#}")))
            .err();
        Ok(
            json!({"revision":self.revision,"profiles":self.library,"desktop":desktop,"blocked":blocked,
            "schedule":status.as_ref().ok().map(|s|schedule(&self.library,s)),
            "point":point.as_ref().ok().and_then(|p|p.as_ref()).map(|p|&p.original),
            "recoveryError":point.err().map(|e|format!("{e:#}"))}),
        )
    }

    fn prepare(&mut self, dir: &Path, r: &Value) -> Result<Value> {
        self.review = None;
        let expected = with_shell(|api| api.read())?.desktop;
        expected.validate()?;
        let previous = Recovery::load(dir).context("Cannot verify the current recovery point.")?;
        let (action, desired) = if r["restore"] == true {
            let point = previous.as_ref().context("There is no recovery point.")?;
            (
                Action::Restore(point.clone()),
                point.plan(dir, &expected, true)?,
            )
        } else {
            let scene = self.library[position(&self.library, r)?].clone();
            let desired = scene.plan(&expected)?;
            local_sources(&scene, &expected)?;
            pictures::verify(&scene, &expected)?;
            (Action::Manual(scene), desired)
        };
        self.revision += 1;
        let view = json!({"revision":self.revision,"desired":desired,"same":expected==desired});
        self.review = Some(Review {
            expected,
            desired,
            previous,
            action,
        });
        Ok(view)
    }

    fn review_schedule(&mut self, dir: &Path) -> Result<Value> {
        let status = with_shell(|api| api.read())?;
        status.desktop.validate()?;
        let rules = plans(&self.library, &status.desktop)?;
        let recovery = Recovery::load(dir).context("Cannot verify the current recovery point.")?;
        for scene in self.library.iter().filter(|s| s.rule.enabled) {
            local_sources(scene, &status.desktop)?;
            pictures::verify(scene, &status.desktop)
                .with_context(|| format!("Verify pictures in {}", scene.name))?;
        }
        self.review = None;
        self.revision += 1;
        self.pending_schedule = Some(ScheduleSession {
            session: scene::Session::new(status.desktop.clone()),
            recovery,
        });
        Ok(
            json!({"revision":self.revision,"rules":rules,"schedule":schedule(&self.library,&status)}),
        )
    }

    fn tick(&mut self, r: &Value, starting: bool) -> Result<Value> {
        // Take before every check so a read, verification or apply error disarms
        // the session. Only a successful tick restores it in memory.
        let mut running = if starting {
            ensure!(self.active.is_none(), "The schedule is already active.");
            self.pending_schedule
                .take()
                .context("Review the schedule first.")?
        } else {
            self.active
                .take()
                .context("The schedule is paused. Review the rules again.")?
        };
        ensure!(
            r["revision"].as_u64() == Some(self.revision),
            "The schedule review has changed."
        );
        let dir = crate::data_dir()?;
        ensure!(
            pictures::library(&dir)? == self.library,
            "Saved rules changed outside Scenes."
        );
        ensure!(
            serde_json::to_vec(&running.recovery)? == serde_json::to_vec(&Recovery::load(&dir)?)?,
            "The recovery point changed outside Scenes."
        );
        let mut status = with_shell(|api| api.read())?;
        let changed = next_action(&mut running.session, &self.library, &status)?;
        if let Some(index) = changed {
            local_sources(&self.library[index], &status.desktop)?;
            let action = Action::Scheduled {
                profiles: self.library.clone(),
                index,
                first: !running.session.has_point,
            };
            status = with_shell(|api| apply::run(api, &dir, &running.session.expected, action))?;
            running.session.expected = status.desktop.clone();
            running.session.has_point = true;
            running.recovery = Recovery::load(&dir)?;
        }
        let view = json!({"revision":self.revision,"profiles":self.library,"desktop":status.desktop,"blocked":null,
            "schedule":schedule(&self.library,&status),
            "point":running.recovery.as_ref().map(|p|&p.original),"recoveryError":null,
            "applied":changed.map(|i|&self.library[i].name)});
        self.active = Some(running);
        Ok(view)
    }

    pub fn handle(&mut self, r: &Value) -> Result<Value> {
        let op = r["op"].as_str().context("Choose a Scenes command.")?;
        match op {
            "pauseSchedule" => {
                self.active = None;
                self.pending_schedule = None;
                return Ok(Value::Null);
            }
            "startSchedule" | "scheduleTick" => return self.tick(r, op == "startSchedule"),
            _ => {}
        }
        ensure!(
            self.active.is_none(),
            "Pause the schedule before editing, refreshing, or restoring."
        );
        if op == "preview" {
            return preview_input(r);
        }
        let dir = crate::data_dir()?;
        if self.lock.is_none() {
            self.lock = Some(
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(dir.join("session.lock"))
                    .context(
                        "Cannot open the Scenes profile. Close any other Scenes preview first.",
                    )?,
            );
        }
        if op == "load" {
            return self.summary(&dir);
        }
        ensure!(
            r["revision"].as_u64() == Some(self.revision),
            "This preview has changed. Refresh and try again."
        );
        ensure!(
            self.library == pictures::library(&dir)?,
            "Scenes changed on disk. Refresh before continuing."
        );
        match op {
            "context" => {
                let status = with_shell(|api| api.read())?;
                let blocked = status
                    .desktop
                    .validate()
                    .err()
                    .map(|err| format!("{err:#}"));
                return Ok(
                    json!({"schedule":schedule(&self.library,&status),"desktop":status.desktop,"blocked":blocked}),
                );
            }
            "reviewSchedule" => return self.review_schedule(&dir),
            "prepare" => return self.prepare(&dir, r),
            "cancel" => {
                self.review = None;
                self.pending_schedule = None;
                return Ok(Value::Null);
            }
            "apply" => {
                let plan = self
                    .review
                    .take()
                    .context("Review the saved scene first.")?;
                ensure!(
                    serde_json::to_vec(&plan.previous)?
                        == serde_json::to_vec(&Recovery::load(&dir)?)?,
                    "The recovery point changed since review. Refresh before applying."
                );
                if let Action::Restore(point) = &plan.action {
                    ensure!(
                        point.plan(&dir, &plan.expected, true)? == plan.desired,
                        "Recovery picture locations changed. Review again."
                    );
                } else if let Action::Manual(scene) = &plan.action {
                    local_sources(scene, &plan.expected)?;
                }
                with_shell(|api| apply::run(api, &dir, &plan.expected, plan.action))?;
            }
            _ => {
                let mut next = self.library.clone();
                edit(&mut next, r)?;
                pictures::save(&dir.join(pictures::LIBRARY), &next)?;
            }
        }
        self.summary(&dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_scenes_engine::scene::{LocalTime, Photo, Rule, Screen, Style};

    fn profile(name: &str) -> Scene {
        Scene {
            name: name.into(),
            base: Some(Photo {
                path: "day.png".into(),
                digest: "0".repeat(64),
            }),
            rule: Rule {
                enabled: true,
                start: 1320,
                end: 360,
                days: [false, false, false, false, false, false, true],
                ..Rule::default()
            },
            ..Scene::default()
        }
    }

    fn monday_morning() -> Status {
        Status {
            at: LocalTime {
                day: 0,
                minute: 359,
            },
            power: None,
            desktop: Desktop {
                style: Style::Fill,
                color: [30, 50, 60],
                blocked: None,
                screens: vec![Screen {
                    id: "wide".into(),
                    x: 0,
                    y: 0,
                    width: 1200,
                    height: 600,
                    wallpaper: "old.png".into(),
                }],
            },
        }
    }

    #[test]
    fn session_only_acts_on_transitions_and_stops_on_external_edits() {
        let mut status = monday_morning();
        let profiles = vec![profile("Blue")];
        let mut session = scene::Session::new(status.desktop.clone());
        assert_eq!(
            next_action(&mut session, &profiles, &status).unwrap(),
            Some(0)
        );
        assert!(
            next_action(&mut session, &profiles, &status)
                .unwrap()
                .is_none()
        );
        status.at.minute = 360;
        assert!(
            next_action(&mut session, &profiles, &status)
                .unwrap()
                .is_none()
        );
        status.at.minute = 359;
        assert_eq!(
            next_action(&mut session, &profiles, &status).unwrap(),
            Some(0)
        );
        status.desktop.screens[0].x = 12;
        assert!(next_action(&mut session, &profiles, &status).is_err());
        assert!(plans(&[], &status.desktop).is_err());
    }

    #[test]
    fn unapproved_and_stale_ticks_never_reach_the_desktop() {
        let mut engine = Engine::default();
        for op in ["startSchedule", "scheduleTick"] {
            assert!(engine.handle(&json!({"op":op,"revision":0})).is_err());
        }
        engine.active = Some(ScheduleSession {
            session: scene::Session::new(monday_morning().desktop),
            recovery: None,
        });
        assert!(engine.handle(&json!({"op":"save"})).is_err());
        assert!(
            engine
                .handle(&json!({"op":"scheduleTick","revision":4}))
                .is_err()
        );
        assert!(engine.active.is_none());
    }

    #[test]
    fn a_handoff_is_exactly_one_local_picture() {
        for inputs in [
            json!([]),
            json!(["a", "b"]),
            json!([r"\\remote\a.jpg"]),
            json!([r"C:\p\..\a.jpg"]),
            json!([r"C:\a.txt"]),
            json!([r"C:\a.jpg:other.png"]),
        ] {
            assert!(preview_input(&json!({"inputs":inputs})).is_err());
        }
    }

    #[test]
    fn priority_moves_change_the_overnight_winner_not_the_images() {
        let status = monday_morning();
        let mut profiles = vec![profile("Blue"), profile("Gold")];
        assert_eq!(schedule(&profiles, &status)["winner"], "Blue");
        edit(&mut profiles, &json!({"op":"up","name":"Gold"})).unwrap();
        let next = schedule(&profiles, &status);
        assert_eq!(next["winner"], "Gold");
        assert_eq!(next["matches"], json!([true, true]));
        assert_eq!(next["changes"][0]["time"], "Mon 06:00");
        assert!(next["changes"][0]["name"].is_null());
        assert_eq!(
            profiles[0].plan(&status.desktop).unwrap().screens[0].wallpaper,
            Path::new("day.png")
        );
    }

    #[test]
    fn saving_a_duplicate_or_unknown_selection_cannot_replace_a_scene() {
        let mut list = vec![profile("Desk")];
        for name in [Value::Null, json!("Absent")] {
            assert!(
                edit(
                    &mut list,
                    &json!({"op":"save","name":name,"scene":profile(" desk ")})
                )
                .is_err()
            );
            assert_eq!(list, vec![profile("Desk")]);
        }
    }

    #[test]
    fn verified_handoff_and_two_winners_restore_the_original_after_source_loss() -> Result<()> {
        use std::{cell::RefCell, path::PathBuf};

        struct Files(PathBuf);
        impl Drop for Files {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        struct FakeDesktop(RefCell<Status>);
        impl Wallpaper for FakeDesktop {
            fn read(&self) -> Result<Status> {
                Ok(self.0.borrow().clone())
            }
            fn set_color(&self, color: [u8; 3]) -> Result<()> {
                self.0.borrow_mut().desktop.color = color;
                Ok(())
            }
            fn set_style(&self, style: Style) -> Result<()> {
                self.0.borrow_mut().desktop.style = style;
                Ok(())
            }
            fn set_image(&self, id: &str, path: &Path) -> Result<()> {
                let mut now = self.0.borrow_mut();
                let screen = &mut now.desktop.screens[0];
                ensure!(id == screen.id, "Wrong display.");
                screen.wallpaper = path.to_path_buf();
                Ok(())
            }
            fn settle(&self) {}
        }

        let folder = std::env::current_dir()?.join(format!(".scene-engine-{}", std::process::id()));
        fs::create_dir(&folder)?;
        let files = Files(folder);
        let image = |width: u32| -> Result<Photo> {
            let path = files.0.join(format!("picture{width}.png"));
            DynamicImage::new_rgb8(width, 8).save(&path)?;
            let data = preview_input(&json!({"inputs":[path]}))?;
            assert_eq!(data["size"], json!([width, 8]));
            Ok(serde_json::from_value(data["photo"].clone())?)
        };
        let original = image(5)?;
        let mut now = monday_morning();
        now.desktop.screens[0].wallpaper = original.path.clone();
        let before = now.desktop.clone();
        let fake = FakeDesktop(RefCell::new(now));
        let mut profiles = vec![profile("Blue"), profile("Gold")];
        for (i, scene) in profiles.iter_mut().enumerate() {
            scene.base = Some(image(10 + i as u32)?);
            scene.rule.days = [true; 7];
            scene.rule.start = if i == 0 { 0 } else { 600 };
            scene.rule.end = if i == 0 { 600 } else { 0 };
        }
        for index in 0..2 {
            fake.0.borrow_mut().at.minute = if index == 0 { 300 } else { 720 };
            let current = fake.read()?.desktop;
            local_sources(&profiles[index], &current)?;
            let outcome = apply::run(
                &fake,
                &files.0,
                &current,
                Action::Scheduled {
                    profiles: profiles.clone(),
                    index,
                    first: index == 0,
                },
            )?;
            assert_eq!(outcome.desktop, profiles[index].plan(&current)?);
        }
        let point = Recovery::load(&files.0)?.unwrap();
        assert_eq!(point.original, before);
        fs::remove_file(original.path)?;
        let current = fake.read()?.desktop;
        let restored = apply::run(&fake, &files.0, &current, Action::Restore(point))?;
        let backup = &restored.desktop.screens[0].wallpaper;
        assert_ne!(backup, &before.screens[0].wallpaper);
        assert_eq!(
            pictures::preview(backup.clone())?.photo.digest,
            original.digest
        );
        fs::write(backup, b"broken")?;
        assert!(preview_input(&json!({"inputs":[backup]})).is_err());
        Ok(())
    }
}
