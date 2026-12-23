//! What is on the go, saved so that a restart doesn't lose it, and how many
//! Pomodoros each day had.
//!
//! The device's own clock stops at a restart, so times are saved as "this much
//! had passed" plus the wall clock at that moment. The rest is worked out when
//! the app starts again. Without a wall clock a timer comes back paused.

use serde::{Deserialize, Serialize};

use crate::countdown::{clean_name, Active, Countdowns, MAX_DURATION_MS, MAX_LIVE};
use crate::pomodoro::{Phase, Pomodoro};
use crate::timer::{Stopwatch, TimerCore, TimerState, MAX_LAPS};

pub const KEY: &str = "running";
pub const VERSION: u32 = 1;
/// Days of history kept.
pub const MAX_DAYS: usize = 400;
const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snap {
    /// 0 not started, 1 running, 2 paused.
    pub state: u8,
    pub elapsed_ms: u64,
    pub target_ms: Option<u64>,
}

impl Snap {
    pub fn of(t: &TimerCore, now: u64) -> Self {
        let state = match t.state() {
            TimerState::Stopped => 0,
            TimerState::Running => 1,
            TimerState::Paused => 2,
        };
        Self { state, elapsed_ms: t.elapsed_ms(now), target_ms: t.target_ms() }
    }

    /// `away`: how long the device was off, or `None` if nobody knows.
    fn timer(&self, now: u64, away: Option<u64>) -> TimerCore {
        let target = self.target_ms.map(|t| t.clamp(1, MAX_DURATION_MS));
        let state = match (self.state, away) {
            (1, Some(_)) => TimerState::Running,
            (1 | 2, _) => TimerState::Paused,
            _ => TimerState::Stopped,
        };
        let more = if state == TimerState::Running { away.unwrap_or(0) } else { 0 };
        TimerCore::restore(state, self.elapsed_ms.saturating_add(more), target, now)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveSnap {
    pub name: String,
    pub preset: Option<usize>,
    pub timer: Snap,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Running {
    pub version: u32,
    /// Local wall clock when this was saved.
    pub saved_at: Option<u64>,
    /// 0 work, 1 short break, 2 long break.
    pub phase: u8,
    pub cycle: u32,
    pub pomodoro: Snap,
    pub stopwatch: Snap,
    pub laps: Vec<u64>,
    pub live: Vec<LiveSnap>,
    pub current: usize,
    pub days: History,
}

impl Running {
    pub fn of(p: &Pomodoro, s: &Stopwatch, c: &Countdowns, days: &History, now: u64, wall: Option<u64>) -> Self {
        Self {
            version: VERSION,
            saved_at: wall,
            phase: p.phase() as u8,
            cycle: p.cycle(),
            pomodoro: Snap::of(&p.timer, now),
            stopwatch: Snap::of(&s.timer, now),
            laps: s.laps().to_vec(),
            live: c
                .live()
                .iter()
                .map(|a| LiveSnap { name: a.name.clone(), preset: a.preset, timer: Snap::of(&a.timer, now) })
                .collect(),
            current: c.current(),
            days: days.clone(),
        }
    }

    /// Damaged or newer data gives `None`: the app starts with nothing on the go.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r: Self = serde_json::from_slice(bytes).ok()?;
        if r.version > VERSION {
            return None;
        }
        r.days.tidy();
        Some(r)
    }

    pub fn encode(&self) -> Vec<u8> { serde_json::to_vec(self).expect("plain struct always serializes") }

    /// Is anything counting?
    pub fn any_running(&self) -> bool {
        self.pomodoro.state == 1 || self.stopwatch.state == 1 || self.live.iter().any(|l| l.timer.state == 1)
    }

    /// Time since this was saved. A clock that was set back counts as none.
    pub fn away(&self, wall: Option<u64>) -> Option<u64> { Some(wall?.saturating_sub(self.saved_at?)) }

    pub fn restore(&self, p: &mut Pomodoro, s: &mut Stopwatch, c: &mut Countdowns, now: u64, away: Option<u64>) {
        let phase = match self.phase {
            1 => Phase::ShortBreak,
            2 => Phase::LongBreak,
            _ => Phase::Work,
        };
        p.restore(phase, self.cycle, self.pomodoro.timer(now, away));
        let mut watch = self.stopwatch;
        watch.target_ms = None;
        s.restore(watch.timer(now, away), self.laps.iter().copied().take(MAX_LAPS).collect());
        let live = self.live.iter().take(MAX_LIVE).filter(|l| l.timer.target_ms.is_some_and(|t| t > 0)).filter_map(|l| {
            let name = clean_name(&l.name).ok()?;
            Some(Active { preset: l.preset, name, timer: l.timer.timer(now, away) })
        });
        c.restore(live.collect(), self.current);
    }
}

/// Pomodoros finished on each day, oldest first. Days count from 1 January 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History(Vec<(u64, u32)>);

pub fn day_of(wall: u64) -> u64 { wall / DAY_MS }

impl History {
    fn tidy(&mut self) {
        self.0.sort_unstable_by_key(|d| d.0);
        self.0.dedup_by_key(|d| d.0);
        let extra = self.0.len().saturating_sub(MAX_DAYS);
        self.0.drain(..extra);
    }

    pub fn add(&mut self, day: u64) {
        match self.0.iter_mut().find(|d| d.0 == day) {
            Some(d) => d.1 = d.1.saturating_add(1),
            None => {
                self.0.push((day, 1));
                self.tidy();
            }
        }
    }

    pub fn on(&self, day: u64) -> u32 { self.0.iter().find(|d| d.0 == day).map_or(0, |d| d.1) }

    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    /// The last `n` days, today last.
    pub fn last(&self, today: u64, n: u64) -> Vec<u32> { (0..n).rev().map(|b| today.checked_sub(b).map_or(0, |d| self.on(d))).collect() }

    /// Days in a row with at least one. Today may still be empty.
    pub fn streak(&self, today: u64) -> u32 {
        let mut day = if self.on(today) > 0 { Some(today) } else { today.checked_sub(1) };
        let mut n = 0;
        while let Some(d) = day.filter(|d| self.on(*d) > 0) {
            n += 1;
            day = d.checked_sub(1);
        }
        n
    }
}

/// "12 minutes", "2 hours", "3 days".
pub fn ago(ms: u64) -> String {
    let m = ms / 60_000;
    let (n, unit) = match m {
        0..=59 => (m.max(1), "minute"),
        60..=2879 => (m / 60, "hour"),
        _ => (m / 1440, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::countdown::CountdownEntry;
    use crate::pomodoro::PomodoroSettings;

    const MIN: u64 = 60_000;
    const WALL: u64 = 1_798_000_000_000;

    fn set() -> (Pomodoro, Stopwatch, Countdowns) {
        let c = Countdowns::new(vec![CountdownEntry { name: "Tea".into(), duration_ms: 4 * MIN }]);
        (Pomodoro::new(PomodoroSettings::default()), Stopwatch::default(), c)
    }

    #[test]
    fn timers_carry_on_through_a_restart() {
        let (mut p, mut s, mut c) = set();
        p.timer.start(0);
        s.timer.start(0);
        s.lap(MIN);
        c.start(0, 0).unwrap();
        c.start_quick(30, 0).unwrap();
        let bytes = Running::of(&p, &s, &c, &History::default(), 2 * MIN, Some(WALL)).encode();
        // Off for a minute; the device's own clock starts again from nothing.
        let r = Running::decode(&bytes).unwrap();
        let (mut p, mut s, mut c) = set();
        r.restore(&mut p, &mut s, &mut c, 500, r.away(Some(WALL + MIN)));
        assert_eq!(p.timer.remaining_ms(500), Some(22 * MIN));
        assert_eq!(s.total_ms(500), 3 * MIN);
        assert_eq!((s.laps(), s.split_ms(500)), (&[MIN][..], 2 * MIN));
        assert_eq!(c.live()[0].timer.remaining_ms(500), Some(MIN));
        assert_eq!(c.active_name(), Some("30 min"));
        assert!(p.timer.is_running() && s.timer.is_running() && c.is_running());
    }

    #[test]
    fn without_a_clock_they_come_back_paused() {
        let (mut p, mut s, mut c) = set();
        p.timer.start(0);
        let r = Running::of(&p, &s, &c, &History::default(), 10 * MIN, None);
        r.restore(&mut p, &mut s, &mut c, 7, r.away(Some(WALL)));
        assert_eq!((p.timer.state(), p.timer.remaining_ms(99)), (TimerState::Paused, Some(15 * MIN)));
        assert_eq!(s.timer.state(), TimerState::Stopped);
        // Set back while it was off: nothing is added, nothing is lost.
        let r = Running { saved_at: Some(WALL), ..r };
        assert_eq!(r.away(Some(WALL - MIN)), Some(0));
    }

    #[test]
    fn garbage_never_stops_the_app() {
        assert_eq!(Running::decode(b"\x00\xff"), None);
        assert_eq!(Running::decode(br#"{"version":9}"#), None);
        assert_eq!(Running::decode(b"[]").map(|r| r.live.len()).unwrap_or(0), 0);
        let j = br#"{"version":1,"phase":77,"cycle":4000000000,"saved_at":18446744073709551615,"laps":[18446744073709551615,18446744073709551615],
            "pomodoro":{"state":1,"elapsed_ms":18446744073709551615,"target_ms":0},"stopwatch":{"state":1,"elapsed_ms":18446744073709551615,"target_ms":5},
            "live":[{"name":"","timer":{"state":1,"target_ms":5}},{"name":"x","preset":99,"timer":{"state":1,"target_ms":18446744073709551615}}],
            "current":88,"days":[[5,1],[2,3],[5,9]]}"#;
        let r = Running::decode(j).unwrap();
        let (mut p, mut s, mut c) = set();
        r.restore(&mut p, &mut s, &mut c, u64::MAX, r.away(Some(3)));
        assert_eq!((c.live().len(), c.live()[0].preset, c.active_name()), (1, None, Some("x")));
        assert!(p.cycle() < p.settings().cycles);
        s.split_ms(u64::MAX);
        assert_eq!(r.days.last(5, 4), [3, 0, 0, 1]);
        let whole = Running::of(&p, &s, &c, &r.days, 5, Some(WALL)).encode();
        for cut in 0..whole.len() {
            Running::decode(&whole[..cut]);
        }
    }

    #[test]
    fn days_and_streaks() {
        let mut h = History::default();
        for d in [10, 11, 13, 14, 14, 15] {
            h.add(d);
        }
        assert_eq!((h.on(14), h.streak(15), h.streak(16), h.streak(17)), (2, 3, 3, 0));
        for d in 0..1000 {
            h.add(d);
        }
        assert_eq!(h.0.len(), MAX_DAYS);
        assert_eq!(h.on(999), 1);
        assert_eq!((ago(20_000), ago(90 * MIN), ago(3 * DAY_MS)), ("1 minute".into(), "1 hour".into(), "3 days".into()));
    }
}
