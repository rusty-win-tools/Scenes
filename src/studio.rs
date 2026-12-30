use crate::scene::{DAYS, Desktop, Photo, Power, Rule, Scene, Setup, Style};
use pulse_ui::{
    Palette,
    egui::{
        Align2, Color32, ComboBox, DragValue, FontId, Rect, Sense, Stroke, StrokeKind,
        TextureHandle, Ui, Vec2, pos2, vec2,
    },
};
use std::collections::BTreeMap;

pub struct Picture {
    pub texture: TextureHandle,
    pub size: [u32; 2],
}

pub type Previews = BTreeMap<String, Result<Picture, String>>;

pub fn image_frame(style: Style, image: Vec2, screen: Vec2, frame: Rect) -> Rect {
    let scale = match style {
        Style::Fill => (screen.x / image.x).max(screen.y / image.y),
        Style::Fit => (screen.x / image.x).min(screen.y / image.y),
        Style::Center => 1.,
        _ => return frame,
    };
    Rect::from_center_size(frame.center(), image * scale * frame.size() / screen)
}

fn picture(
    ui: &Ui,
    scene: &Scene,
    photo: Option<&Photo>,
    previews: &Previews,
    pixels: Vec2,
    frame: Rect,
) {
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(frame));
    let [r, g, b] = scene.color;
    painter.rect_filled(frame, 0, Color32::from_rgb(r, g, b));
    let caption = match photo.map(|p| previews.get(&p.digest)) {
        Some(Some(Ok(pic))) => {
            let size = vec2(pic.size[0] as f32, pic.size[1] as f32);
            let rect = image_frame(scene.style, size, pixels, frame);
            painter.image(
                pic.texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            return;
        }
        Some(Some(Err(_))) => "Picture unavailable",
        Some(None) => "Loading…",
        None => "Choose or drop a picture",
    };
    painter.text(
        frame.center(),
        Align2::CENTER_CENTER,
        caption,
        FontId::proportional(16.),
        if u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1450 {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
    );
}

pub fn preview(
    ui: &mut Ui,
    t: Palette,
    draft: &Scene,
    desktop: Option<&Desktop>,
    previews: &Previews,
    slot: &mut Option<String>,
) {
    let height = (ui.ctx().content_rect().height() * 0.34).clamp(164., 340.);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let Some(desktop) = desktop else {
        if let Some(base) = &draft.base
            && let Some(Ok(pic)) = previews.get(&base.digest)
        {
            let pixels = vec2(pic.size[0] as f32, pic.size[1] as f32);
            let scale = (area.width() / pixels.x).min(area.height() / pixels.y);
            picture(
                ui,
                draft,
                Some(base),
                previews,
                pixels,
                Rect::from_center_size(area.center(), pixels * scale),
            );
        } else {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "Waiting for picture and display information",
                pulse_ui::bold(16.),
                t.sub,
            );
        }
        return;
    };
    let bounds = |s: &crate::scene::Screen| {
        Rect::from_min_size(
            pos2(s.x as f32, s.y as f32),
            vec2(s.width as f32, s.height as f32),
        )
    };
    let all = desktop
        .screens
        .iter()
        .map(bounds)
        .fold(Rect::NOTHING, Rect::union);
    let ratio = (area.width() / all.width()).min(area.height() / all.height());
    for (index, screen) in desktop.screens.iter().enumerate() {
        let panel = bounds(screen);
        let center = area.center() + (panel.center() - all.center()) * ratio;
        let frame = Rect::from_center_size(center, panel.size() * ratio).shrink(3.);
        if !frame.is_positive() {
            continue;
        }
        let selected = slot.as_ref() == Some(&screen.id);
        picture(
            ui,
            draft,
            draft.image(&screen.id),
            previews,
            panel.size(),
            frame,
        );
        let response = ui
            .interact(frame, ui.id().with(("preview", index)), Sense::click())
            .on_hover_text(format!(
                "{}\n{}\nSelect to assign a picture",
                screen.label(index),
                screen.id
            ));
        if draft.base.is_some() && response.clicked() {
            *slot = Some(screen.id.clone());
        }
        let border = if selected || response.hovered() {
            t.accent
        } else {
            t.line
        };
        ui.painter()
            .rect_stroke(frame, 2, Stroke::new(2_f32, border), StrokeKind::Outside);
        if frame.width() > 44. && frame.height() > 44. {
            let badge = Rect::from_min_size(frame.min + vec2(8., 8.), vec2(26., 26.));
            ui.painter()
                .rect_filled(badge, 6, Color32::from_black_alpha(168));
            ui.painter().text(
                badge.center(),
                Align2::CENTER_CENTER,
                (index + 1).to_string(),
                pulse_ui::bold(14.),
                Color32::WHITE,
            );
        }
    }
}

fn time(ui: &mut Ui, total: &mut u16) {
    let mut hours = *total / 60;
    let mut minutes = *total % 60;
    let two_digits = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:02}", v as u16);
    ui.add(
        DragValue::new(&mut hours)
            .speed(0.12)
            .range(0..=23)
            .custom_formatter(two_digits),
    );
    ui.label(":");
    ui.add(
        DragValue::new(&mut minutes)
            .speed(0.4)
            .range(0..=59)
            .custom_formatter(two_digits),
    );
    *total = hours * 60 + minutes;
}

pub fn rule(ui: &mut Ui, t: Palette, rule: &mut Rule, desktop: Option<&Desktop>) {
    ui.checkbox(&mut rule.enabled, "Include in the weekly schedule");
    if !rule.enabled {
        ui.label(pulse_ui::small(
            t,
            "Manual only. Saving a rule does not start automatic changes.",
        ));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Start days");
        for (index, day) in DAYS.iter().enumerate() {
            ui.toggle_value(&mut rule.days[index], *day);
        }
        if ui.button("Daily").clicked() {
            rule.days.fill(true);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("From");
        time(ui, &mut rule.start);
        ui.label("until");
        time(ui, &mut rule.end);
        ui.label(pulse_ui::small(
            t,
            if rule.end <= rule.start {
                "next day · local time"
            } else {
                "local time"
            },
        ));
    });
    ui.horizontal_wrapped(|ui| {
        ComboBox::from_id_salt("setup")
            .selected_text(rule.setup.label(desktop))
            .show_ui(ui, |ui| {
                for setup in [Setup::Any, Setup::Single, Setup::Multiple] {
                    ui.selectable_value(&mut rule.setup, setup.clone(), setup.label(desktop));
                }
                if let Some(desk) = desktop {
                    for (i, s) in desk.screens.iter().enumerate() {
                        ui.selectable_value(
                            &mut rule.setup,
                            Setup::Connected(s.id.clone()),
                            format!("{} connected", s.label(i)),
                        )
                        .on_hover_text(&s.id);
                    }
                }
            });
        ComboBox::from_id_salt("source")
            .selected_text(match rule.power {
                None => "Any power",
                Some(Power::Plugged) => "AC power",
                Some(Power::Battery) => "On battery",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut rule.power, None, "Any power");
                ui.selectable_value(&mut rule.power, Some(Power::Plugged), "AC power");
                ui.selectable_value(&mut rule.power, Some(Power::Battery), "On battery");
            });
    });
    ui.label(pulse_ui::small(t, rule.label(desktop)));
    if let Setup::Connected(id) = &rule.setup
        && desktop.is_none_or(|d| d.screen(id).is_none())
    {
        ui.colored_label(t.warning, format!("Waiting for display: {id}"));
    }
}
