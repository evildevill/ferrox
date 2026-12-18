//! Scripted screenshots, for the docs and for visual checks; unused in normal runs.
//!
//! - `FERROX_SCREENSHOT=out.png` saves the window once it has settled, then quits.
//! - `FERROX_SCREENSHOT_ACTIONS=SelectAll,Settings` runs those actions first.
//! - `FERROX_SCREENSHOT_INPUT="right@560,246; move@600,300; type@notes; key@Enter; wait@800"` plays
//!   input, one step per frame: a click (`click@x,y`, `right@x,y`), a press or release of the primary
//!   button (`press@x,y`, `release@x,y`, for drags), a pointer move, the wheel (`scroll@-200` in
//!   points, `wheel@-1` in notches), typed text, a key press (`key@F2`, `key@ctrl+shift+N`), or a
//!   pause in milliseconds.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2};

use crate::actions::Action;

enum Step {
    Move(Pos2),
    /// The wheel turned by this many points (negative scrolls down), over the pointer.
    Scroll(f32),
    /// Mouse-wheel notches (negative scrolls down), as a wheel sends them.
    Wheel(f32),
    Click(Pos2, PointerButton),
    /// The primary button pressed (`true`) or released at a point: with moves between, a drag.
    Button(Pos2, bool),
    Type(String),
    Key(Key, Modifiers),
    Wait(Duration),
}

pub struct Shot {
    path: PathBuf,
    frame: u32,
    steps: VecDeque<Step>,
    waiting: Option<Instant>,
    settled: u32,
    taken: bool,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let path = PathBuf::from(std::env::var_os("FERROX_SCREENSHOT")?);
        let script = std::env::var("FERROX_SCREENSHOT_INPUT").unwrap_or_default();
        let steps = script.split(';').map(str::trim).filter(|s| !s.is_empty()).filter_map(parse).collect();
        Some(Shot { path, frame: 0, steps, waiting: None, settled: 0, taken: false })
    }

    /// The actions to run now (once, early on).
    pub fn actions(&self) -> Vec<Action> {
        if self.frame != 15 {
            return Vec::new();
        }
        let wanted = std::env::var("FERROX_SCREENSHOT_ACTIONS").unwrap_or_default();
        wanted
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .filter_map(|name| {
                let a = Action::ALL.iter().find(|a| format!("{a:?}") == name).copied();
                if a.is_none() {
                    log::warn!("FERROX_SCREENSHOT_ACTIONS: no action named {name}");
                }
                a
            })
            .collect()
    }

    /// Feeds the next input step to egui (from `App::raw_input_hook`).
    pub fn input(&mut self, raw: &mut RawInput) {
        if self.frame < 25 {
            return;
        }
        if let Some(until) = self.waiting {
            if Instant::now() < until {
                return;
            }
            self.waiting = None;
        }
        let Some(step) = self.steps.pop_front() else { return };
        let e = &mut raw.events;
        match step {
            Step::Move(pos) => e.push(Event::PointerMoved(pos)),
            Step::Scroll(dy) | Step::Wheel(dy) => e.push(Event::MouseWheel {
                unit: if matches!(step, Step::Wheel(_)) { egui::MouseWheelUnit::Line } else { egui::MouseWheelUnit::Point },
                delta: egui::vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }),
            Step::Click(pos, button) => {
                e.push(Event::PointerMoved(pos));
                e.push(Event::PointerButton { pos, button, pressed: true, modifiers: Modifiers::NONE });
                e.push(Event::PointerButton { pos, button, pressed: false, modifiers: Modifiers::NONE });
            }
            Step::Button(pos, pressed) => {
                e.push(Event::PointerMoved(pos));
                e.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
            Step::Type(text) => e.push(Event::Text(text)),
            Step::Key(key, modifiers) => {
                for pressed in [true, false] {
                    e.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                }
            }
            Step::Wait(d) => self.waiting = Some(Instant::now() + d),
        }
    }

    /// Counts frames; saves the picture and closes the window once the script is done and the
    /// window has settled.
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        ctx.request_repaint();
        if self.frame < 40 || !self.steps.is_empty() || self.waiting.is_some() || self.taken {
            return;
        }
        self.settled += 1;
        if self.settled < 15 {
            return;
        }
        self.taken = true;
        let (path, c) = (self.path.clone(), ctx.clone());
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|px| px.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba)
                && let Err(e) = buf.save(&path)
            {
                log::error!("screenshot not saved: {e}");
            }
            c.send_viewport_cmd(egui::ViewportCommand::Close);
            c.request_repaint();
        });
    }
}

fn parse(step: &str) -> Option<Step> {
    let (verb, arg) = step.split_once('@')?;
    let at = || {
        let (x, y) = arg.split_once(',')?;
        Some(pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    let step = match verb.trim() {
        "move" => Step::Move(at()?),
        "scroll" => Step::Scroll(arg.trim().parse().ok()?),
        "wheel" => Step::Wheel(arg.trim().parse().ok()?),
        "click" => Step::Click(at()?, PointerButton::Primary),
        "right" => Step::Click(at()?, PointerButton::Secondary),
        "press" => Step::Button(at()?, true),
        "release" => Step::Button(at()?, false),
        "type" => Step::Type(arg.to_string()),
        "key" => {
            // `key@F2`, or with modifiers: `key@ctrl+shift+N`.
            let mut parts: Vec<&str> = arg.trim().split('+').collect();
            let key = Key::from_name(parts.pop()?)?;
            let mut m = Modifiers::NONE;
            for part in parts {
                match part.to_lowercase().as_str() {
                    "ctrl" => {
                        m.ctrl = true;
                        m.command = true;
                    }
                    "shift" => m.shift = true,
                    "alt" => m.alt = true,
                    _ => None?,
                }
            }
            Step::Key(key, m)
        }
        "wait" => Step::Wait(Duration::from_millis(arg.trim().parse().ok()?)),
        _ => None?,
    };
    Some(step)
}
