use crate::{
    Action, Job, Prompt, Scenes, Session,
    scene::{Desktop, Power, Style, upcoming, winner},
    studio,
};
use pulse_ui::{
    Palette,
    egui::{Button, ComboBox, Context, Label, RichText, ScrollArea, TextEdit, Ui},
};
use std::time::Instant;

impl Scenes {
    pub fn body(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let editable = self.session.is_none();
        let writable = self.storage_error.is_none();
        let ready = self.job.is_none();
        let available = !matches!(self.job, Some(Job::Change(_) | Job::Choose(_)));
        let dirty = self.dirty();
        pulse_ui::header(
            ui,
            ["Scene studio", "Schedule", "Recovery"][self.page],
            |ui| {
                if !editable {
                    if ui
                        .add_enabled(available, Button::new("Pause schedule"))
                        .clicked()
                    {
                        self.session = None;
                        self.shell
                            .notice("Schedule paused. Wallpaper stays in place.");
                    }
                    pulse_ui::badge(ui, t, "Automatic");
                } else if self.page == 0 {
                    let can_apply = ready
                        && writable
                        && !dirty
                        && self.selected.is_some()
                        && self.status.as_ref().is_some_and(|s| {
                            s.desktop.validate().is_ok()
                                && s.desktop.screens.iter().all(|screen| {
                                    self.draft
                                        .image(&screen.id)
                                        .and_then(|photo| self.previews.get(&photo.digest))
                                        .is_some_and(Result::is_ok)
                                })
                        });
                    ui.add_enabled_ui(can_apply, |ui| {
                        if pulse_ui::primary(ui, t, "Apply…")
                            .on_hover_text("Review connected displays before applying")
                            .clicked()
                        {
                            self.prompt = Some(Prompt::Apply);
                        }
                    });
                    if ui
                        .add_enabled(available && writable && dirty, Button::new("Save scene"))
                        .clicked()
                    {
                        self.save_scene();
                    }
                    if ui
                        .add_enabled(available, Button::new("New"))
                        .on_hover_text("Ctrl+N")
                        .clicked()
                    {
                        self.switch(None);
                    }
                } else if self.page == 1 {
                    let can_arm = writable
                        && ready
                        && !dirty
                        && self.saved.iter().any(|s| s.rule.enabled)
                        && self
                            .status
                            .as_ref()
                            .is_some_and(|s| s.desktop.validate().is_ok());
                    ui.add_enabled_ui(can_arm, |ui| {
                        if pulse_ui::primary(ui, t, "Start schedule…").clicked() {
                            self.prompt = Some(Prompt::Arm);
                        }
                    });
                }
            },
        );
        ui.horizontal_wrapped(|ui| {
            if let Some(job) = &self.job {
                ui.spinner();
                ui.label(pulse_ui::small(t, job.label()));
            } else {
                if ui
                    .button("Refresh")
                    .on_hover_text("Reload displays and previews  ·  F5")
                    .clicked()
                {
                    self.previews.clear();
                    self.due = Instant::now();
                }
                if let Some(s) = &self.status {
                    let power = match s.power {
                        Some(Power::Battery) => "Battery",
                        Some(Power::Plugged) => "AC power",
                        None => "Power unknown",
                    };
                    ui.label(pulse_ui::small(
                        t,
                        format!(
                            "{} local · {} display(s) · {power}",
                            s.at.label(),
                            s.desktop.screens.len()
                        ),
                    ));
                }
            }
            if editable {
                pulse_ui::badge(ui, t, "Schedule paused");
            }
        });
        ScrollArea::vertical().auto_shrink([false, false]).id_salt(("page", self.page)).show(ui, |ui| {
            if let Some(error) = &self.storage_error {
                ui.colored_label(t.danger, format!("Read-only. Check {} and reopen Scenes. {error}", self.shell.dir.display()));
            }
            if let Some(message) = &self.alert {
                ui.colored_label(t.danger, message);
                if ui.small_button("Dismiss").clicked() { self.alert = None; }
            }
            if let Some(status) = &self.status && let Err(e) = status.desktop.validate() {
                ui.colored_label(t.warning, format!("Preview only. {e}"));
            }
            if dirty {
                ui.label(pulse_ui::small(t, "Unsaved preview · save the scene in Studio before applying it or running schedules."));
            }
            ui.add_enabled_ui(available, |ui| match self.page {
                0 => self.studio(ui, t, editable),
                1 => self.agenda(ui, t),
                _ => self.recovery(ui, t),
            });
        });
    }

    fn studio(&mut self, ui: &mut Ui, t: Palette, editable: bool) {
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            if !self.saved.is_empty() {
                let selected = self
                    .selected
                    .map_or("New scene", |i| self.saved[i].name.as_str());
                ComboBox::from_id_salt("profiles")
                    .width(214.)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for (index, scene) in self.saved.iter().enumerate() {
                            if ui
                                .selectable_label(self.selected == Some(index), &scene.name)
                                .clicked()
                            {
                                open = Some(index);
                            }
                        }
                    });
            }
            ui.add_enabled(
                editable,
                TextEdit::singleline(&mut self.draft.name)
                    .hint_text("Name this scene")
                    .char_limit(60)
                    .desired_width(230.),
            );
            if ui
                .add_enabled(
                    editable && self.selected.is_some() && self.storage_error.is_none(),
                    Button::new("Delete…"),
                )
                .clicked()
            {
                self.prompt = Some(Prompt::Delete);
            }
        });
        if let Some(index) = open {
            self.switch(Some(index));
        }
        let desktop = self.status.as_ref().map(|s| &s.desktop);
        let mut choose = false;
        pulse_ui::panel(ui, t, |ui| {
            studio::preview(ui, t, &self.draft, desktop, &self.previews, &mut self.slot);
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let slot = self
                        .slot
                        .as_ref()
                        .and_then(|id| desktop?.screens.iter().position(|s| &s.id == id));
                    let selected = slot.map_or_else(
                        || "Default picture".to_string(),
                        |i| format!("Display {}", i + 1),
                    );
                    ui.add_enabled_ui(self.draft.base.is_some(), |ui| {
                        ComboBox::from_id_salt("assignment")
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.slot, None, "Default picture");
                                if let Some(d) = desktop {
                                    for (i, s) in d.screens.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.slot,
                                            Some(s.id.clone()),
                                            s.label(i),
                                        )
                                        .on_hover_text(&s.id);
                                    }
                                }
                            });
                    });
                    if ui
                        .add_enabled(self.job.is_none(), Button::new("Choose picture…"))
                        .on_hover_text("Ctrl+O")
                        .clicked()
                    {
                        choose = true;
                    }
                    if let Some(id) = &self.slot
                        && self.draft.overrides.contains_key(id)
                        && ui.button("Use default").clicked()
                    {
                        self.draft.overrides.remove(id);
                    }
                });
            });
            let image = self
                .slot
                .as_ref()
                .and_then(|id| self.draft.overrides.get(id))
                .or(self.draft.base.as_ref());
            if let Some(image) = image {
                let path = image.path.display().to_string();
                let description = match self.previews.get(&image.digest) {
                    Some(Ok(p)) => format!("{}×{} · {path}", p.size[0], p.size[1]),
                    _ => path.clone(),
                };
                ui.add(Label::new(pulse_ui::small(t, description)).truncate())
                    .on_hover_text(path);
            }
            if self.draft.base.is_some() {
                ui.label(pulse_ui::small(t, "Default fills every unassigned display. Select a display above to override it."));
            } else {
                ui.label(pulse_ui::small(t, "Choose or drop one local JPEG, PNG or BMP. Previewing will not change the desktop."));
            }
            for e in self.previews.values().filter_map(|p| p.as_ref().err()) {
                ui.colored_label(t.warning, e);
            }
            ui.add_enabled_ui(editable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for mode in Style::EDITABLE {
                        ui.selectable_value(&mut self.draft.style, mode, format!("{mode:?}"));
                    }
                    ui.separator();
                    ui.label("Background");
                    ui.color_edit_button_srgb(&mut self.draft.color);
                });
                ui.label(pulse_ui::small(t, "Windows uses one layout and background color for all displays. Fit and Center can show the background."));
                self.draft.overrides.retain(|id, image| {
                    if desktop.is_some_and(|d| d.screen(id).is_some()) { return true; }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(pulse_ui::small(t, format!("Offline display · {}", image.path.display()))).on_hover_text(id);
                        !ui.button("Remove assignment").clicked()
                    }).inner
                });
            });
        });
        pulse_ui::panel(ui, t, |ui| {
            ui.label(pulse_ui::section("When to use this scene"));
            ui.add_enabled_ui(editable, |ui| {
                studio::rule(ui, t, &mut self.draft.rule, desktop)
            });
        });
        if choose {
            self.choose(None);
        }
    }

    fn agenda(&mut self, ui: &mut Ui, t: Palette) {
        pulse_ui::panel(ui, t, |ui| {
            ui.label(pulse_ui::section("Next changes"));
            if let Some(s) = &self.status {
                let describe = |i: Option<usize>| {
                    i.map_or("Keep wallpaper", |index| self.saved[index].name.as_str())
                };
                pulse_ui::property(ui, t, "Now", describe(winner(&self.saved, s.at, s)));
                let next = upcoming(&self.saved, s);
                if next.is_empty() {
                    ui.label(pulse_ui::small(
                        t,
                        "No changes this week for the present display and power context.",
                    ));
                }
                for (at, index) in next.into_iter().take(6) {
                    pulse_ui::property(ui, t, &at.label(), describe(index));
                }
            } else {
                ui.label("Refresh to read the clock and display context.");
            }
            ui.label(pulse_ui::small(t, "Local clock · start inclusive, end exclusive. Overnight rules belong to their start day. Equal times mean 24 hours."));
        });
        ui.label(pulse_ui::section("Priority · first matching rule wins"));
        ui.label(pulse_ui::small(t, "Change timing in Studio. When no rule matches, the wallpaper stays as it is. Automatic changes require approval each session."));
        if self.saved.is_empty() {
            pulse_ui::empty(
                ui,
                t,
                "\u{e823}",
                "No scenes yet",
                "Save a picture and a weekly rule in Studio to see the next changes here.",
            );
            return;
        }
        let mut open = None;
        let mut reorder = None;
        let editable = self.session.is_none() && !self.dirty() && self.storage_error.is_none();
        for (index, scene) in self.saved.iter().enumerate() {
            pulse_ui::panel(ui, t, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}. {}", index + 1, scene.name)).strong());
                    if let Some(status) = &self.status
                        && scene.rule.active(status.at, status)
                    {
                        let active = winner(&self.saved, status.at, status);
                        pulse_ui::badge(
                            ui,
                            t,
                            if active == Some(index) {
                                "Matches now"
                            } else {
                                "Lower priority"
                            },
                        );
                    }
                });
                ui.label(pulse_ui::small(
                    t,
                    scene.rule.label(self.status.as_ref().map(|s| &s.desktop)),
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button("View in Studio").clicked() {
                        open = Some(index);
                    }
                    if ui
                        .add_enabled(editable && index > 0, Button::new("Move up"))
                        .clicked()
                    {
                        reorder = Some((index, index - 1));
                    }
                    if ui
                        .add_enabled(
                            editable && index + 1 < self.saved.len(),
                            Button::new("Move down"),
                        )
                        .clicked()
                    {
                        reorder = Some((index, index + 1));
                    }
                });
            });
        }
        if let Some(index) = open {
            self.switch(Some(index));
        }
        if let Some((a, b)) = reorder {
            let mut list = self.saved.clone();
            list.swap(a, b);
            let selected = self.selected.map(|i| {
                if i == a {
                    b
                } else if i == b {
                    a
                } else {
                    i
                }
            });
            self.persist(list, selected);
        }
    }

    fn recovery(&mut self, ui: &mut Ui, t: Palette) {
        if let Some(status) = &self.status {
            pulse_ui::panel(ui, t, |ui| {
                ui.label(pulse_ui::section("Current Windows desktop"));
                describe(ui, t, &status.desktop);
            });
        }
        if let Some(point) = &self.point {
            pulse_ui::panel(ui, t, |ui| {
                ui.label(pulse_ui::section("Previous desktop"));
                describe(ui, t, &point.original);
                let status = self
                    .status
                    .as_ref()
                    .map(|s| point.original.restore_onto(&s.desktop));
                let ready = matches!(status, Some(Ok(_)))
                    && self.job.is_none()
                    && self.session.is_none()
                    && self.storage_error.is_none();
                if let Some(Err(e)) = status {
                    ui.colored_label(t.warning, e.to_string());
                }
                if self.session.is_some() {
                    ui.label("Pause the schedule before restoring.");
                }
                if ui
                    .add_enabled(ready, Button::new("Review restore…"))
                    .clicked()
                {
                    self.prompt = Some(Prompt::Restore);
                }
            });
        } else {
            pulse_ui::empty(
                ui,
                t,
                "\u{e7a7}",
                "No recovery point yet",
                "Before a manual change or the first scheduled change, Scenes records the previous static desktop here.",
            );
        }
        ui.label(pulse_ui::small(t, format!("The point survives closing Scenes. Recovery pictures are kept locally by content in {}. Restoring prefers the original path if the file is unchanged.", self.shell.dir.join("recovery-images").display())));
    }

    pub fn dialog(&mut self, ctx: &Context) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let t = self.shell.t;
        let (heading, confirm) = match prompt {
            Prompt::Discard(_) => ("Discard the unsaved preview?", "Discard"),
            Prompt::Close => ("Close without saving?", "Discard and close"),
            Prompt::Delete => ("Remove this scene?", "Delete"),
            Prompt::Apply => ("Apply this scene?", "Apply wallpaper"),
            Prompt::Arm => ("Allow automatic changes?", "Start schedule"),
            Prompt::Restore => ("Restore previous desktop?", "Restore desktop"),
        };
        let close = pulse_ui::dialog(ctx, t, heading, |ui| {
            ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.55).show(ui, |ui| {
                match &prompt {
                    Prompt::Discard(_) => { ui.label("This switches scenes without saving the current edits."); }
                    Prompt::Close => { ui.label("Cancel to save your changes in Studio. Closing will discard the current edits."); }
                    Prompt::Delete => {
                        if let Some(index) = self.selected {
                            ui.label(format!("Remove {} and its rule? This also discards unsaved edits. Original pictures and your desktop are untouched.", self.saved[index].name));
                        }
                    }
                    Prompt::Apply => {
                        if let Some(status) = &self.status && let Ok(plan) = self.draft.plan(&status.desktop) {
                            ui.label(pulse_ui::section(&self.draft.name));
                            describe(ui, t, &plan);
                        }
                    }
                    Prompt::Arm => {
                        ui.label("While Scenes is open, allow these saved rules to update all current displays, layout and color. The winning scene can apply immediately. A display or external wallpaper change pauses the schedule.");
                        let desktop = self.status.as_ref().map(|s| &s.desktop);
                        for s in self.saved.iter().filter(|s| s.rule.enabled) {
                            ui.label(RichText::new(&s.name).strong());
                            ui.label(pulse_ui::small(t, s.rule.label(desktop)));
                            if let Some(d) = desktop && let Ok(plan) = s.plan(d) { describe(ui, t, &plan); }
                        }
                    }
                    Prompt::Restore => {
                        if let Some(point) = &self.point {
                            describe(ui, t, &point.original);
                            ui.label("Changed or missing originals use verified local copies. The saved recovery point stays in place.");
                        }
                    }
                }
                if matches!(prompt, Prompt::Apply | Prompt::Arm | Prompt::Restore) {
                    if !matches!(prompt, Prompt::Restore) {
                        ui.label("The first change replaces the previous recovery point.");
                    }
                    ui.label(pulse_ui::small(t, "Use static Pictures only, not Spotlight or slideshows. Windows layout and background color are global. Copies of previous pictures are stored locally for recovery."));
                }
            });
            ui.horizontal(|ui| {
                if pulse_ui::primary(ui, t, confirm).clicked() {
                    match prompt {
                        Prompt::Discard(index) => self.open(index),
                        Prompt::Close => {
                            self.open(self.selected);
                            ctx.send_viewport_cmd(pulse_ui::egui::ViewportCommand::Close);
                        }
                        Prompt::Delete => {
                            if let Some(i) = self.selected {
                                let mut list = self.saved.clone();
                                list.remove(i);
                                let index = (!list.is_empty()).then_some(0);
                                if self.persist(list, index) {
                                    self.open(index);
                                }
                            }
                        }
                        Prompt::Apply => self.change(
                            Action::Manual(self.draft.clone()),
                            "Windows confirmed the scene.".into(),
                        ),
                        Prompt::Arm => {
                            if let Some(s) = &self.status {
                                self.session = Some(Session::new(s.desktop.clone()));
                                self.alert = None;
                                self.due = Instant::now();
                            }
                        }
                        Prompt::Restore => {
                            if let Some(point) = &self.point {
                                self.change(
                                    Action::Restore(point.clone()),
                                    "Previous desktop verified.".into(),
                                );
                            }
                        }
                    }
                    true
                } else {
                    ui.button("Cancel").clicked()
                }
            })
            .inner
        });
        if !close {
            self.prompt = Some(prompt);
        }
    }
}

fn describe(ui: &mut Ui, t: Palette, desktop: &Desktop) {
    let [r, g, b] = desktop.color;
    ui.label(format!(
        "{:?} · background #{r:02X}{g:02X}{b:02X}",
        desktop.style
    ));
    for (index, screen) in desktop.screens.iter().enumerate() {
        let filename = if screen.wallpaper.as_os_str().is_empty() {
            "No static picture".into()
        } else {
            screen.wallpaper.display().to_string()
        };
        ui.label(pulse_ui::small(
            t,
            format!("{} · {filename}", screen.label(index)),
        ))
        .on_hover_text(&screen.id);
    }
}
