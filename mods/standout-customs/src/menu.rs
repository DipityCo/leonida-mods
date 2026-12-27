//! In-game preset menu: lists the vehicle's presets and toggles them on.
//!
//! Opening the menu records the car's current parts. Applying a preset first
//! puts those parts back, so each preset is seen on its own; applying the
//! same preset again, or pressing Backspace, returns the car to how it was
//! when the menu opened. Closing the menu leaves the car as it is; while the
//! car is being changed, the menu closes once that is done.
//!
//! Keys arrive on the window thread and only move the cursor or queue a
//! request; the game is changed in `step`, on the script thread.

use crate::car::{Car, except, restore_to};
use vise::{Color, Error, Hud, Key, KeyEvent, Rect, Result, TextAlign};

const SETTLE_SECONDS: f64 = 0.4;

const MAX_VISIBLE_ROWS: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub preset: u32,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Restore,
    Apply,
    Report,
}

#[derive(Debug)]
struct Job {
    /// Preset to apply, or `None` to return to the starting parts.
    target: Option<u32>,
    phase: Phase,
    wait: f64,
}

#[derive(Debug)]
pub struct Menu {
    title: String,
    baseline: Vec<u32>,
    rows: Vec<Row>,
    selected: usize,
    applied: Option<u32>,
    job: Option<Job>,
    toggle_requested: bool,
    revert_requested: bool,
    closing: bool,
    /// The last change failed partway: which parts the car has is unknown.
    failed: bool,
    /// What it is doing, or that it failed; empty otherwise. The details go
    /// to the log.
    status: String,
}

impl Menu {
    /// `baseline` is the car's parts now; reverting returns to it.
    pub fn new(title: String, baseline: Vec<u32>, rows: Vec<Row>) -> Self {
        Self {
            title,
            baseline,
            rows,
            selected: 0,
            applied: None,
            job: None,
            toggle_requested: false,
            revert_requested: false,
            closing: false,
            failed: false,
            status: String::new(),
        }
    }

    /// Handles a key while the menu is open. Returns `true` if it was a menu key.
    pub fn key(&mut self, event: KeyEvent) -> bool {
        if !event.down || event.ctrl() || event.alt() || self.rows.is_empty() {
            return false;
        }
        let last = self.rows.len() - 1;
        match event.key {
            Key::UP => {
                self.selected = if self.selected == 0 {
                    last
                } else {
                    self.selected - 1
                }
            }
            Key::DOWN => {
                self.selected = if self.selected == last {
                    0
                } else {
                    self.selected + 1
                }
            }
            Key::ENTER if !event.repeat() => self.toggle_requested = true,
            Key::BACKSPACE if !event.repeat() => self.revert_requested = true,
            _ => return false,
        }
        true
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Asks the menu to close: at once, or when the change in progress ends
    /// ([`closed`](Self::closed) tells), so the car is not left between two
    /// presets.
    pub fn close(&mut self) {
        self.closing = true;
    }

    /// Once the menu was asked to close and may: what the car is left with.
    pub fn closed(&self) -> Option<String> {
        if !self.closing || self.busy() {
            return None;
        }
        Some(match self.applied {
            _ if self.failed => "the last change failed, so the car may have a mix of parts".into(),
            Some(preset) => format!("preset {preset:#010x} left on the car"),
            None => "car has its original parts".into(),
        })
    }

    /// Advances queued work by one game tick. Returns a line worth logging,
    /// if something finished. `car` is the same one each time.
    pub fn step(&mut self, car: &mut impl Car, dt_seconds: f64) -> Result<Option<String>> {
        let Some(job) = self.job.as_mut() else {
            self.start_requested_job();
            return Ok(None);
        };
        job.wait -= dt_seconds;
        if job.wait > 0.0 {
            return Ok(None);
        }
        let target = job.target;
        let result = self.run_phase(car);
        if result.is_err() {
            self.job = None;
            self.failed = true;
            self.status = "Failed: see vise.log".into();
        }
        Ok(result?.map(|done| {
            format!(
                "{} {done}",
                target.map_or("original".into(), |p| format!("{p:#010x}")),
            )
        }))
    }

    /// Runs the current phase; when the job is done, what it did.
    fn run_phase(&mut self, car: &mut impl Car) -> Result<Option<String>> {
        if !car.exists()? {
            return Err(Error::msg("the vehicle no longer exists"));
        }
        let job = self.job.as_mut().expect("job in progress");
        match job.phase {
            Phase::Restore => {
                restore_to(car, &self.baseline)?;
                job.phase = if job.target.is_some() {
                    Phase::Apply
                } else {
                    Phase::Report
                };
                job.wait = SETTLE_SECONDS;
                Ok(None)
            }
            Phase::Apply => {
                car.apply_preset(job.target.expect("apply has a target"))?;
                job.phase = Phase::Report;
                job.wait = SETTLE_SECONDS;
                Ok(None)
            }
            Phase::Report => {
                let target = job.target;
                self.job = None;
                self.failed = false;
                self.applied = target;
                let now = car.installed()?;
                let what = match target {
                    Some(p) => format!("{} applied", self.label(p)),
                    None => "original parts".to_string(),
                };
                self.status.clear();
                Ok(Some(format!(
                    "{what}: +{} -{} parts",
                    except(&now, &self.baseline).len(),
                    except(&self.baseline, &now).len(),
                )))
            }
        }
    }

    fn start_requested_job(&mut self) {
        let toggle = std::mem::take(&mut self.toggle_requested);
        let revert = std::mem::take(&mut self.revert_requested);
        let target = if revert {
            None
        } else if toggle {
            let preset = self.rows[self.selected].preset;
            (self.applied != Some(preset)).then_some(preset)
        } else {
            return;
        };
        self.status = match target {
            Some(_) => "Applying...".into(),
            None => "Restoring...".into(),
        };
        self.job = Some(Job {
            target,
            phase: Phase::Restore,
            wait: 0.0,
        });
    }

    fn label(&self, preset: u32) -> String {
        let index = self.rows.iter().position(|r| r.preset == preset);
        let name = index.and_then(|i| self.rows[i].name.as_deref());
        match (index, name) {
            (Some(i), Some(name)) => format!("#{} {name}", i + 1),
            (Some(i), None) => format!("#{} {preset:#010x}", i + 1),
            _ => format!("{preset:#010x}"),
        }
    }

    pub fn draw(&self, hud: &mut Hud<'_>) {
        const BG: Color = Color::rgba(0.06, 0.07, 0.11, 0.9);
        const ACCENT: Color = Color::rgba(0.66, 0.42, 0.95, 1.0);
        const DIM: Color = Color::rgba(0.7, 0.72, 0.78, 1.0);
        const SELECTED_BG: Color = Color::rgba(0.3, 0.22, 0.48, 0.95);
        const ON: Color = Color::rgba(0.5, 0.95, 0.6, 1.0);

        let line = line_height(hud);
        let pad = 14.0;
        let (first, last) = visible_range(self.rows.len(), self.selected, MAX_VISIBLE_ROWS);

        let rows: Vec<(String, bool, bool)> = (first..last)
            .map(|i| {
                let row = &self.rows[i];
                let on = self.applied == Some(row.preset);
                let text = format!(
                    "{} #{:<2}  {:#010x}  {}",
                    if on { "ON " } else { "   " },
                    i + 1,
                    row.preset,
                    row.name.as_deref().unwrap_or("")
                );
                (text, i == self.selected, on)
            })
            .collect();
        let keys = "Enter: on/off   Backspace: original   Ctrl+Shift+M: close";
        let footer = if self.status.is_empty() {
            keys
        } else {
            &self.status
        };
        let widest = rows
            .iter()
            .map(|(t, _, _)| t.as_str())
            .chain([self.title.as_str(), keys, footer])
            .map(|t| text_width(hud, t))
            .fold(420.0_f32, f32::max);
        let width = widest + pad * 2.0;
        let height = line * (rows.len() as f32 + 2.7) + pad * 2.0;
        let (x, y) = (40.0, 160.0);

        let frame = Rect::new(x, y, width, height).rounded(8.0);
        hud.rect(frame, BG);
        hud.outline(frame, ACCENT, 1.5);
        let mut ty = y + pad;
        hud.text((x + pad, ty), &self.title, 1.0, ACCENT, TextAlign::Left);
        ty += line * 1.3;
        for (text, selected, on) in &rows {
            if *selected {
                let row = Rect::new(x + 6.0, ty - 3.0, width - 12.0, line);
                hud.rect(row.rounded(4.0), SELECTED_BG);
            }
            let color = if *on { ON } else { Color::WHITE };
            hud.text((x + pad, ty), text, 1.0, color, TextAlign::Left);
            ty += line;
        }
        if last < self.rows.len() || first > 0 {
            hud.text(
                (x + width - pad, y + pad),
                &format!("{}-{} of {}", first + 1, last, self.rows.len()),
                0.85,
                DIM,
                TextAlign::Right,
            );
        }
        ty += line * 0.4;
        let color = if self.busy() { ACCENT } else { DIM };
        hud.text((x + pad, ty), footer, 1.0, color, TextAlign::Left);
    }
}

/// The `[first, last)` rows to show so `selected` stays in view.
fn visible_range(len: usize, selected: usize, max: usize) -> (usize, usize) {
    if len <= max {
        return (0, len);
    }
    let first = selected.saturating_sub(max / 2).min(len - max);
    (first, first + max)
}

/// The height of a row of text. A host that cannot measure text gets a usual
/// one.
fn line_height(hud: &Hud<'_>) -> f32 {
    hud.measure("Ag", 1.0).map_or(0.0, |(_, h)| h).max(16.0) + 8.0
}

/// `text`'s width at its normal size, or 0 if the host cannot measure text.
fn text_width(hud: &Hud<'_>, text: &str) -> f32 {
    hud.measure(text, 1.0).map_or(0.0, |(w, _)| w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_car::FakeCar;
    use vise::sys;

    fn press(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            down: true,
            modifiers: 0,
        }
    }

    fn rows(presets: &[u32]) -> Vec<Row> {
        presets
            .iter()
            .map(|&preset| Row { preset, name: None })
            .collect()
    }

    fn settle(menu: &mut Menu, car: &mut FakeCar) -> Vec<String> {
        let mut logs = Vec::new();
        for _ in 0..50 {
            if let Some(line) = menu.step(car, 0.1).unwrap() {
                logs.push(line);
            }
        }
        logs
    }

    #[test]
    fn toggling_applies_alone_then_reverts() {
        let mut car = FakeCar::new(&[0x10, 0x20]);
        car.presets.insert(0xA, vec![0x100, 0x101]);
        car.presets.insert(0xB, vec![0x200]);
        let mut menu = Menu::new("t".into(), vec![0x10, 0x20], rows(&[0xA, 0xB]));

        assert!(menu.key(press(Key::ENTER)));
        let logs = settle(&mut menu, &mut car);
        assert_eq!(menu.applied, Some(0xA));
        assert_eq!(logs.len(), 1);
        assert!(
            logs[0].contains("#1 0x0000000a applied: +2 -1 parts"),
            "{logs:?}"
        );

        // B replaces A rather than stacking on it.
        menu.key(press(Key::DOWN));
        menu.key(press(Key::ENTER));
        settle(&mut menu, &mut car);
        assert_eq!(menu.applied, Some(0xB));
        assert_eq!(car.parts, [0x20, 0x200]);
        assert_eq!(menu.status, "", "the row shows it is on");

        // Enter on the applied preset un-applies it.
        menu.key(press(Key::ENTER));
        settle(&mut menu, &mut car);
        assert_eq!(menu.applied, None);
        assert_eq!(car.parts, [0x20, 0x10]);
    }

    #[test]
    fn backspace_restores_and_ctrl_keys_are_ignored() {
        let mut car = FakeCar::new(&[0x10]);
        car.presets.insert(0xA, vec![0x100]);
        let mut menu = Menu::new("t".into(), vec![0x10], rows(&[0xA]));
        menu.key(press(Key::ENTER));
        settle(&mut menu, &mut car);
        let ctrl = KeyEvent {
            modifiers: sys::VISE_KEY_MOD_CTRL,
            ..press(Key::BACKSPACE)
        };
        assert!(!menu.key(ctrl));
        assert!(menu.key(press(Key::BACKSPACE)));
        settle(&mut menu, &mut car);
        assert_eq!(menu.applied, None);
        assert_eq!(car.parts, [0x10]);
    }

    #[test]
    fn errors_stop_the_job_and_show() {
        let mut car = FakeCar::new(&[0x10]);
        car.presets.insert(0xA, vec![0x100]);
        car.fail_on_apply = true;
        let mut menu = Menu::new("t".into(), vec![0x10], rows(&[0xA]));
        menu.key(press(Key::ENTER));
        let err = (0..20).find_map(|_| menu.step(&mut car, 0.5).err());
        assert!(err.is_some());
        assert!(!menu.busy());
        assert!(menu.status.starts_with("Failed"));
        menu.close();
        assert!(menu.closed().unwrap().contains("mix of parts"));
    }

    #[test]
    fn closing_waits_for_the_change_in_progress() {
        let mut car = FakeCar::new(&[0x10]);
        car.presets.insert(0xA, vec![0x100]);
        let mut menu = Menu::new("t".into(), vec![0x10], rows(&[0xA]));
        assert_eq!(menu.closed(), None, "nobody asked it to");
        menu.key(press(Key::ENTER));
        menu.step(&mut car, 0.1).unwrap();
        assert!(menu.busy());
        menu.close();
        assert_eq!(menu.closed(), None, "the car is being changed");
        settle(&mut menu, &mut car);
        assert_eq!(
            menu.closed().as_deref(),
            Some("preset 0x0000000a left on the car")
        );
        menu.key(press(Key::BACKSPACE));
        settle(&mut menu, &mut car);
        assert_eq!(menu.closed().as_deref(), Some("car has its original parts"));
    }

    #[test]
    fn selection_wraps_and_scrolls() {
        let mut menu = Menu::new("t".into(), vec![], rows(&[1, 2, 3]));
        menu.key(press(Key::UP));
        assert_eq!(menu.selected, 2);
        menu.key(press(Key::DOWN));
        assert_eq!(menu.selected, 0);
        assert_eq!(visible_range(3, 2, 18), (0, 3));
        assert_eq!(visible_range(30, 0, 10), (0, 10));
        assert_eq!(visible_range(30, 15, 10), (10, 20));
        assert_eq!(visible_range(30, 29, 10), (20, 30));
    }
}
