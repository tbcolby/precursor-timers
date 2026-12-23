//! Named countdown presets, and the countdowns on the go.

use serde::{Deserialize, Serialize};

use crate::timer::TimerCore;

pub const MAX_COUNTDOWNS: usize = 20;
pub const MAX_NAME_CHARS: usize = 20;
/// Longest countdown: 24 hours.
pub const MAX_DURATION_MS: u64 = 24 * 3600 * 1000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountdownEntry {
    pub name: String,
    pub duration_ms: u64,
}

/// Parse `SS`, `MM:SS` or `H:MM:SS`. With a colon, seconds (and minutes when
/// hours are given) must be below 60. The result is 1 s to 24 h.
pub fn parse_duration(s: &str) -> Result<u64, &'static str> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 6) {
        return Err("Use SS, MM:SS or H:MM:SS");
    }
    let n: Vec<u64> = parts.iter().map(|p| p.parse().unwrap_or(u64::MAX)).collect();
    let secs = match n.as_slice() {
        [s] => *s,
        [m, s] if *s < 60 => m * 60 + s,
        [h, m, s] if *s < 60 && *m < 60 => h * 3600 + m * 60 + s,
        _ => return Err("Seconds and minutes must be under 60"),
    };
    match secs.checked_mul(1000) {
        Some(0) => Err("Duration must be at least 1 second"),
        Some(ms) if ms <= MAX_DURATION_MS => Ok(ms),
        _ => Err("Longest countdown is 24 hours"),
    }
}

/// Trim, drop control characters, keep at most 20 characters.
pub fn clean_name(s: &str) -> Result<String, &'static str> {
    let name: String = s.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        Err("Name can't be empty")
    } else {
        Ok(name)
    }
}

/// Countdowns that can be on the go at once.
pub const MAX_LIVE: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct Countdowns {
    entries: Vec<CountdownEntry>,
    live: Vec<Active>,
    /// The one last started or opened: the home screen and the big view show it.
    cur: usize,
}

/// A countdown on the go: a preset, or a quick one that isn't in the list.
#[derive(Clone, Debug)]
pub struct Active {
    pub preset: Option<usize>,
    pub name: String,
    pub timer: TimerCore,
}

impl Countdowns {
    pub fn new(entries: Vec<CountdownEntry>) -> Self { Self { entries, ..Self::default() } }

    pub fn entries(&self) -> &[CountdownEntry] { &self.entries }

    pub fn is_full(&self) -> bool { self.entries.len() >= MAX_COUNTDOWNS }

    pub fn add(&mut self, entry: CountdownEntry) -> Result<usize, &'static str> {
        if self.is_full() {
            return Err("20 countdowns is the limit; delete one first");
        }
        self.entries.push(entry);
        Ok(self.entries.len() - 1)
    }

    /// Change preset `i`. One that is running keeps its time until it is started again.
    pub fn change(&mut self, i: usize, entry: CountdownEntry) {
        for a in self.live.iter_mut().filter(|a| a.preset == Some(i)) {
            a.name.clone_from(&entry.name);
        }
        if let Some(e) = self.entries.get_mut(i) {
            *e = entry;
        }
    }

    /// Delete preset `i`, stopping it if it is on the go.
    pub fn delete(&mut self, i: usize) {
        if i >= self.entries.len() {
            return;
        }
        self.entries.remove(i);
        if let Some(at) = self.live_of(i) {
            self.remove(at);
        }
        for a in &mut self.live {
            a.preset = a.preset.map(|p| if p > i { p - 1 } else { p });
        }
    }

    /// Start preset `i`, or show it if it is on the go already.
    pub fn start(&mut self, i: usize, now: u64) -> Result<(), &'static str> {
        if let Some(at) = self.live_of(i) {
            self.cur = at;
            return Ok(());
        }
        let Some(e) = self.entries.get(i).cloned() else { return Ok(()) };
        self.launch(Some(i), e.name, e.duration_ms, now)
    }

    /// Start a countdown of `minutes` without making a preset of it.
    pub fn start_quick(&mut self, minutes: u64, now: u64) -> Result<(), &'static str> {
        let ms = minutes.saturating_mul(60_000);
        if ms == 0 || ms > MAX_DURATION_MS {
            return Err("1 to 1440 minutes, please");
        }
        self.launch(None, format!("{minutes} min"), ms, now)
    }

    /// Give one that has run out some more time.
    pub fn again(&mut self, name: &str, minutes: u64, now: u64) -> Result<(), &'static str> {
        self.launch(None, name.to_string(), minutes.clamp(1, 1440) * 60_000, now)
    }

    fn launch(&mut self, preset: Option<usize>, name: String, ms: u64, now: u64) -> Result<(), &'static str> {
        if self.live.len() >= MAX_LIVE {
            return Err("8 at once is the limit; stop one first");
        }
        let mut timer = TimerCore::new_countdown(ms);
        timer.start(now);
        self.live.push(Active { preset, name, timer });
        self.cur = self.live.len() - 1;
        Ok(())
    }

    /// Everything on the go, oldest first.
    pub fn live(&self) -> &[Active] { &self.live }

    /// Where preset `i` is in [`live`](Self::live).
    pub fn live_of(&self, i: usize) -> Option<usize> { self.live.iter().position(|a| a.preset == Some(i)) }

    pub fn show(&mut self, at: usize) { self.cur = at.min(self.live.len().saturating_sub(1)); }

    /// The next one on the go, for turning through them.
    pub fn turn(&mut self, by: isize) {
        if !self.live.is_empty() {
            self.cur = (self.cur as isize + by).rem_euclid(self.live.len() as isize) as usize;
        }
    }

    pub fn current(&self) -> usize { self.cur }

    pub fn active(&self) -> Option<&TimerCore> { self.live.get(self.cur).map(|a| &a.timer) }

    pub fn active_mut(&mut self) -> Option<&mut TimerCore> { self.live.get_mut(self.cur).map(|a| &mut a.timer) }

    pub fn active_name(&self) -> Option<&str> { self.live.get(self.cur).map(|a| a.name.as_str()) }

    pub fn is_running(&self) -> bool { self.live.iter().any(|a| a.timer.is_running()) }

    /// Stop and forget the one shown.
    pub fn stop(&mut self) { self.remove(self.cur); }

    fn remove(&mut self, at: usize) {
        if at < self.live.len() {
            self.live.remove(at);
            if self.cur > at || self.cur >= self.live.len() {
                self.cur = self.cur.saturating_sub(1);
            }
        }
    }

    /// Take out the ones that have run out: name, and how long ago.
    pub fn finished(&mut self, now: u64) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        while let Some(at) = self.live.iter().position(|a| a.timer.is_running() && a.timer.is_expired(now)) {
            out.push((self.live[at].name.clone(), self.live[at].timer.overrun_ms(now)));
            self.remove(at);
        }
        out
    }

    pub fn restore(&mut self, live: Vec<Active>, cur: usize) {
        let n = self.entries.len();
        self.live = live.into_iter().take(MAX_LIVE).map(|a| Active { preset: a.preset.filter(|p| *p < n), ..a }).collect();
        self.show(cur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("90"), Ok(90_000));
        assert_eq!(parse_duration("05:00"), Ok(300_000));
        assert_eq!(parse_duration(" 1:02:03 "), Ok(3_723_000));
        assert_eq!(parse_duration("120:00"), Ok(7_200_000));
        // Audit: these were dropped silently or accepted.
        assert!(parse_duration("1:75").is_err());
        assert!(parse_duration("1:2:3:4").is_err());
        assert!(parse_duration("abc").is_err());
        assert!(parse_duration("0").is_err());
        assert!(parse_duration("00:00").is_err());
        assert!(parse_duration("").is_err());
        assert!(parse_duration("-5").is_err());
        assert!(parse_duration("25:00:00").is_err());
        assert!(parse_duration("99999999999999999999").is_err());
        assert_eq!(parse_duration("24:00:00"), Ok(MAX_DURATION_MS));
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Tea  "), Ok("Tea".into()));
        assert_eq!(clean_name(&"福".repeat(30)).unwrap().chars().count(), 20);
        assert!(clean_name(" \u{7} ").is_err());
    }

    #[test]
    fn limit_and_delete_keep_active_index() {
        let mut c = Countdowns::default();
        for i in 0..MAX_COUNTDOWNS {
            c.add(CountdownEntry { name: format!("t{i}"), duration_ms: 1_000 }).unwrap();
        }
        assert!(c.add(CountdownEntry { name: "x".into(), duration_ms: 1 }).is_err());
        c.start(5, 0).unwrap();
        c.delete(2);
        assert_eq!((c.live_of(4), c.active_name()), (Some(0), Some("t5")));
        c.delete(9);
        assert_eq!(c.live_of(4), Some(0));
        c.delete(4);
        assert!(c.active().is_none());
    }

    #[test]
    fn several_at_once() {
        let mut c = Countdowns::new(Vec::new());
        for m in [10, 3, 5] {
            c.start_quick(m, 0).unwrap();
        }
        assert_eq!(c.active_name(), Some("5 min"));
        c.turn(1);
        assert_eq!(c.active_name(), Some("10 min"));
        assert_eq!(c.finished(4 * 60_000), [("3 min".to_string(), 60_000)]);
        assert_eq!(c.active_name(), Some("10 min"), "still the one that was shown");
        assert_eq!(c.finished(60 * 60_000).len(), 2);
        assert!(c.active().is_none() && !c.is_running());
        for _ in 0..MAX_LIVE {
            c.start_quick(1, 0).unwrap();
        }
        assert!(c.start_quick(1, 0).is_err());
    }
}
