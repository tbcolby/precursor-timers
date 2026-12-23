//! Key-and-clock sequences as the device delivers them.

use precursor_appkit_core::keys::Key;

use crate::app::{ScreenId, Timers};
use crate::saved::Saved;
use crate::timer::TimerState;

const MIN: u64 = 60_000;
const F1: Key = Key::F(1);
const F3: Key = Key::F(3);
const F4: Key = Key::F(4);

fn app() -> Timers { Timers::new(Saved::default()) }

fn open(t: &mut Timers, item: usize) {
    for _ in 0..3 {
        t.on_key(Key::Up, 0);
    }
    for _ in 0..item {
        t.on_key(Key::Down, 0);
    }
    t.on_key(Key::Enter, 0);
}

fn typ(t: &mut Timers, s: &str) {
    for c in s.chars() {
        t.on_key(Key::Char(c), 0);
    }
}

fn add_countdown(t: &mut Timers, name: &str, dur: &str) {
    t.on_key(Key::Char('n'), 0);
    typ(t, name);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.screen(), ScreenId::NewDuration);
    for _ in 0..10 {
        t.on_key(Key::Backspace, 0);
    }
    typ(t, dur);
    t.on_key(Key::Enter, 0);
}

#[test]
fn pomodoro_alert_fires_from_background() {
    // Audit: the pump stopped on background and only the visible mode was
    // checked, so a Pomodoro finished silently while another app was in front.
    let mut t = app();
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pump_interval(true), Some(1000));
    t.on_key(F4, 0);
    assert!(t.on_key(F4, 0), "leave the app from home");
    assert_eq!(t.pump_interval(false), Some(1000), "armed: keep ticking in the background");
    assert!(t.tick(24 * MIN).is_empty());
    let alerts = t.tick(25 * MIN);
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].message.contains("Short break"));
    assert!(alerts[0].vibrate && alerts[0].notify);
    assert!(t.pomodoro.timer.is_running(), "next phase starts");
}

#[test]
fn countdown_alert_fires_from_another_screen() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "Tea", "3:00");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.screen(), ScreenId::CountdownRun);
    t.on_key(F4, 0); // back to list, still running
    t.on_key(F4, 0);
    open(&mut t, 1); // stopwatch screen
    assert!(t.countdowns.is_running());
    let alerts = t.tick(3 * MIN);
    assert_eq!(alerts[0].message, "Tea: time's up.");
    assert!(t.countdowns.active().is_none());
    assert_eq!(t.status(), "Tea: time's up.");
}

#[test]
fn pump_stops_when_nothing_to_do() {
    let mut t = app();
    assert_eq!(t.pump_interval(true), None);
    open(&mut t, 1);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pump_interval(true), Some(250), "stopwatch on screen: tenths at 4 Hz");
    assert!(t.take_unsaved(0, true).is_some());
    assert_eq!(t.pump_interval(false), None, "stopwatch alone has no alert");
    t.on_key(F4, 0);
    assert_eq!(t.pump_interval(true), Some(1000), "home shows the running stopwatch");
    open(&mut t, 1);
    t.on_key(Key::Enter, 1_000);
    t.take_unsaved(1_000, true);
    assert_eq!(t.pump_interval(true), None);
}

#[test]
fn alerts_respect_settings() {
    let mut t = app();
    t.on_key(Key::Char('s'), 0);
    t.on_key(Key::Enter, 0); // vibrate off
    assert!(t.take_dirty());
    assert!(!t.take_dirty(), "dirty is reported once");
    t.on_key(F4, 0);
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    let a = t.tick(25 * MIN);
    assert!(!a[0].vibrate && a[0].notify);
}

#[test]
fn settings_return_to_previous_screen_and_timer_keeps_running() {
    // Audit: Settings from a running Pomodoro froze it and exited to the mode list.
    let mut t = app();
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Char('s'), MIN);
    assert_eq!(t.screen(), ScreenId::Settings);
    assert_eq!(t.pump_interval(true), Some(1000));
    t.on_key(Key::Backspace, MIN);
    assert_eq!(t.screen(), ScreenId::Pomodoro);
    assert!(t.pomodoro.timer.is_running());
    assert_eq!(t.tick(25 * MIN).len(), 1);
}

#[test]
fn enter_steps_a_number_in_settings() {
    let mut t = app();
    t.on_key(Key::Char('s'), 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Down, 0); // Work
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pomodoro.settings().work_min, 26);
    typ(&mut t, "180");
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pomodoro.settings().work_min, 1, "after the largest it starts over");
}

#[test]
fn settings_validate_typed_numbers() {
    // Audit: 0 was accepted and a parse failure silently became the default.
    let mut t = app();
    t.on_key(Key::Char('s'), 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Down, 0); // Work
    typ(&mut t, "0");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.status(), "Must be 1 to 180");
    assert_eq!(t.pomodoro.settings().work_min, 25);
    typ(&mut t, "999");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pomodoro.settings().work_min, 25);
    typ(&mut t, "abc50");
    assert_eq!(t.input(), "50", "letters ignored");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pomodoro.settings().work_min, 50);
    assert_eq!(t.pomodoro.timer.target_ms(), Some(50 * MIN));
    t.on_key(Key::Right, 0);
    assert_eq!(t.pomodoro.settings().work_min, 51);
    for _ in 0..3 {
        t.on_key(Key::Down, 0);
    }
    for _ in 0..20 {
        t.on_key(Key::Right, 0);
    }
    assert_eq!(t.pomodoro.settings().cycles, 12, "cycles capped");
    assert_eq!(t.status(), "Must be 1 to 12");
    assert_eq!(t.saved().pomodoro.work_min, 51);
}

#[test]
fn countdown_reset_then_enter_starts() {
    // Audit: after 'r' the countdown was Stopped and Enter did nothing.
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "Eggs", "7:00");
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Char('r'), MIN);
    assert_eq!(t.countdowns.active().unwrap().state(), TimerState::Stopped);
    assert_eq!(t.countdowns.active().unwrap().remaining_ms(MIN), Some(7 * MIN));
    t.on_key(Key::Enter, 2 * MIN);
    assert!(t.countdowns.is_running());
    assert_eq!(t.countdowns.active().unwrap().remaining_ms(3 * MIN), Some(6 * MIN));
}

#[test]
fn countdown_pause_resume_across_ticks() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "Run", "10:00");
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Enter, 4 * MIN); // pause with 6 left
    assert!(t.take_unsaved(4 * MIN, true).is_some());
    assert_eq!(t.pump_interval(false), None, "paused countdown arms nothing");
    assert!(t.tick(60 * MIN).is_empty());
    t.on_key(Key::F(2), 60 * MIN); // resume
    assert!(t.tick(65 * MIN).is_empty());
    assert_eq!(t.tick(66 * MIN).len(), 1);
    assert_eq!(t.screen(), ScreenId::Countdowns, "run screen closes on expiry");
}

#[test]
fn invalid_countdown_input_is_explained() {
    // Audit: bad durations and the 21st timer were dropped silently.
    let mut t = app();
    open(&mut t, 2);
    t.on_key(Key::Char('n'), 0);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.status(), "Name can't be empty");
    typ(&mut t, "Tea");
    t.on_key(Key::Left, 0); // arrows aren't typed
    t.on_key(Key::Char('\u{F702}'), 0);
    t.on_key(Key::Enter, 0);
    assert_eq!(t.pending_name(), "Tea");
    for _ in 0..10 {
        t.on_key(Key::Backspace, 0);
    }
    typ(&mut t, "1:75");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.screen(), ScreenId::NewDuration);
    assert!(t.status().contains("under 60"));
    t.on_key(Key::Char('x'), 0);
    assert_eq!(t.status(), "Digits and : only");
    t.on_key(F4, 0);
    assert_eq!(t.screen(), ScreenId::Countdowns);
    assert!(t.countdowns.entries().is_empty());
    for i in 0..20 {
        add_countdown(&mut t, &format!("t{i}"), "1");
    }
    t.on_key(Key::Char('n'), 0);
    assert_eq!(t.screen(), ScreenId::Countdowns);
    assert!(t.status().contains("limit"));
}

#[test]
fn long_unicode_name_is_char_truncated() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, &"福".repeat(30), "5");
    assert_eq!(t.countdowns.entries()[0].name.chars().count(), 20);
}

#[test]
fn two_run_at_once_and_delete_asks() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "A", "60");
    add_countdown(&mut t, "B", "60");
    assert!(t.take_dirty());
    t.on_key(Key::Up, 0);
    t.on_key(Key::Enter, 0); // start A
    t.on_key(Key::Backspace, 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Char(' '), 0); // B while A runs
    assert_eq!(t.countdown_rows(0).iter().map(|r| r.state).collect::<Vec<_>>(), ["running", "running"]);
    t.on_key(Key::Char('x'), 0);
    assert_eq!(t.countdowns.active_name(), Some("A"));
    t.on_key(Key::Char('d'), 0);
    assert!(t.confirm_text().unwrap().contains("Delete \"B\""));
    t.on_key(F4, 0);
    assert_eq!(t.countdowns.entries().len(), 2);
    t.on_key(Key::Char('d'), 0);
    t.on_key(Key::Char('y'), 0);
    assert_eq!(t.countdowns.entries().len(), 1);
    assert!(t.take_dirty());
    assert_eq!(t.countdowns.active_name(), Some("A"));
}

#[test]
fn stopwatch_laps_and_reset_feedback() {
    let mut t = app();
    open(&mut t, 1);
    t.on_key(Key::Char('l'), 0);
    assert!(t.status().contains("Start"));
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Char('l'), 3_000);
    t.on_key(Key::Char('l'), 5_500);
    assert_eq!(t.stopwatch.laps(), [3_000, 2_500]);
    assert_eq!(t.stopwatch_text(6_000), ("00:06.0".into(), "00:00.5".into()));
    t.on_key(F3, 7_000);
    assert_eq!(t.status(), "Pause before resetting");
    t.on_key(Key::Enter, 7_000);
    t.on_key(Key::Char('r'), 8_000);
    assert!(t.confirm_text().unwrap().contains("2 laps"));
    t.on_key(Key::Enter, 8_000);
    assert!(t.stopwatch.laps().is_empty());
}

#[test]
fn every_screen_has_a_back_key() {
    let mut t = app();
    for item in 0..3 {
        open(&mut t, item);
        assert_ne!(t.screen(), ScreenId::Home);
        t.on_key(Key::Backspace, 0);
        assert_eq!(t.screen(), ScreenId::Home);
    }
    t.on_key(F1, 0);
    assert!(t.menu().is_some());
    t.on_key(F4, 0);
    assert!(t.menu().is_none());
    t.on_key(F1, 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Enter, 0); // Help
    assert_eq!(t.screen(), ScreenId::Help);
    assert!(!t.help_text().contains("Quit"));
    t.on_key(Key::Backspace, 0);
    assert_eq!(t.screen(), ScreenId::Home);
    // F4 at home leaves (relinquish focus), it doesn't stop timers
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    t.on_key(F4, 0);
    assert!(t.on_key(F4, 0));
    assert!(t.pomodoro.timer.is_running());
}

#[test]
fn home_cards_show_running_timers() {
    let mut t = app();
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    t.on_key(F4, 0);
    let cards = t.home_cards(MIN);
    assert_eq!((cards[0].time.as_str(), cards[0].state), ("24:00", "running"));
    assert_eq!(cards[0].detail, "Work, session 1 of 4");
    assert_eq!(cards[2].time, "--:--");
}

#[test]
fn space_starts_and_pauses_from_home() {
    let mut t = Timers::new(Saved::first_run());
    t.on_key(Key::Char(' '), 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Char(' '), 0);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Char(' '), 0);
    let c = t.home_cards(61_000);
    assert_eq!([c[0].time.as_str(), c[1].time.as_str(), c[2].time.as_str()], ["23:59", "01:01", "04:59"]);
    assert_eq!(c[2].detail, "Soft egg");
    t.on_key(Key::Char(' '), 61_000);
    assert_eq!(t.home_cards(500_000)[2].state, "paused");
    assert_eq!(t.home_cards(500_000)[2].time, "04:59");
    assert_eq!(t.screen(), ScreenId::Home);
}

#[test]
fn typed_minutes_start_a_quick_countdown() {
    let mut t = Timers::new(Saved::first_run());
    typ(&mut t, "12");
    assert!(t.quick_line().starts_with("12_"));
    t.on_key(Key::Enter, 0);
    assert_eq!(t.home_cards(0)[2].time, "12:00");
    assert_eq!(t.countdowns.live()[0].preset, None, "not one of the saved ones");
    assert!(!t.take_dirty(), "and not saved");
    // A second one runs next to it.
    typ(&mut t, "3");
    t.on_key(Key::Enter, MIN);
    let c = &t.home_cards(MIN)[2];
    assert_eq!((c.time.as_str(), c.detail.as_str()), ("03:00", "3 min, and 1 more"));
    t.on_key(Key::Left, MIN);
    assert_eq!(t.home_cards(MIN)[2].time, "11:00");
    assert_eq!(t.tick(4 * MIN)[0].message, "3 min: time's up.");
    t.on_key(Key::Enter, 4 * MIN);
    assert_eq!(t.tick(12 * MIN)[0].message, "12 min: time's up.");
    t.on_key(Key::Enter, 12 * MIN);
    typ(&mut t, "0");
    t.on_key(Key::Enter, 0);
    assert!(t.countdowns.active().is_none() && t.status().contains("1 to 1440"));
    // Backspace edits the number before it leaves the app.
    typ(&mut t, "7");
    assert!(!t.on_key(Key::Backspace, 0));
    assert!(t.on_key(Key::Backspace, 0));
}

#[test]
fn a_key_in_the_last_second_does_not_swallow_the_alert() {
    // Enter after the time ran out but before the tick paused it at 00:00 for good.
    let mut t = app();
    open(&mut t, 0);
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Enter, 25 * MIN + 400);
    assert_eq!(t.tick(25 * MIN + 1000).len(), 1);
}

#[test]
fn the_suggested_duration_is_replaced_by_typing() {
    let mut t = app();
    open(&mut t, 2);
    t.on_key(Key::Char('n'), 0);
    typ(&mut t, "Tea");
    t.on_key(Key::Enter, 0);
    typ(&mut t, "3:30");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.countdowns.entries()[0].duration_ms, 210_000);
}

#[test]
fn a_failed_save_is_tried_again() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "Tea", "4:00");
    assert!(t.take_dirty());
    t.mark_dirty();
    t.on_key(Key::Up, 0);
    assert!(t.take_dirty());
}

#[test]
fn reload_keeps_running_countdown_if_list_unchanged() {
    let mut t = app();
    open(&mut t, 2);
    add_countdown(&mut t, "A", "60");
    t.on_key(Key::Enter, 0);
    let saved = t.saved();
    t.reload(saved);
    assert!(t.countdowns.is_running());
    t.reload(Saved::default());
    assert!(t.countdowns.active().is_none());
    assert_eq!(t.screen(), ScreenId::Countdowns);
}

#[test]
fn menu_actions_route_to_keys() {
    let mut t = app();
    open(&mut t, 1);
    t.on_key(F1, 0);
    t.on_key(Key::Enter, 0); // Start / pause
    assert!(t.stopwatch.timer.is_running());
    t.on_key(F1, 1_000);
    t.on_key(Key::Down, 1_000);
    t.on_key(Key::Enter, 1_000); // Lap
    assert_eq!(t.stopwatch.laps(), [1_000]);
}

/// Off and on again: what the shell does with the saved bytes.
fn restart(t: &mut Timers, now: u64, wall: Option<u64>, wall_after: Option<u64>) -> Timers {
    t.set_wall(wall, now);
    t.save_later(now);
    let bytes = t.take_unsaved(now, true).unwrap().encode();
    let mut n = Timers::new(Saved::decode(&t.saved().encode()).unwrap());
    n.set_wall(wall_after, 10);
    n.restore(crate::running::Running::decode(&bytes).unwrap(), 10);
    n
}

const WALL: u64 = 1_798_000_000_000;

#[test]
fn a_restart_keeps_the_time_and_rings_for_what_ended_meanwhile() {
    let mut t = Timers::new(Saved::first_run());
    t.on_key(Key::Char(' '), 0); // Pomodoro
    typ(&mut t, "10");
    t.on_key(Key::Enter, 0);
    let mut n = restart(&mut t, 5 * MIN, Some(WALL), Some(WALL + 8 * MIN));
    assert_eq!(n.home_cards(10)[0].time, "12:00");
    assert_eq!(n.pump_interval(false), Some(1000), "rings even if nobody opens the app");
    let a = n.tick(10);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].message, "10 min: time's up. It ended 3 minutes ago.");
    assert_eq!((n.ringing(), n.rung_ago(10).as_str()), (true, "3 minutes ago"));
    n.on_key(Key::Enter, 20);
    assert!(!n.ringing());
    assert!(n.pomodoro.timer.is_running());
}

#[test]
fn the_clock_may_come_up_a_moment_after_the_app() {
    let mut t = app();
    t.on_key(Key::Char(' '), 0);
    let mut n = restart(&mut t, 5 * MIN, Some(WALL), None);
    assert_eq!(n.home_cards(10)[0].state, "paused");
    n.save_later(10);
    assert_eq!(n.take_unsaved(9_000, true), None, "never write the guess over the truth");
    n.set_wall(Some(WALL + MIN), 2_000);
    assert_eq!((n.home_cards(2_000)[0].time.as_str(), n.home_cards(2_000)[0].state), ("19:00", "running"));
    // Without a clock at all it says so, and a key carries on.
    let mut n = restart(&mut t, 5 * MIN, None, None);
    assert!(n.status().contains("Paused while the device was off"));
    n.on_key(Key::Char(' '), 1_000);
    assert_eq!((n.home_cards(1_000)[0].time.as_str(), n.home_cards(1_000)[0].state), ("20:00", "running"));
    // A clock that never comes: give up waiting, keep the time.
    let mut n = restart(&mut t, 5 * MIN, Some(WALL), None);
    n.set_wall(None, 30_000);
    assert!(n.status().contains("Paused"));
    assert!(n.take_unsaved(30_001, true).is_some());
}

#[test]
fn saving_waits_a_moment_after_a_key() {
    let mut t = app();
    t.on_key(Key::Char(' '), 1_000);
    assert_eq!(t.take_unsaved(1_100, false), None);
    assert!(t.take_unsaved(2_600, false).is_some());
    assert_eq!(t.take_unsaved(9_000, false), None, "once");
    assert!(t.take_unsaved(9_000, true).is_some(), "no clock: note the time on leaving");
    assert!(t.take_unsaved(310_000, false).is_some(), "and every five minutes");
    t.set_wall(Some(WALL), 310_000);
    assert_eq!(t.take_unsaved(900_000, true), None);
    t.on_key(Key::Char(' '), 910_000); // paused: nothing armed, but the pump runs until it is saved
    assert_eq!(t.pump_interval(false), Some(1000));
    assert!(t.take_unsaved(910_000, true).is_some());
    assert_eq!(t.pump_interval(false), None);
}

#[test]
fn a_finished_timer_waits_for_somebody() {
    let mut t = Timers::new(Saved::first_run());
    typ(&mut t, "1");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.tick(MIN).len(), 1);
    assert_eq!(t.rung()[0].title, "1 min");
    assert!(t.tick(MIN + 1000).is_empty());
    let again = t.tick(MIN + 6000);
    assert!(again[0].vibrate && !again[0].notify, "shakes again, says it once");
    t.on_key(Key::Char('x'), MIN + 7000);
    assert!(t.ringing(), "a stray key doesn't hide it");
    t.on_key(Key::Char('2'), MIN + 7000);
    assert!(!t.ringing());
    assert_eq!(t.home_cards(MIN + 7000)[2].time, "02:00");
    // Not over something being typed.
    t.on_key(Key::Down, 2 * MIN);
    t.on_key(Key::Char('s'), 2 * MIN);
    assert_eq!(t.tick(4 * MIN).len(), 1);
    assert!(!t.ringing());
    t.on_key(F4, 4 * MIN);
    assert!(t.ringing());
}

#[test]
fn finished_work_counts_for_the_day() {
    let mut t = app();
    t.set_wall(Some(WALL), 0);
    assert_eq!((t.today(), t.weekday()), (0, Some(2)));
    t.on_key(Key::Char(' '), 0);
    t.set_wall(Some(WALL + 25 * MIN), 25 * MIN);
    t.tick(25 * MIN);
    assert_eq!((t.today(), t.last_days(3)), (1, Some(vec![0, 0, 1])));
    t.on_key(Key::Enter, 25 * MIN);
    open(&mut t, 0);
    t.on_key(Key::Char('n'), 25 * MIN); // skip the break
    assert_eq!(t.pomodoro.phase(), crate::pomodoro::Phase::Work);
    t.on_key(Key::Char('n'), 25 * MIN);
    assert_eq!(t.today(), 1, "skipped work isn't counted");
    assert!(t.praise().starts_with("1 today"));
}

#[test]
fn a_saved_countdown_can_be_changed() {
    let mut t = Timers::new(Saved::first_run());
    open(&mut t, 2);
    t.on_key(Key::Down, 0);
    t.on_key(Key::Char('e'), 0);
    assert_eq!(t.input(), "Tea");
    typ(&mut t, "pot");
    t.on_key(Key::Enter, 0);
    assert_eq!(t.input(), "04:00");
    typ(&mut t, "5:00");
    t.on_key(Key::Enter, 0);
    let e = &t.countdowns.entries()[1];
    assert_eq!((e.name.as_str(), e.duration_ms, t.countdowns.entries().len()), ("Teapot", 300_000, 4));
    t.on_key(Key::Enter, 0);
    t.on_key(Key::Up, 0);
    assert_eq!(t.countdown_rows(0)[1].time, "06:00");
}
