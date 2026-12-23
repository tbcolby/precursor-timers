# Timers

A timer suite for [Precursor](https://precursor.dev): a Pomodoro timer, a stopwatch with laps, and a list of named countdowns. All three can run at once, keep running when you leave the app, and alert (vibration and/or a notification) even when another app is in front.

Status: builds at the toolkit's xous-core anchor, clippy-clean, host tests pass (`cd core && cargo test`). Played on real Xous in an emulator, including restarts with timers running. **Not tested on a real device.** Screenshots in `screenshots/` are from version 0.2 and show the old layout.

## Features

- **Everything survives a restart.** What is running is saved a moment after each change. When the device starts again, the timers carry on as if it had been on all along, and anything that ended meanwhile says so and for how long. This needs the wall clock: without it, timers come back paused with their time kept.
- **Pomodoro**: work, short break, long break after N work sessions. The next phase starts by itself, timed from when the last one ran out (from now if the device slept through it; after more than ten minutes it waits for a key). A tomato ripens as the work goes on, and two weeks of finished sessions stand under it, with the days in a row. Up to 400 days are kept.
- **Stopwatch**: total time in tenths, current split, up to 99 laps with a bar each, the quickest and slowest marked from three laps on.
- **Countdowns**: up to 20 named presets (name up to 20 characters, duration 1 s to 24 h as `SS`, `MM:SS` or `H:MM:SS`), and up to 8 running at once. An hourglass runs with the big one. One more minute with Up.
- **When something ends** the device shakes, again every 6 seconds for a minute, until somebody looks. In front, the app shows a bell and offers 1 to 9 more minutes; behind another app, Xous shows a notification.
- **Background alerts**: while a Pomodoro or countdown is running, the app keeps a 1 s tick even when it isn't in front (drawing is skipped). With nothing on the go the tick stops.
- **Suspend-safe time**: timers are measured from ticktimer timestamps, never by counting ticks. The ticktimer pauses during suspend, so the app also watches the local wall clock and adds any gap it finds.
- **Home screen** shows all three timers live. Space starts or pauses the marked one, and typing a number then Enter starts a countdown of that many minutes (not saved as a preset).
- A new device starts with four presets: Soft egg, Tea, Pasta, Nap.
- **Settings**: vibrate on alert, notification on alert, Pomodoro lengths and sessions.

## Keys

`∴` opens the system menu and never reaches the app.

| Where | Key | Action |
|---|---|---|
| Everywhere | F1 | Menu for the screen (Up/Down, Enter; F1, F4 or Backspace closes) |
| | F4 / Backspace | Back. On the home screen: leave the app (timers keep running) |
| Home | ↑ ↓ Enter | Choose and open Pomodoro, Stopwatch or Countdown |
| | Space / F2 | Start or pause the marked timer |
| | digits, Enter | Start a countdown of that many minutes |
| | ← → | The other running countdowns |
| | `s` | Settings (also on the Pomodoro and Countdowns screens) |
| Pomodoro | Enter / Space / F2 | Start or pause |
| | `n` | Next phase, without counting this one |
| | `r` / F3 | Restart the current phase |
| Stopwatch | Enter / Space / F2 | Start or pause |
| | `l` | Lap |
| | `r` / F3 | Reset (when paused; asks if there are laps) |
| | ↑ ↓ | Scroll laps |
| Countdowns | Enter | Start the selected countdown and open it |
| | Space / F2 | Start or pause it and stay on the list |
| | `n` / `e` / `d` | New / change / delete (asks) |
| | `x` | Stop it |
| Running countdown | Enter / Space / F2 | Start, pause or resume |
| | `r` / F3 | Reset to the full duration (Enter starts it again) |
| | ↑ / `+` | One more minute |
| | ← → | The other running countdowns |
| | `x` | Stop and clear |
| Bell | Enter, Space, Backspace, F4 | Done |
| | `1` to `9` | That many more minutes |
| New countdown | type, Enter | Name, then duration. Invalid input is explained, not dropped. F4 cancels |
| Settings | Enter | Toggle, or set a typed number |
| | digits | Type a value for the selected number |
| | ← → | Adjust the selected number by 1 |
| Confirm | `y` or Enter / `n`, F4 | Yes / No |

## Storage

| PDDB dictionary | Key | Contents |
|---|---|---|
| `timers` | `settings` | JSON: `version`, vibrate, notify, Pomodoro minutes and sessions, countdown presets |
| | `running` | JSON: `version`, wall clock when saved, the state of each timer, laps, Pomodoros per day |
| | `running-unreadable` | A `running` record that couldn't be read, put aside. Only there if that happened |

- Written through `precursor-appkit`'s `Store`, which survives a power cut halfway. `settings` when a setting or preset changes, `running` about 1.5 s after a timer changes and at once on leaving.
- Values are checked on load: out-of-range Pomodoro settings are clamped, invalid presets dropped.
- 0.2 binary keys (`pomodoro_settings`, `alert_config`, `countdowns`) are read once, saved as `settings`, then deleted.
- A record that can't be parsed or comes from a newer version isn't overwritten; the status line says changes won't be saved.
- Reloaded when a PDDB basis is locked or unlocked.

## Limitations

- Not tested on a real device.
- Alerts can be up to about 1 s late (1 s tick).
- Setting the clock forward while a timer runs, or while the device is off, is counted as time passed.
- Every restart needs the PDDB unlocked before the app can look at its timers: nothing rings before that.
- No sound (0.2's audio toggle did nothing and was removed).

## Layout

```
core/            timer-core: pure logic, no Xous deps, host-tested
  timer.rs       pausable timer from timestamps; stopwatch with laps
  clock.rs       suspend-safe monotonic clock
  pomodoro.rs    phases and validated settings
  countdown.rs   presets, duration parser
  running.rs     what is on the go through a restart, days and streaks
  saved.rs       settings record, 0.2 formats
  app.rs         screen state machine, pump interval, alerts
  tests.rs       key-and-clock sequence tests
src/
  main.rs        GAM registration and message loop (precursor-appkit)
  app.rs         clock, pump, storage, alert thread
  ui.rs          drawing
  pictures.rs    numerals, hourglass, tomatoes, bell
```

## Building

```bash
cd xous-dev-toolkit
bin/integrate --grade /path/to/precursor-timers   # adds the member, merges manifest-fragment.json
cargo xtask renode-image timers                   # from xous-core
```

Host tests: `cd core && cargo test`.

## Changelog

### v0.4.0

- Timers, laps and Pomodoros per day survive a restart; what ended meanwhile is reported.
- Up to 8 countdowns at once, one more minute, change a preset.
- Large numerals, an hourglass, a ripening tomato, a bell when something ends.

### v0.3.0

- Alerts fire in the background and for timers not on screen; the pump runs while an alert is armed.
- Suspend-safe clock; time always from timestamps.
- Stopwatch lap keeps the total; reset countdown starts again with Enter.
- Pomodoro settings validated (1 to 180 min, 1 to 12 sessions); Settings returns to the previous screen and no longer freezes a running Pomodoro.
- Countdown input errors and the 20-preset limit are explained; names truncated on character boundaries; delete asks first.
- Notifications on their own thread, ticks as blocking scalars (no queued tick bursts).
- F4 at the top leaves the app instead of terminating it.
- Built on `precursor-appkit` (framebuffer canvas, focus handling, versioned JSON storage, basis reloads).

### v0.2.0

- Pomodoro configuration, lap scroll, settings persistence.

### v0.1.0

- Pomodoro, Stopwatch and Countdown modes.

## Author

Made by Tyler Colby, [Colby's Data Movers, LLC](https://colbysdatamovers.com). Issues: [GitHub](https://github.com/tbcolby/precursor-timers/issues).

## License

Apache License, Version 2.0. See [LICENSE](LICENSE).
