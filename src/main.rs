#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apply;
mod native;
mod pages;
mod pictures;
mod scene;
mod studio;
#[cfg(test)]
mod tests;

use anyhow::Result;
use apply::{Action, Wallpaper};
use pictures::{Preview, Recovery};
use pulse_ui::{Latest, Shell, eframe, egui::*};
use scene::{Photo, Scene, Session, Status};
use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use studio::{Picture, Previews};

fn main() {
    pulse_ui::run("Scenes", |cc, shell| Scenes::new(shell, &cc.egui_ctx));
}

enum Prompt {
    Discard(Option<usize>),
    Close,
    Delete,
    Apply,
    Arm,
    Restore,
}

enum Job {
    Inspect,
    Load(Photo),
    Choose(Option<String>),
    Change(String),
}

impl Job {
    fn label(&self) -> &'static str {
        match self {
            Self::Inspect => "Reading displays…",
            Self::Load(_) => "Loading preview…",
            Self::Choose(_) => "Selecting and checking picture…",
            Self::Change(_) => "Preparing recovery and verifying wallpaper…",
        }
    }
}

enum Output {
    Desktop(Status),
    Image(Option<Preview>),
}

struct Scenes {
    shell: Shell,
    page: usize,
    saved: Vec<Scene>,
    selected: Option<usize>,
    draft: Scene,
    slot: Option<String>,
    previews: Previews,
    status: Option<Status>,
    due: Instant,
    session: Option<Session>,
    point: Option<Recovery>,
    job: Option<Job>,
    worker: Arc<Latest<Result<Output>>>,
    prompt: Option<Prompt>,
    storage_error: Option<String>,
    alert: Option<String>,
}

impl Scenes {
    fn new(shell: Shell, ctx: &Context) -> Self {
        let mut app = Self {
            shell,
            page: 0,
            saved: vec![],
            selected: None,
            draft: Scene::default(),
            slot: None,
            previews: Previews::new(),
            status: None,
            due: Instant::now(),
            session: None,
            point: None,
            job: None,
            worker: Latest::new(ctx),
            prompt: None,
            storage_error: None,
            alert: None,
        };
        match pictures::library(&app.shell.dir) {
            Ok(saved) => {
                app.saved = saved;
                if !app.saved.is_empty() {
                    app.open(Some(0));
                }
            }
            Err(e) => app.storage_error = Some(format!("{}: {e:#}", pictures::LIBRARY)),
        }
        app.reload_point();
        app
    }

    fn reload_point(&mut self) {
        match Recovery::load(&self.shell.dir) {
            Ok(point) => self.point = point,
            Err(e) => self.storage_error = Some(format!("{}: {e:#}", pictures::RECOVERY)),
        }
    }

    fn dirty(&self) -> bool {
        self.selected.map_or_else(
            || self.draft != Scene::default(),
            |i| self.saved[i] != self.draft,
        )
    }

    fn open(&mut self, index: Option<usize>) {
        self.selected = index;
        self.draft = index.map(|i| self.saved[i].clone()).unwrap_or_default();
        self.page = 0;
        self.slot = None;
        self.previews.clear();
    }

    fn switch(&mut self, index: Option<usize>) {
        if self.dirty() {
            self.prompt = Some(Prompt::Discard(index));
        } else {
            self.open(index);
        }
    }

    fn persist(&mut self, list: Vec<Scene>, selected: Option<usize>) -> bool {
        if self.session.is_some() || self.storage_error.is_some() {
            return false;
        }
        match pictures::save(&self.shell.dir.join(pictures::LIBRARY), &list) {
            Ok(()) => {
                self.saved = list;
                self.selected = selected;
                self.alert = None;
                true
            }
            Err(e) => {
                self.alert = Some(format!("{e:#}"));
                false
            }
        }
    }

    fn save_scene(&mut self) {
        let mut draft = self.draft.clone();
        draft.name = draft.name.trim().to_owned();
        if let Err(e) = draft.validate() {
            self.alert = Some(e.to_string());
            return;
        }
        if self.saved.iter().enumerate().any(|(i, s)| {
            self.selected != Some(i) && s.name.to_lowercase() == draft.name.to_lowercase()
        }) {
            self.alert = Some("That name is already in use. Choose a different scene name.".into());
            return;
        }
        let mut list = self.saved.clone();
        let index = self.selected.unwrap_or(list.len());
        if let Some(item) = list.get_mut(index) {
            *item = draft.clone();
        } else {
            list.push(draft.clone());
        }
        if self.persist(list, Some(index)) {
            self.draft = draft;
            self.shell.notice("Scene saved. No desktop changes.");
        }
    }

    fn run(&mut self, job: Job, task: impl FnOnce() -> Result<Output> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        self.job = Some(job);
        let worker = Arc::clone(&self.worker);
        if let Err(e) = thread::Builder::new()
            .name("Scenes worker".into())
            .spawn(move || worker.post(task()))
        {
            self.job = None;
            self.session = None;
            self.alert = Some(e.to_string());
            self.due = Instant::now() + Duration::from_secs(15);
        }
    }

    fn choose(&mut self, source: Option<PathBuf>) {
        if self.session.is_some() || self.job.is_some() {
            return;
        }
        self.run(Job::Choose(self.slot.clone()), move || {
            let selected = source.or_else(|| {
                rfd::FileDialog::new()
                    .set_title("Choose a local picture")
                    .add_filter("Pictures", &["png", "jpg", "jpeg", "bmp"])
                    .pick_file()
            });
            Ok(Output::Image(selected.map(pictures::preview).transpose()?))
        });
    }

    fn change(&mut self, action: Action, title: String) {
        let Some(status) = &self.status else { return };
        let expected = status.desktop.clone();
        let dir = self.shell.dir.clone();
        self.alert = None;
        self.run(Job::Change(title), move || {
            native::with_shell(|api| apply::run(api, &dir, &expected, action)).map(Output::Desktop)
        });
    }

    fn receive(&mut self, ctx: &Context) {
        let Some(result) = self.worker.take() else {
            return;
        };
        let Some(job) = self.job.take() else { return };
        if matches!(job, Job::Change(_)) {
            self.reload_point();
        }
        match result {
            Err(e) => {
                if let Job::Load(photo) = job {
                    self.previews.insert(
                        photo.digest,
                        Err(format!("{}: {e:#}", photo.path.display())),
                    );
                    return;
                }
                let paused = self.session.take().is_some();
                self.alert = Some(format!(
                    "{}{e:#}",
                    if paused { "Schedule paused. " } else { "" }
                ));
                if !matches!(job, Job::Choose(_)) {
                    self.status = None;
                    self.due = Instant::now()
                        + if matches!(job, Job::Change(_)) {
                            Duration::ZERO
                        } else {
                            Duration::from_secs(15)
                        };
                }
            }
            Ok(Output::Desktop(status)) => {
                if let Job::Change(message) = job {
                    if let Some(session) = &mut self.session {
                        session.expected = status.desktop.clone();
                        session.has_point = true;
                    }
                    self.shell.notice(message);
                }
                if self
                    .slot
                    .as_ref()
                    .is_some_and(|id| status.desktop.screen(id).is_none())
                {
                    self.slot = None;
                }
                self.status = Some(status);
                self.due = Instant::now() + Duration::from_secs(15);
            }
            Ok(Output::Image(Some(preview))) => {
                match job {
                    Job::Load(expected) if expected != preview.photo => {
                        self.previews.insert(
                            expected.digest,
                            Err(format!(
                                "{} changed. Choose this picture again to approve it.",
                                expected.path.display()
                            )),
                        );
                        return;
                    }
                    Job::Choose(slot) => {
                        self.alert = None;
                        if let Some(id) = slot {
                            self.draft.overrides.insert(id, preview.photo.clone());
                        } else {
                            self.draft.base = Some(preview.photo.clone());
                        }
                    }
                    _ => {}
                }
                let bitmap = preview.bitmap;
                let pixels = ColorImage::from_rgba_unmultiplied(
                    [bitmap.width() as usize, bitmap.height() as usize],
                    bitmap.as_raw(),
                );
                let texture = ctx.load_texture("Scene preview", pixels, TextureOptions::LINEAR);
                self.previews.insert(
                    preview.photo.digest,
                    Ok(Picture {
                        texture,
                        size: preview.size,
                    }),
                );
            }
            Ok(Output::Image(None)) => {}
        }
    }

    fn schedule(&mut self) {
        let (Some(session), Some(status)) = (&mut self.session, &self.status) else {
            return;
        };
        match session.transition(&self.saved, status) {
            Ok(Some(index)) => {
                if self.saved[index]
                    .plan(&status.desktop)
                    .is_ok_and(|target| target == status.desktop)
                {
                    return;
                }
                let action = Action::Scheduled {
                    profiles: self.saved.clone(),
                    index,
                    first: !session.has_point,
                };
                self.change(
                    action,
                    format!("Scheduled scene verified: {}", self.saved[index].name),
                );
            }
            Ok(None) => {}
            Err(e) => {
                self.session = None;
                self.alert = Some(e.to_string());
            }
        }
    }

    fn tick(&mut self, ctx: &Context) {
        if self.job.is_some() || self.prompt.is_some() {
            return;
        }
        let wait = self.due.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            self.run(Job::Inspect, || {
                native::with_shell(|api| api.read()).map(Output::Desktop)
            });
            return;
        }
        ctx.request_repaint_after(wait);
        self.schedule();
        if self.job.is_none() && self.page == 0 {
            let photos = || {
                self.draft
                    .base
                    .iter()
                    .chain(self.draft.overrides.iter().filter_map(|(id, photo)| {
                        self.status.as_ref()?.desktop.screen(id).map(|_| photo)
                    }))
            };
            self.previews
                .retain(|digest, _| photos().any(|p| p.digest == *digest));
            if let Some(photo) = photos()
                .find(|p| !self.previews.contains_key(&p.digest))
                .cloned()
            {
                self.run(Job::Load(photo.clone()), move || {
                    pictures::preview(photo.path).map(|p| Output::Image(Some(p)))
                });
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.prompt.is_some() || matches!(self.job, Some(Job::Choose(_) | Job::Change(_))) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.previews.clear();
            self.due = Instant::now();
        }
        if self.page != 0 || self.session.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::N)) {
            self.switch(None);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S)) {
            self.save_scene();
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
            self.choose(None);
        } else {
            let files = pulse_ui::dropped(ctx);
            if files.len() > 1 {
                self.shell
                    .notice("Drop one picture onto the selected assignment at a time.");
            } else if let Some(path) = files.into_iter().next() {
                if self.job.is_some() {
                    self.shell
                        .notice("Please drop the picture again after loading finishes.");
                } else {
                    self.choose(Some(path));
                }
            }
        }
    }
}

impl eframe::App for Scenes {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing {
            if matches!(self.job, Some(Job::Change(_))) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.shell
                    .notice("Wait for the wallpaper check to finish, then close Scenes.");
            } else if self.dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.prompt = Some(Prompt::Close);
            }
        }
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e91b}", "Studio"),
                ("\u{e823}", "Schedule"),
                ("\u{e7a7}", "Recovery"),
            ],
            "Ctrl+O   Choose picture\nCtrl+S   Save scene\nF5   Refresh",
        );
        self.shortcuts(ctx);
        pulse_ui::body(self.shell.t).show(ctx, |ui| self.body(ui));
        self.dialog(ctx);
        if !closing {
            self.tick(ctx);
        }
        self.shell.finish(ctx);
    }
}
