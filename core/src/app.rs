//! The Timers state machine: keys and clock ticks in, screens and alerts out.
//!
//! Pomodoro, stopwatch and one countdown run independently of the screen
//! shown and of whether the app is in front; [`Timers::tick`] checks all of
//! them. [`Timers::pump_interval`] tells the shell how often to tick.

use precursor_appkit_core::keys::Key;

use crate::countdown::{clean_name, parse_duration, CountdownEntry, Countdowns, MAX_NAME_CHARS};
use crate::format::{format_duration, format_remaining, format_tenths};
use crate::pomodoro::{Phase, Pomodoro, PomodoroSettings, CYCLES, MINUTES};
use crate::running::{ago, day_of, History, Running};
use crate::saved::Saved;
use crate::timer::{Stopwatch, TimerCore, TimerState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenId {
    Home,
    Pomodoro,
    Stopwatch,
    Countdowns,
    CountdownRun,
    NewName,
    NewDuration,
    Settings,
    Help,
}

/// A timer finished. The shell vibrates and/or shows a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub message: String,
    pub vibrate: bool,
    pub notify: bool,
}

/// Something that has just finished, shown over everything until a key is pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rung {
    pub title: String,
    pub text: String,
    /// When it ran out, on the app's clock: before 0 if the device was off.
    pub at: i64,
    /// A countdown, which can have some more minutes.
    pub countdown: bool,
}

/// One row of the countdown list: what is on the go but not saved, then the presets.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub time: String,
    /// Empty when it isn't on the go.
    pub state: &'static str,
    pub progress: f32,
    pub preset: Option<usize>,
    pub live: Option<usize>,
}

/// One timer on the home screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: &'static str,
    /// "ready", "running", "paused" or empty.
    pub state: &'static str,
    pub time: String,
    pub detail: String,
    /// 0 to 1, for timers that end.
    pub progress: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Help,
    Settings,
    Toggle,
    Reset,
    Lap,
    Open,
    New,
    Edit,
    Delete,
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    items: Vec<(&'static str, Action)>,
    pub selected: usize,
}

impl Menu {
    pub fn labels(&self) -> Vec<&'static str> { self.items.iter().map(|(l, _)| *l).collect() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfirmKind {
    Delete(usize),
    ResetWatch,
}

const HOME_ITEMS: usize = 3;
const SETTINGS_ROWS: usize = 6;
/// Changes are saved this long after they were made, so a key never waits for storage.
const SAVE_AFTER_MS: u64 = 1_500;
const SAVE_WITHOUT_CLOCK_MS: u64 = 300_000;
/// How often a finished timer shakes again until somebody looks, and for how long.
const SHAKE_MS: u64 = 6_000;
const SHAKE_FOR_MS: u64 = 60_000;
const RUNG_FOR_MS: u64 = 3_600_000;
/// The wall clock can take a moment after a restart. After this it isn't set.
const WAIT_FOR_CLOCK_MS: u64 = 20_000;
/// Finished ones shown at most.
const MAX_RUNG: usize = 6;

pub struct Timers {
    screen: ScreenId,
    help_return: ScreenId,
    settings_return: ScreenId,
    home_sel: usize,
    cd_sel: usize,
    settings_sel: usize,
    lap_scroll: usize,
    pub pomodoro: Pomodoro,
    pub stopwatch: Stopwatch,
    pub countdowns: Countdowns,
    vibrate: bool,
    notify: bool,
    input: String,
    pending_name: String,
    /// The duration shown is a suggestion nobody has edited yet.
    fresh: bool,
    menu: Option<Menu>,
    confirm: Option<(ConfirmKind, String)>,
    status: String,
    dirty: bool,
    /// Local wall clock in ms, if it is set.
    wall: Option<u64>,
    days: History,
    rung: Vec<Rung>,
    shaken_at: u64,
    /// Something on the go changed at this time and isn't saved yet.
    unsaved: Option<u64>,
    saved_at: u64,
    /// Saved timers waiting for the wall clock, and since when.
    waiting: Option<(Running, u64)>,
    /// The preset being changed, if it isn't a new one.
    editing: Option<usize>,
}

impl Timers {
    pub fn new(saved: Saved) -> Self {
        Self {
            screen: ScreenId::Home,
            help_return: ScreenId::Home,
            settings_return: ScreenId::Home,
            home_sel: 0,
            cd_sel: 0,
            settings_sel: 0,
            lap_scroll: 0,
            pomodoro: Pomodoro::new(saved.pomodoro),
            stopwatch: Stopwatch::default(),
            countdowns: Countdowns::new(saved.countdowns),
            vibrate: saved.vibrate,
            notify: saved.notify,
            input: String::new(),
            pending_name: String::new(),
            fresh: false,
            menu: None,
            confirm: None,
            status: String::new(),
            dirty: false,
            wall: None,
            days: History::default(),
            rung: Vec::new(),
            shaken_at: 0,
            unsaved: None,
            saved_at: 0,
            waiting: None,
            editing: None,
        }
    }

    /// Tell the app what the wall clock says, before [`tick`](Self::tick) and [`on_key`](Self::on_key).
    pub fn set_wall(&mut self, wall: Option<u64>, now: u64) {
        self.wall = wall;
        if let Some((_, since)) = &self.waiting {
            let since = *since;
            if wall.is_some() {
                let (r, _) = self.waiting.take().expect("just seen");
                // The clock came up a moment after we started.
                self.put_back(&r, now, r.away(wall));
            } else if now.saturating_sub(since) > WAIT_FOR_CLOCK_MS {
                self.waiting = None;
                self.unsaved = Some(now);
                self.paused_by_restart();
            }
        }
    }

    fn put_back(&mut self, r: &Running, now: u64, away: Option<u64>) {
        r.restore(&mut self.pomodoro, &mut self.stopwatch, &mut self.countdowns, now, away);
        self.unsaved = Some(now);
    }

    fn paused_by_restart(&mut self) {
        self.status = "Paused while the device was off. Space carries on. Set the clock and they keep going next time.".into();
    }

    /// Carry on with what was on the go before a restart.
    pub fn restore(&mut self, r: Running, now: u64) {
        self.days = r.days.clone();
        let away = r.away(self.wall);
        self.put_back(&r, now, away);
        self.unsaved = None;
        if r.any_running() && away.is_none() {
            if r.saved_at.is_some() {
                self.waiting = Some((r, now));
            } else {
                self.paused_by_restart();
            }
        }
    }

    /// What to save now, if anything changed a moment ago. `hurry`: don't wait.
    pub fn take_unsaved(&mut self, now: u64, hurry: bool) -> Option<Running> {
        let mut due = self.unsaved.is_some_and(|t| hurry || now.saturating_sub(t) >= SAVE_AFTER_MS);
        // Without a wall clock only the last save knows how much had passed.
        if self.wall.is_none() && (self.pomodoro.timer.is_running() || self.stopwatch.timer.is_running() || self.countdowns.is_running()) {
            due |= hurry || now.saturating_sub(self.saved_at) >= SAVE_WITHOUT_CLOCK_MS;
        }
        // Until the clock is known, what is stored is better than what we have.
        if !due || self.waiting.is_some() {
            return None;
        }
        self.unsaved = None;
        self.saved_at = now;
        Some(Running::of(&self.pomodoro, &self.stopwatch, &self.countdowns, &self.days, now, self.wall))
    }

    pub fn save_later(&mut self, now: u64) { self.unsaved = Some(now); }

    /// Replace saved settings (after a basis change), keeping running timers
    /// where the countdown list is unchanged.
    pub fn reload(&mut self, saved: Saved) {
        self.vibrate = saved.vibrate;
        self.notify = saved.notify;
        self.pomodoro.apply_settings(saved.pomodoro);
        if saved.countdowns.as_slice() != self.countdowns.entries() {
            if self.screen == ScreenId::CountdownRun {
                self.screen = ScreenId::Countdowns;
            }
            self.countdowns = Countdowns::new(saved.countdowns);
            self.cd_sel = 0;
            self.editing = None;
        }
    }

    pub fn saved(&self) -> Saved {
        Saved {
            version: crate::saved::VERSION,
            vibrate: self.vibrate,
            notify: self.notify,
            pomodoro: self.pomodoro.settings(),
            countdowns: self.countdowns.entries().to_vec(),
        }
    }

    /// True once after something that must be saved changed.
    pub fn take_dirty(&mut self) -> bool { core::mem::take(&mut self.dirty) }

    /// Saving failed: try again after the next key.
    pub fn mark_dirty(&mut self) { self.dirty = true; }

    // ---------------------------------------------------------------- view

    pub fn screen(&self) -> ScreenId { self.screen }

    pub fn menu(&self) -> Option<&Menu> { self.menu.as_ref() }

    pub fn confirm_text(&self) -> Option<&str> { self.confirm.as_ref().map(|(_, t)| t.as_str()) }

    pub fn status(&self) -> &str { &self.status }

    pub fn set_status(&mut self, s: &str) { self.status = s.to_string(); }

    pub fn home_selected(&self) -> usize { self.home_sel }

    pub fn countdown_selected(&self) -> usize { self.cd_sel }

    pub fn settings_selected(&self) -> usize { self.settings_sel }

    pub fn lap_scroll(&self) -> usize { self.lap_scroll }

    pub fn input(&self) -> &str { &self.input }

    pub fn pending_name(&self) -> &str { &self.pending_name }

    /// Is anything on the go? Then saved timers don't replace it.
    pub fn busy(&self) -> bool {
        self.pomodoro.timer.state() != TimerState::Stopped
            || self.stopwatch.timer.state() != TimerState::Stopped
            || !self.countdowns.live().is_empty()
    }

    pub fn editing(&self) -> bool { self.editing.is_some() }

    pub fn rung(&self) -> &[Rung] { &self.rung }

    /// "Just now", or how long it has been.
    pub fn rung_ago(&self, now: u64) -> String {
        let since = self.rung.last().map_or(0, |r| (now as i64 - r.at).max(0) as u64);
        if since < 60_000 { "Just now".into() } else { format!("{} ago", ago(since)) }
    }

    /// Pomodoros finished today.
    pub fn today(&self) -> u32 { self.wall.map_or(self.pomodoro.completed(), |w| self.days.on(day_of(w))) }

    /// Each of the last `n` days, today last; `None` if the clock isn't set.
    pub fn last_days(&self, n: u64) -> Option<Vec<u32>> { Some(self.days.last(day_of(self.wall?), n)) }

    /// Weekday of today, 0 for Monday.
    pub fn weekday(&self) -> Option<usize> { Some((day_of(self.wall?) as usize + 3) % 7) }

    /// The line under the history: what there is to be proud of.
    pub fn praise(&self) -> String {
        let Some(wall) = self.wall else { return "Set the clock to keep a count for each day.".into() };
        match (self.today(), self.days.streak(day_of(wall))) {
            (0, _) if self.pomodoro.timer.is_running() && self.pomodoro.phase() == Phase::Work => "Today's first is on its way.".into(),
            (0, 0) => "The first one is the hardest. Enter starts it.".into(),
            (0, n) => format!("{n} day{} in a row. One today keeps it going.", if n == 1 { "" } else { "s" }),
            (t, 0 | 1) => format!("{t} today."),
            (t, n) => format!("{t} today, and {n} days in a row."),
        }
    }

    /// When the running phase ends, as "14:35".
    pub fn ends_at(&self, t: &TimerCore, now: u64) -> Option<String> {
        if !t.is_running() {
            return None;
        }
        let min = (self.wall? + t.remaining_ms(now)?) / 60_000 % 1440;
        Some(format!("{:02}:{:02}", min / 60, min % 60))
    }

    /// The home screen: one card for each kind of timer.
    pub fn home_cards(&self, now: u64) -> [Card; 3] {
        let state = |t: &TimerCore| match t.state() {
            TimerState::Running => "running",
            TimerState::Paused => "paused",
            TimerState::Stopped => "ready",
        };
        let p = &self.pomodoro;
        let s = p.settings();
        let pomodoro = Card {
            title: "Pomodoro",
            state: state(&p.timer),
            time: format_remaining(p.timer.remaining_ms(now).unwrap_or(0)),
            detail: format!("{}, session {} of {}", p.phase().label(), (p.cycle() + 1).min(s.cycles), s.cycles),
            progress: Some(p.timer.progress(now)),
        };
        let sw = &self.stopwatch;
        let detail = match (sw.timer.state(), sw.laps().len()) {
            (TimerState::Stopped, _) => "Counts up, with laps".to_string(),
            (_, 0) => "No laps yet".to_string(),
            (_, n) => format!("Lap {}, {}", n + 1, format_duration(sw.split_ms(now))),
        };
        let stopwatch = Card { title: "Stopwatch", state: state(&sw.timer), time: format_duration(sw.total_ms(now)), detail, progress: None };
        let countdown = match (self.countdowns.active(), self.countdowns.active_name(), self.preset_selected().and_then(|i| self.countdowns.entries().get(i))) {
            (Some(t), Some(name), _) => Card {
                title: "Countdown",
                state: state(t),
                time: format_remaining(t.remaining_ms(now).unwrap_or(0)),
                detail: match self.countdowns.live().len() {
                    0 | 1 => name.to_string(),
                    n => format!("{name}, and {} more", n - 1),
                },
                progress: Some(t.progress(now)),
            },
            (_, _, Some(e)) => Card {
                title: "Countdown",
                state: "ready",
                time: format_duration(e.duration_ms),
                detail: format!("{}, one of {} saved", e.name, self.countdowns.entries().len()),
                progress: Some(0.0),
            },
            _ => Card { title: "Countdown", state: "", time: "--:--".into(), detail: "None saved yet".into(), progress: Some(0.0) },
        };
        [pomodoro, stopwatch, countdown]
    }

    /// The line under the cards: the minutes being typed, or an invitation.
    pub fn quick_line(&self) -> String {
        if self.input.is_empty() {
            "Type a number of minutes for a quick countdown.".into()
        } else {
            format!("{}_ minutes. Enter starts it.", self.input)
        }
    }

    pub fn countdown_rows(&self, now: u64) -> Vec<Row> {
        let live = |at: usize, preset: Option<usize>| {
            let a = &self.countdowns.live()[at];
            let state = match a.timer.state() {
                TimerState::Running => "running",
                TimerState::Paused => "paused",
                TimerState::Stopped => "ready",
            };
            let time = format_remaining(a.timer.remaining_ms(now).unwrap_or(0));
            Row { name: a.name.clone(), time, state, progress: a.timer.progress(now), preset, live: Some(at) }
        };
        let quick = (0..self.countdowns.live().len()).filter(|i| self.countdowns.live()[*i].preset.is_none()).map(|at| live(at, None));
        let presets = self.countdowns.entries().iter().enumerate().map(|(i, e)| match self.countdowns.live_of(i) {
            Some(at) => live(at, Some(i)),
            None => Row { name: e.name.clone(), time: format_duration(e.duration_ms), state: "", progress: 0.0, preset: Some(i), live: None },
        });
        quick.chain(presets).collect()
    }

    /// (preset, on the go) of the marked row.
    fn row(&self) -> Option<(Option<usize>, Option<usize>)> {
        let mut quick = (0..self.countdowns.live().len()).filter(|i| self.countdowns.live()[*i].preset.is_none());
        let n = quick.clone().count();
        if self.cd_sel < n {
            return Some((None, quick.nth(self.cd_sel)));
        }
        let i = self.cd_sel - n;
        (i < self.countdowns.entries().len()).then(|| (Some(i), self.countdowns.live_of(i)))
    }

    fn rows(&self) -> usize { self.countdowns.entries().len() + self.quick_rows() }

    fn quick_rows(&self) -> usize { self.countdowns.live().iter().filter(|a| a.preset.is_none()).count() }

    fn preset_selected(&self) -> Option<usize> { self.row().and_then(|r| r.0) }

    /// Keep the mark on a row that exists.
    fn clamp_row(&mut self) { self.cd_sel = self.cd_sel.min(self.rows().saturating_sub(1)); }

    pub fn settings_rows(&self) -> Vec<String> {
        let s = self.pomodoro.settings();
        let on = |b: bool| if b { "on" } else { "off" };
        let typed = |row: usize, v: u32| {
            if self.settings_sel == row && !self.input.is_empty() {
                format!("{}_", self.input)
            } else {
                v.to_string()
            }
        };
        vec![
            format!("Vibrate on alert: {}", on(self.vibrate)),
            format!("Notification on alert: {}", on(self.notify)),
            format!("Work: {} min", typed(2, s.work_min)),
            format!("Short break: {} min", typed(3, s.short_min)),
            format!("Long break: {} min", typed(4, s.long_min)),
            format!("Long break after: {} sessions", typed(5, s.cycles)),
        ]
    }

    pub fn stopwatch_text(&self, now: u64) -> (String, String) {
        (format_tenths(self.stopwatch.total_ms(now)), format_tenths(self.stopwatch.split_ms(now)))
    }

    pub fn help_text(&self) -> &'static str { help(self.help_return) }

    // ------------------------------------------------------------- clock

    /// How often the shell should tick, in ms; `None` to stop the pump.
    /// In the background it keeps ticking while an alert is armed (0.1
    /// stopped the pump, so alerts fired only after you came back).
    pub fn pump_interval(&self, foreground: bool) -> Option<u64> {
        let armed = self.pomodoro.timer.is_running() || self.countdowns.is_running();
        let stopwatch = self.stopwatch.timer.is_running();
        if foreground && stopwatch && self.screen == ScreenId::Stopwatch && self.menu.is_none() {
            Some(250)
        } else if armed || (foreground && stopwatch) || self.unsaved.is_some() || self.waiting.is_some() || !self.rung.is_empty() {
            Some(1000)
        } else {
            None
        }
    }

    /// Check every timer. Returns alerts for timers that finished.
    pub fn tick(&mut self, now: u64) -> Vec<Alert> {
        let mut alerts = Vec::new();
        if self.pomodoro.timer.is_running() && self.pomodoro.timer.is_expired(now) {
            let late = self.pomodoro.timer.overrun_ms(now);
            if self.pomodoro.phase() == Phase::Work {
                if let Some(wall) = self.wall {
                    self.days.add(day_of(wall.saturating_sub(late)));
                }
            }
            let msg = self.pomodoro.advance(now);
            let (title, text) = msg.split_once(". ").unwrap_or((&msg, ""));
            self.rung.retain(|r| r.countdown);
            self.rung.push(Rung { title: title.into(), text: text.into(), at: now as i64 - late as i64, countdown: false });
            alerts.push(self.alert(msg));
        }
        for (name, late) in self.countdowns.finished(now) {
            self.rung.push(Rung { title: name.clone(), text: "Time's up.".into(), at: now as i64 - late as i64, countdown: true });
            let when = if late < 60_000 { String::new() } else { format!(" It ended {} ago.", ago(late)) };
            alerts.push(self.alert(format!("{name}: time's up.{when}")));
        }
        let extra = self.rung.len().saturating_sub(MAX_RUNG);
        self.rung.drain(..extra);
        if let Some(a) = alerts.last() {
            self.status = a.message.clone();
            self.shaken_at = now;
            self.unsaved = Some(now);
            self.clamp_row();
            if self.screen == ScreenId::CountdownRun && self.countdowns.active().is_none() {
                self.screen = ScreenId::Countdowns;
            }
            // What they were about to do may not make sense any more.
            self.confirm = None;
        } else if let Some(r) = self.rung.last() {
            // Nobody has looked yet.
            let since = (now as i64 - r.at).max(0) as u64;
            if since < SHAKE_FOR_MS && now.saturating_sub(self.shaken_at) >= SHAKE_MS && self.vibrate {
                self.shaken_at = now;
                alerts.push(Alert { message: self.status.clone(), vibrate: true, notify: false });
            } else if since > RUNG_FOR_MS {
                self.rung.clear();
            }
        }
        alerts
    }

    /// Is the finished timer on the screen? Not while something is being typed.
    pub fn ringing(&self) -> bool {
        !self.rung.is_empty() && !matches!(self.screen, ScreenId::NewName | ScreenId::NewDuration | ScreenId::Settings)
    }

    fn rung_key(&mut self, key: Key, now: u64) {
        match key {
            Key::Enter | Key::Backspace | Key::Char(' ') | Key::F(_) => self.rung.clear(),
            // Not quite done yet: that many more minutes.
            Key::Char(c @ '1'..='9') => {
                let minutes = c as u64 - '0' as u64;
                if let Some(at) = self.rung.iter().rposition(|r| r.countdown) {
                    let r = self.rung.remove(at);
                    match self.countdowns.again(&r.title, minutes, now) {
                        Ok(()) => self.status = format!("{}: {minutes} more minute{}.", r.title, if minutes == 1 { "" } else { "s" }),
                        Err(e) => self.status = e.into(),
                    }
                    self.unsaved = Some(now);
                }
            }
            _ => {}
        }
    }

    fn alert(&self, message: String) -> Alert { Alert { message, vibrate: self.vibrate, notify: self.notify } }

    // ------------------------------------------------------------- input

    /// Returns true when the app should hand focus back.
    pub fn on_key(&mut self, key: Key, now: u64) -> bool {
        let leave = self.key(key, now);
        if self.unsaved.is_some() {
            // They changed something before the clock came up: carry on from there.
            self.waiting = None;
        }
        leave
    }

    fn key(&mut self, key: Key, now: u64) -> bool {
        self.status.clear();
        if self.ringing() {
            self.rung_key(key, now);
            return false;
        }
        if let Some((kind, _)) = self.confirm {
            self.confirm_key(kind, key, now);
            return false;
        }
        if self.menu.is_some() {
            self.menu_key(key, now);
            return false;
        }
        match self.screen {
            ScreenId::Home => return self.home_key(key, now),
            ScreenId::Pomodoro => self.pomodoro_key(key, now),
            ScreenId::Stopwatch => self.stopwatch_key(key, now),
            ScreenId::Countdowns => self.countdowns_key(key, now),
            ScreenId::CountdownRun => self.run_key(key, now),
            ScreenId::NewName => self.name_key(key),
            ScreenId::NewDuration => self.duration_key(key),
            ScreenId::Settings => self.settings_key(key),
            ScreenId::Help => {
                if matches!(key, Key::Enter | Key::Backspace | Key::F(1) | Key::F(4)) {
                    self.screen = self.help_return;
                }
            }
        }
        false
    }

    fn open_menu(&mut self, mut items: Vec<(&'static str, Action)>) {
        items.push(("Help", Action::Help));
        self.menu = Some(Menu { items, selected: 0 });
    }

    fn open_settings(&mut self) {
        self.settings_return = self.screen;
        self.settings_sel = 0;
        self.input.clear();
        self.screen = ScreenId::Settings;
    }

    fn home_key(&mut self, key: Key, now: u64) -> bool {
        match key {
            Key::Char(c) if c.is_ascii_digit() => {
                if self.input.len() < 4 {
                    self.input.push(c);
                }
                return false;
            }
            Key::Backspace if !self.input.is_empty() => {
                self.input.pop();
                return false;
            }
            Key::Enter if !self.input.is_empty() => {
                let minutes = self.input.parse().unwrap_or(0);
                self.input.clear();
                self.quick_countdown(minutes, now);
                return false;
            }
            _ => self.input.clear(),
        }
        match key {
            Key::Up => self.home_sel = self.home_sel.saturating_sub(1),
            Key::Down => self.home_sel = (self.home_sel + 1).min(HOME_ITEMS - 1),
            // Start or pause without leaving the home screen.
            Key::Char(' ') | Key::F(2) => {
                self.unsaved = Some(now);
                match self.home_sel {
                    0 => self.pomodoro.timer.toggle(now),
                    1 => self.stopwatch.timer.toggle(now),
                    _ => {
                        if let Some(t) = self.countdowns.active_mut() {
                            t.toggle(now);
                        } else if let Some(i) = self.preset_selected() {
                            self.start_preset(i, now);
                        } else {
                            self.status = "No countdowns saved. Type minutes, or Enter then n".into();
                        }
                    }
                }
            }
            Key::Left | Key::Right if self.home_sel == 2 => self.turn(key),
            Key::Enter if self.home_sel == 2 && self.countdowns.active().is_some() => self.screen = ScreenId::CountdownRun,
            Key::Enter => {
                self.screen = [ScreenId::Pomodoro, ScreenId::Stopwatch, ScreenId::Countdowns][self.home_sel];
                self.lap_scroll = 0;
            }
            Key::Char('s') => self.open_settings(),
            Key::F(1) => self.open_menu(vec![("Settings", Action::Settings)]),
            k if k.is_back() => return true,
            _ => {}
        }
        false
    }

    fn quick_countdown(&mut self, minutes: u64, now: u64) {
        match self.countdowns.start_quick(minutes, now) {
            Ok(()) => self.unsaved = Some(now),
            Err(e) => self.status = e.into(),
        }
        self.home_sel = 2;
    }

    fn start_preset(&mut self, i: usize, now: u64) -> bool {
        match self.countdowns.start(i, now) {
            Ok(()) => {
                self.unsaved = Some(now);
                true
            }
            Err(e) => {
                self.status = e.into();
                false
            }
        }
    }

    /// The next countdown on the go.
    fn turn(&mut self, key: Key) { self.countdowns.turn(if key == Key::Left { -1 } else { 1 }); }

    fn pomodoro_key(&mut self, key: Key, now: u64) {
        match key {
            Key::Enter | Key::Char(' ') | Key::F(2) => {
                self.pomodoro.timer.toggle(now);
                self.unsaved = Some(now);
            }
            Key::Char('r') | Key::F(3) => {
                self.pomodoro.reset();
                self.unsaved = Some(now);
            }
            Key::Char('n') => {
                self.pomodoro.skip();
                self.unsaved = Some(now);
            }
            Key::Char('s') => self.open_settings(),
            Key::F(1) => self.open_menu(vec![
                ("Start / pause", Action::Toggle),
                ("Restart phase", Action::Reset),
                ("Next phase", Action::New),
                ("Settings", Action::Settings),
            ]),
            k if k.is_back() => self.screen = ScreenId::Home,
            _ => {}
        }
    }

    fn stopwatch_key(&mut self, key: Key, now: u64) {
        match key {
            Key::Enter | Key::Char(' ') | Key::F(2) => {
                self.stopwatch.timer.toggle(now);
                self.unsaved = Some(now);
            }
            Key::Char('l') => {
                if self.stopwatch.lap(now) {
                    self.unsaved = Some(now);
                    self.lap_scroll = 0;
                } else if self.stopwatch.timer.is_running() {
                    self.status = "Lap list full".into();
                } else {
                    self.status = "Start the stopwatch to record laps".into();
                }
            }
            Key::Char('r') | Key::F(3) => {
                if !self.stopwatch.laps().is_empty() && !self.stopwatch.timer.is_running() {
                    let n = self.stopwatch.laps().len();
                    self.confirm = Some((ConfirmKind::ResetWatch, format!("Clear the time and {n} lap{}?", if n == 1 { "" } else { "s" })));
                } else if self.stopwatch.reset() {
                    self.unsaved = Some(now);
                } else {
                    self.status = "Pause before resetting".into();
                }
            }
            Key::Up => self.lap_scroll = (self.lap_scroll + 1).min(self.stopwatch.laps().len().saturating_sub(1)),
            Key::Down => self.lap_scroll = self.lap_scroll.saturating_sub(1),
            Key::F(1) => self.open_menu(vec![("Start / pause", Action::Toggle), ("Lap", Action::Lap), ("Reset", Action::Reset)]),
            k if k.is_back() => self.screen = ScreenId::Home,
            _ => {}
        }
    }

    fn countdowns_key(&mut self, key: Key, now: u64) {
        let row = self.row();
        match key {
            Key::Up => self.cd_sel = self.cd_sel.saturating_sub(1),
            Key::Down => {
                self.cd_sel += 1;
                self.clamp_row();
            }
            // Start it and stay, for several at once.
            Key::Char(' ') | Key::F(2) => match row {
                Some((_, Some(at))) => {
                    self.countdowns.show(at);
                    self.run_key(Key::Enter, now);
                }
                Some((Some(i), None)) => {
                    self.start_preset(i, now);
                }
                _ => self.status = "No countdowns yet. Press n to add one".into(),
            },
            Key::Enter if row.is_some() => {
                let open = match row {
                    Some((_, Some(at))) => {
                        self.countdowns.show(at);
                        true
                    }
                    Some((Some(i), None)) => self.start_preset(i, now),
                    _ => false,
                };
                if open {
                    self.screen = ScreenId::CountdownRun;
                }
            }
            Key::Enter => self.status = "No countdowns yet. Press n to add one".into(),
            Key::Char('n') => self.new_countdown(),
            Key::Char('e') => match row {
                Some((Some(i), _)) => {
                    self.editing = Some(i);
                    self.input = self.countdowns.entries()[i].name.clone();
                    self.screen = ScreenId::NewName;
                }
                _ => self.status = "Only saved countdowns can be changed".into(),
            },
            Key::Char('x') => match row {
                Some((_, Some(at))) => {
                    self.countdowns.show(at);
                    self.countdowns.stop();
                    self.unsaved = Some(now);
                    self.clamp_row();
                }
                _ => self.status = "That one isn't running".into(),
            },
            Key::Char('d') => match row {
                Some((Some(i), _)) => {
                    let name = &self.countdowns.entries()[i].name;
                    self.confirm = Some((ConfirmKind::Delete(i), format!("Delete \"{name}\"?")));
                }
                Some(_) => self.status = "That one isn't saved. Press x to stop it".into(),
                None => {}
            },
            Key::Char('s') => self.open_settings(),
            Key::F(1) => self.open_menu(vec![
                ("Start / open", Action::Open),
                ("New countdown", Action::New),
                ("Change it", Action::Edit),
                ("Delete", Action::Delete),
                ("Settings", Action::Settings),
            ]),
            k if k.is_back() => self.screen = ScreenId::Home,
            _ => {}
        }
    }

    fn new_countdown(&mut self) {
        if self.countdowns.is_full() {
            // Check before asking for a name (0.1 dropped the 21st silently).
            self.status = "20 countdowns is the limit; delete one first".into();
            return;
        }
        self.input.clear();
        self.editing = None;
        self.screen = ScreenId::NewName;
    }

    fn run_key(&mut self, key: Key, now: u64) {
        match key {
            Key::Enter | Key::Char(' ') | Key::F(2) => {
                if let Some(t) = self.countdowns.active_mut() {
                    t.toggle(now); // a reset (Stopped) countdown starts too
                    self.unsaved = Some(now);
                }
            }
            Key::Char('r') | Key::F(3) => {
                if let Some(t) = self.countdowns.active_mut() {
                    t.reset();
                    self.unsaved = Some(now);
                }
            }
            Key::Char('x') => {
                self.countdowns.stop();
                self.unsaved = Some(now);
                self.clamp_row();
                self.screen = ScreenId::Countdowns;
            }
            // One more minute.
            Key::Char('+' | '=') | Key::Up => {
                if let Some(t) = self.countdowns.active_mut() {
                    t.extend(60_000, crate::countdown::MAX_DURATION_MS);
                    self.unsaved = Some(now);
                }
            }
            Key::Left | Key::Right => self.turn(key),
            Key::F(1) => self.open_menu(vec![("Start / pause", Action::Toggle), ("Reset", Action::Reset), ("Stop", Action::Stop)]),
            // Back keeps the countdown running; its alert still fires.
            k if k.is_back() => self.screen = ScreenId::Countdowns,
            _ => {}
        }
    }

    fn name_key(&mut self, key: Key) {
        match key {
            Key::Enter => match clean_name(&self.input) {
                Ok(name) => {
                    self.pending_name = name;
                    self.input = match self.editing.and_then(|i| self.countdowns.entries().get(i)) {
                        Some(e) => format_duration(e.duration_ms),
                        None => "05:00".into(),
                    };
                    self.fresh = true;
                    self.screen = ScreenId::NewDuration;
                }
                Err(e) => self.status = e.into(),
            },
            Key::Backspace => {
                self.input.pop();
            }
            Key::F(4) => self.screen = ScreenId::Countdowns,
            Key::Char(c) if typable(c) && self.input.chars().count() < MAX_NAME_CHARS => self.input.push(c),
            _ => {}
        }
    }

    fn duration_key(&mut self, key: Key) {
        // The suggested 05:00 gives way to the first digit typed.
        let fresh = core::mem::take(&mut self.fresh);
        match key {
            Key::Enter => match parse_duration(&self.input) {
                Ok(ms) => {
                    let entry = CountdownEntry { name: core::mem::take(&mut self.pending_name), duration_ms: ms };
                    let done = match self.editing.take() {
                        Some(i) => {
                            self.countdowns.change(i, entry);
                            Ok(i)
                        }
                        None => self.countdowns.add(entry),
                    };
                    match done {
                        Ok(i) => {
                            self.cd_sel = self.quick_rows() + i;
                            self.dirty = true;
                        }
                        Err(e) => self.status = e.into(),
                    }
                    self.screen = ScreenId::Countdowns;
                }
                Err(e) => self.status = e.into(),
            },
            Key::Backspace => {
                self.input.pop();
            }
            Key::F(4) => self.screen = ScreenId::Countdowns,
            Key::Char(c) if (c.is_ascii_digit() || c == ':') && (fresh || self.input.len() < 10) => {
                if fresh {
                    self.input.clear();
                }
                self.input.push(c);
            }
            Key::Char(_) => self.status = "Digits and : only".into(),
            _ => {}
        }
    }

    fn settings_key(&mut self, key: Key) {
        let numeric = self.settings_sel >= 2;
        match key {
            Key::Up | Key::Down => {
                self.input.clear();
                self.settings_sel = if key == Key::Up {
                    self.settings_sel.saturating_sub(1)
                } else {
                    (self.settings_sel + 1).min(SETTINGS_ROWS - 1)
                };
            }
            Key::Enter if !numeric => {
                if self.settings_sel == 0 {
                    self.vibrate = !self.vibrate;
                } else {
                    self.notify = !self.notify;
                }
                self.dirty = true;
            }
            Key::Enter if !self.input.is_empty() => {
                let v: u32 = self.input.parse().unwrap_or(u32::MAX);
                self.input.clear();
                self.set_number(v);
            }
            // With nothing typed, Enter steps up and starts over after the largest.
            Key::Enter if numeric => {
                let range = if self.settings_sel == 5 { CYCLES } else { MINUTES };
                let v = self.number() + 1;
                self.set_number(if range.contains(&v) { v } else { *range.start() });
            }
            Key::Left | Key::Right if numeric => {
                self.input.clear();
                let cur = self.number();
                let v = if key == Key::Left { cur.saturating_sub(1) } else { cur + 1 };
                self.set_number(v);
            }
            Key::Char(c) if numeric && c.is_ascii_digit() && self.input.len() < 3 => self.input.push(c),
            Key::Backspace if !self.input.is_empty() => {
                self.input.pop();
            }
            k if k.is_back() => {
                self.input.clear();
                self.screen = self.settings_return; // 0.1 always went to the mode list
            }
            _ => {}
        }
    }

    fn number(&self) -> u32 {
        let s = self.pomodoro.settings();
        match self.settings_sel {
            2 => s.work_min,
            3 => s.short_min,
            4 => s.long_min,
            _ => s.cycles,
        }
    }

    /// Set the selected numeric setting, refusing out-of-range values with a message.
    fn set_number(&mut self, v: u32) {
        let range = if self.settings_sel == 5 { CYCLES } else { MINUTES };
        if !range.contains(&v) {
            self.status = format!("Must be {} to {}", range.start(), range.end());
            return;
        }
        let mut s: PomodoroSettings = self.pomodoro.settings();
        match self.settings_sel {
            2 => s.work_min = v,
            3 => s.short_min = v,
            4 => s.long_min = v,
            _ => s.cycles = v,
        }
        self.pomodoro.apply_settings(s);
        self.dirty = true;
    }

    fn menu_key(&mut self, key: Key, now: u64) {
        let menu = self.menu.as_mut().expect("menu open");
        match key {
            Key::Up => menu.selected = menu.selected.saturating_sub(1),
            Key::Down => menu.selected = (menu.selected + 1).min(menu.items.len() - 1),
            Key::Enter => {
                let action = menu.items[menu.selected].1;
                self.menu = None;
                self.menu_action(action, now);
            }
            Key::F(1) | Key::F(4) | Key::Backspace => self.menu = None,
            _ => {}
        }
    }

    fn menu_action(&mut self, action: Action, now: u64) {
        let key = match action {
            Action::Help => {
                self.help_return = self.screen;
                self.screen = ScreenId::Help;
                return;
            }
            Action::Settings => {
                self.open_settings();
                return;
            }
            Action::Toggle | Action::Open => Key::Enter,
            Action::Reset => Key::F(3),
            Action::Lap => Key::Char('l'),
            Action::New => Key::Char('n'),
            Action::Edit => Key::Char('e'),
            Action::Delete => Key::Char('d'),
            Action::Stop => Key::Char('x'),
        };
        self.on_key(key, now);
    }

    fn confirm_key(&mut self, kind: ConfirmKind, key: Key, now: u64) {
        let yes = matches!(key, Key::Char('y') | Key::Char('Y') | Key::Enter);
        let no = matches!(key, Key::Char('n') | Key::Char('N') | Key::F(4) | Key::Backspace);
        if !(yes || no) {
            return;
        }
        self.confirm = None;
        if !yes {
            return;
        }
        match kind {
            ConfirmKind::Delete(i) => {
                self.countdowns.delete(i);
                self.clamp_row();
                self.dirty = true;
                self.unsaved = Some(now); // it points into the list
            }
            ConfirmKind::ResetWatch => {
                self.stopwatch.reset();
                self.lap_scroll = 0;
                self.unsaved = Some(now);
            }
        }
    }
}

/// Printable, not an arrow glyph or Apple PUA code.
fn typable(c: char) -> bool { !c.is_control() && !('\u{2190}'..='\u{2193}').contains(&c) && !('\u{E000}'..='\u{F8FF}').contains(&c) }

fn help(screen: ScreenId) -> &'static str {
    match screen {
        ScreenId::Pomodoro => {
            "POMODORO\n\nEnter / Space  Start or pause\nn  Next phase, not counted\nr / F3  Restart this phase\ns  Settings\nF4 / Backspace  Back\n\nWork, short break, work... and a long break after a few. The next phase starts by itself. It keeps running when you leave, and through a restart if the clock is set.\n\nEach finished stretch of work counts for the day."
        }
        ScreenId::Stopwatch => {
            "STOPWATCH\n\nEnter / Space  Start or pause\nl  Lap\nr / F3  Reset (when paused)\nUp / Down  Scroll laps\nF4 / Backspace  Back\n\nWith three laps or more, the quickest and the slowest are marked."
        }
        ScreenId::Countdowns | ScreenId::CountdownRun => {
            "COUNTDOWNS\n\nEnter  Start and open\nSpace  Start or pause, and stay here\nn  New   e  Change   d  Delete\nx  Stop\n\nOn a running one:\nUp or +  One more minute\nLeft / Right  The other ones\nr / F3  From the top\nF4  Back (keeps running)\n\nUp to 8 can run at once."
        }
        _ => {
            "TIMERS\n\nEverything here runs at the same time, and keeps running when you leave the app. When something ends the device shakes and says so.\n\nSpace  Start or pause\nEnter  Open\n25 Enter  A 25 minute countdown\nLeft / Right  Other countdowns\nF1  Menu   s  Settings\nF4 / Backspace  Back / leave"
        }
    }
}
