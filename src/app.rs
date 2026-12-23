//! Glue: clock, pump, storage and alerts around `timer-core`.

use std::sync::mpsc::{channel, Sender};

use precursor_appkit::keys::Key;
use precursor_appkit::pump::Pump;
use precursor_appkit::screen::Screen;
use precursor_appkit::store::Store;
use timer_core::clock::SuspendSafeClock;
use timer_core::running::{self, Running};
use timer_core::saved::{Saved, KEY, LEGACY_ALERTS, LEGACY_COUNTDOWNS, LEGACY_POMODORO};
use timer_core::{Alert, Timers};

pub struct App {
    screen: Screen,
    timers: Timers,
    store: Store,
    /// Saved data couldn't be read; don't overwrite it.
    read_only: bool,
    /// False if the record of what was running couldn't be read.
    running_ours: bool,
    pump: Pump,
    pump_ms: Option<u64>,
    foreground: bool,
    tt: ticktimer_server::Ticktimer,
    wall: llio::LocalTime,
    clock: SuspendSafeClock,
    alerts: Sender<Alert>,
}

/// Alerts run on their own thread: the notification modal blocks until it
/// is dismissed, and the main loop must keep ticking meanwhile.
fn spawn_alert_thread() -> Sender<Alert> {
    let (tx, rx) = channel::<Alert>();
    std::thread::spawn(move || {
        let xns = xous_names::XousNames::new().unwrap();
        let llio = llio::Llio::new(&xns);
        let modals = modals::Modals::new(&xns).expect("timers: no modals server");
        while let Ok(alert) = rx.recv() {
            if alert.vibrate {
                llio.vibe(llio::VibePattern::Double).ok();
            }
            if alert.notify {
                modals.show_notification(&alert.message, None).ok();
            }
        }
    });
    tx
}

fn load(store: &Store) -> (Saved, Option<&'static str>) {
    match store.read_bytes(KEY) {
        Ok(Some(bytes)) => match Saved::decode(&bytes) {
            Ok(s) => (s, None),
            Err(e) => (Saved::default(), Some(e.message())),
        },
        Ok(None) => {
            let get = |k: &str| store.read_bytes(k);
            let (Ok(p), Ok(a), Ok(c)) = (get(LEGACY_POMODORO), get(LEGACY_ALERTS), get(LEGACY_COUNTDOWNS)) else {
                // Moving only some of them would delete the rest.
                return (Saved::default(), Some("Saved settings unreadable; changes won't be saved"));
            };
            let migrate = p.is_some() || a.is_some() || c.is_some();
            if !migrate {
                return (Saved::first_run(), None);
            }
            let saved = Saved::from_legacy(p.as_deref(), a.as_deref(), c.as_deref());
            if store.write_bytes(KEY, &saved.encode()).is_ok() {
                for k in [LEGACY_POMODORO, LEGACY_ALERTS, LEGACY_COUNTDOWNS] {
                    store.delete(k).ok();
                }
            }
            (saved, None)
        }
        Err(e) => {
            log::warn!("timers: settings read failed: {:?}", e.kind());
            (Saved::default(), Some("Saved settings unreadable; changes won't be saved"))
        }
    }
}

/// Where a record that can't be read is kept, in case someone wants to rescue it.
const UNREADABLE: &str = "running-unreadable";

/// What was on the go. Damaged data is put aside, so that the app can carry on saving.
/// `Err` if it couldn't be read at all, and so must not be written over.
fn load_running(store: &Store) -> std::io::Result<Option<Running>> {
    let Some(bytes) = store.read_bytes(running::KEY)? else { return Ok(None) };
    let r = Running::decode(&bytes);
    if r.is_none() {
        log::warn!("timers: couldn't read what was running");
        store.write_bytes(UNREADABLE, &bytes)?;
    }
    Ok(r)
}

impl App {
    pub fn new(screen: Screen, store: Store, pump: Pump) -> Self {
        let (saved, problem) = load(&store);
        let mut timers = Timers::new(saved);
        if let Some(p) = problem {
            timers.set_status(p);
        }
        let mut app = Self {
            screen,
            timers,
            store,
            read_only: problem.is_some(),
            running_ours: true,
            pump,
            pump_ms: None,
            // Apps start with the device, long before anybody opens them.
            foreground: false,
            tt: ticktimer_server::Ticktimer::new().expect("timers: no ticktimer"),
            wall: llio::LocalTime::new(),
            clock: SuspendSafeClock::default(),
            alerts: spawn_alert_thread(),
        };
        let now = app.now();
        app.restore_running(now);
        // Whatever is on the go rings on time even if nobody opens the app.
        app.update_pump();
        app
    }

    pub fn screen(&self) -> &Screen { &self.screen }

    fn restore_running(&mut self, now: u64) {
        let read = load_running(&self.store);
        self.running_ours = read.is_ok();
        match read {
            Ok(Some(r)) => self.timers.restore(r, now),
            Ok(None) => {}
            Err(e) => {
                log::warn!("timers: couldn't read what was running: {:?}", e.kind());
                self.timers.set_status("Couldn't read what was running. It was left alone.");
            }
        }
    }

    /// Monotonic ms that keeps counting across suspend.
    fn now(&mut self) -> u64 {
        let tick = self.tt.elapsed_ms();
        let wall = self.wall.get_local_time_ms();
        let now = self.clock.now(tick, wall);
        self.timers.set_wall(wall, now);
        now
    }

    fn save_running(&mut self, now: u64, hurry: bool) {
        if let Some(r) = self.timers.take_unsaved(now, hurry).filter(|_| self.running_ours) {
            if let Err(e) = self.store.write_bytes(running::KEY, &r.encode()) {
                log::warn!("timers: couldn't save what is running: {:?}", e.kind());
                self.timers.save_later(now + 60_000);
            }
        }
    }

    /// Run, retime or stop the pump to match what the timers need.
    fn update_pump(&mut self) {
        let want = self.timers.pump_interval(self.foreground);
        if want == self.pump_ms {
            return;
        }
        match want {
            Some(ms) => {
                self.pump.set_interval(ms as usize);
                self.pump.run();
            }
            None => self.pump.stop(),
        }
        self.pump_ms = want;
    }

    fn save_if_dirty(&mut self) {
        if !self.timers.take_dirty() {
            return;
        }
        if self.read_only {
            self.timers.set_status("Not saved: stored settings are unreadable");
            return;
        }
        if let Err(e) = self.store.write_bytes(KEY, &self.timers.saved().encode()) {
            log::warn!("timers: save failed: {:?}", e.kind());
            self.timers.mark_dirty();
            self.timers.set_status("Not saved: storage is full or failing. Will try again.");
        }
    }

    /// Returns true when the app should hand focus back.
    pub fn on_key(&mut self, key: Key) -> bool {
        let now = self.now();
        let leave = self.timers.on_key(key, now);
        self.save_if_dirty();
        self.update_pump();
        leave
    }

    pub fn tick(&mut self) {
        let now = self.now();
        for mut alert in self.timers.tick(now) {
            log::info!("timers: alert");
            // On our own screen the app says it itself, bigger.
            alert.notify &= !(self.foreground && self.timers.ringing());
            self.alerts.send(alert).ok();
        }
        self.save_running(now, false);
        self.update_pump();
        self.draw();
    }

    pub fn set_foreground(&mut self, fg: bool) {
        self.foreground = fg;
        if fg {
            self.screen.refresh_size();
            self.draw();
        } else {
            let now = self.now();
            self.save_running(now, true);
        }
        // Background keeps the pump only while an alert is armed.
        self.update_pump();
    }

    pub fn reload(&mut self) {
        let (saved, problem) = load(&self.store);
        self.read_only = problem.is_some();
        self.timers.reload(saved);
        if !self.timers.busy() {
            let now = self.now();
            self.restore_running(now);
        }
        if let Some(p) = problem {
            self.timers.set_status(p);
        }
        self.update_pump();
        self.draw();
    }

    /// Drawing is skipped in the background.
    pub fn draw(&mut self) {
        if self.foreground {
            let now = self.now();
            crate::ui::draw(&self.screen, &self.timers, now);
        }
    }

    pub fn quit(self) { self.pump.quit(); }
}
