use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DAY: u16 = 24 * 60;
const WEEK: u16 = DAY * 7;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Style {
    Fill,
    Fit,
    Center,
    Stretch,
    Tile,
    Span,
}

impl Style {
    pub const EDITABLE: [Style; 4] = [Style::Fill, Style::Fit, Style::Center, Style::Stretch];
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Screen {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub wallpaper: PathBuf,
}

impl Screen {
    pub fn label(&self, index: usize) -> String {
        format!(
            "Display {} · {}×{}{}",
            index + 1,
            self.width,
            self.height,
            if self.x == 0 && self.y == 0 {
                " · primary"
            } else {
                ""
            }
        )
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Desktop {
    pub screens: Vec<Screen>,
    pub style: Style,
    pub color: [u8; 3],
    pub blocked: Option<String>,
}

impl Desktop {
    pub fn screen(&self, id: &str) -> Option<&Screen> {
        self.screens.iter().find(|s| s.id == id)
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(why) = &self.blocked {
            anyhow::bail!("{why}");
        }
        ensure!(!self.screens.is_empty(), "No active monitors.");
        ensure!(
            self.style != Style::Span,
            "Change Span to a non-spanning Picture in Windows first."
        );
        let mut seen = BTreeSet::new();
        for s in &self.screens {
            ensure!(
                !s.wallpaper.as_os_str().is_empty(),
                "Choose a static Picture on every display in Windows first. A solid color cannot be backed up."
            );
            ensure!(
                !s.id.is_empty()
                    && !s.id.contains('\0')
                    && seen.insert(&s.id)
                    && s.width > 0
                    && s.height > 0,
                "Windows reported an invalid display layout."
            );
        }
        Ok(())
    }

    pub fn same_screens(&self, other: &Self) -> bool {
        self.screens.len() == other.screens.len()
            && self.screens.iter().all(|s| other.screen(&s.id).is_some())
    }

    // Rebuild in today's layout: monitor IDs are durable, array indexes and positions aren't.
    pub fn restore_onto(&self, current: &Self) -> Result<Self> {
        self.validate()?;
        current.validate()?;
        ensure!(
            self.same_screens(current),
            "Reconnect the exact saved display set first. No partial restore."
        );
        let mut result = current.clone();
        result.style = self.style;
        result.color = self.color;
        for screen in &mut result.screens {
            screen.wallpaper.clone_from(
                &self
                    .screen(&screen.id)
                    .context("Missing display")?
                    .wallpaper,
            );
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Power {
    Plugged,
    Battery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalTime {
    pub day: usize,
    pub minute: u16,
}

pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

impl LocalTime {
    pub fn label(self) -> String {
        format!("{} {}", DAYS[self.day], clock(self.minute))
    }

    fn total(self) -> u16 {
        self.day as u16 * DAY + self.minute
    }
}

#[derive(Clone, Debug)]
pub struct Status {
    pub desktop: Desktop,
    pub at: LocalTime,
    pub power: Option<Power>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Setup {
    Any,
    Single,
    Multiple,
    Connected(String),
}

impl Setup {
    pub fn label(&self, desktop: Option<&Desktop>) -> String {
        match self {
            Self::Any => "Any layout".into(),
            Self::Single => "One display".into(),
            Self::Multiple => "Several displays".into(),
            Self::Connected(id) => desktop
                .and_then(|d| d.screens.iter().position(|s| s.id == *id))
                .map_or_else(
                    || "Saved display offline".into(),
                    |i| format!("Display {} connected", i + 1),
                ),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Rule {
    pub enabled: bool,
    pub days: [bool; 7],
    pub start: u16,
    pub end: u16,
    pub power: Option<Power>,
    pub setup: Setup,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            enabled: false,
            days: [true; 7],
            start: 8 * 60,
            end: 18 * 60,
            power: None,
            setup: Setup::Any,
        }
    }
}

impl Rule {
    pub fn label(&self, desktop: Option<&Desktop>) -> String {
        if !self.enabled {
            return "Manual only".into();
        }
        let days = if self.days.iter().all(|v| *v) {
            "Daily".into()
        } else {
            DAYS.iter()
                .zip(self.days)
                .filter_map(|(day, on)| on.then_some(*day))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let rollover = if self.end <= self.start {
            " next day"
        } else {
            ""
        };
        let power = match self.power {
            Some(Power::Plugged) => "AC power",
            Some(Power::Battery) => "On battery",
            None => "Any power",
        };
        format!(
            "{days} · {}–{}{rollover} · {} · {power}",
            clock(self.start),
            clock(self.end),
            self.setup.label(desktop)
        )
    }

    pub fn active(&self, when: LocalTime, status: &Status) -> bool {
        if !self.enabled || (self.power.is_some() && self.power != status.power) {
            return false;
        }
        let context = match &self.setup {
            Setup::Any => true,
            Setup::Single => status.desktop.screens.len() == 1,
            Setup::Multiple => status.desktop.screens.len() > 1,
            Setup::Connected(id) => status.desktop.screen(id).is_some(),
        };
        let (day, minute) = (when.day, when.minute);
        let same_day = self.days[day] && minute >= self.start;
        context
            && if self.start < self.end {
                same_day && minute < self.end
            } else {
                same_day || (self.days[(day + 6) % 7] && minute < self.end)
            }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Photo {
    pub path: PathBuf,
    pub digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Scene {
    pub name: String,
    pub base: Option<Photo>,
    pub overrides: BTreeMap<String, Photo>,
    pub style: Style,
    pub color: [u8; 3],
    pub rule: Rule,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            name: String::new(),
            base: None,
            overrides: BTreeMap::new(),
            style: Style::Fill,
            color: [30, 42, 57],
            rule: Rule::default(),
        }
    }
}

impl Scene {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.name.chars().count() <= 60,
            "Give this scene a short name."
        );
        ensure!(self.base.is_some(), "Choose a default picture first.");
        ensure!(Style::EDITABLE.contains(&self.style), "Unsupported layout.");
        for image in self.base.iter().chain(self.overrides.values()) {
            ensure!(
                !image.path.as_os_str().is_empty()
                    && image.digest.len() == 64
                    && image.digest.bytes().all(|b| b.is_ascii_hexdigit()),
                "Select a valid local picture."
            );
        }
        ensure!(
            self.rule.start < DAY && self.rule.end < DAY,
            "Use local times between 00:00 and 23:59."
        );
        ensure!(
            !self.rule.enabled || self.rule.days.iter().any(|d| *d),
            "Choose at least one start day."
        );
        Ok(())
    }

    pub fn image(&self, id: &str) -> Option<&Photo> {
        self.overrides.get(id).or(self.base.as_ref())
    }

    pub fn plan(&self, desktop: &Desktop) -> Result<Desktop> {
        self.validate()?;
        desktop.validate()?;
        let mut result = desktop.clone();
        result.style = self.style;
        result.color = self.color;
        for screen in &mut result.screens {
            let photo = self.image(&screen.id).context("Choose a default picture")?;
            screen.wallpaper.clone_from(&photo.path);
        }
        Ok(result)
    }
}

pub fn winner(scenes: &[Scene], when: LocalTime, status: &Status) -> Option<usize> {
    scenes.iter().position(|s| s.rule.active(when, status))
}

pub fn upcoming(scenes: &[Scene], status: &Status) -> Vec<(LocalTime, Option<usize>)> {
    // Only rule boundaries can change the winning scene. Sort relative to now, wrapping Sunday.
    let now = status.at.total();
    let mut edges = BTreeSet::new();
    for r in scenes.iter().map(|s| &s.rule).filter(|r| r.enabled) {
        for day in 0..7 {
            if r.days[day] {
                let start = day as u16 * DAY + r.start;
                let end = day as u16 * DAY + r.end + if r.end <= r.start { DAY } else { 0 };
                for edge in [start, end] {
                    let delta = (edge + WEEK - now) % WEEK;
                    if delta > 0 {
                        edges.insert(delta);
                    }
                }
            }
        }
    }
    let mut current = winner(scenes, status.at, status);
    let mut changes = vec![];
    for delta in edges {
        let total = (now + delta) % WEEK;
        let at = LocalTime {
            day: usize::from(total / DAY),
            minute: total % DAY,
        };
        let next = winner(scenes, at, status);
        if next != current {
            changes.push((at, next));
            current = next;
        }
    }
    changes
}

pub struct Session {
    pub expected: Desktop,
    pub has_point: bool,
    pub last: Option<usize>,
}

impl Session {
    pub fn new(expected: Desktop) -> Self {
        Self {
            expected,
            has_point: false,
            last: None,
        }
    }

    pub fn transition(&mut self, scenes: &[Scene], status: &Status) -> Result<Option<usize>> {
        ensure!(
            status.desktop == self.expected,
            "The desktop or display arrangement changed elsewhere. Schedule paused; review it before resuming."
        );
        let active = winner(scenes, status.at, status);
        if active == self.last {
            return Ok(None);
        }
        self.last = active;
        Ok(active)
    }
}
