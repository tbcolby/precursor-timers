//! Drawing. Sizes come from the canvas; nothing assumes 336×536.

use gam::menu::*;
use gam::GlyphStyle;
use precursor_appkit::layout::{rows_that_fit, ListState};
use precursor_appkit::screen::{Screen, MARGIN};
use timer_core::format::{format_remaining, format_tenths};
use timer_core::{ScreenId, TimerCore, TimerState, Timers};

#[path = "pictures.rs"]
mod pictures;

fn list(screen: &Screen, top: isize, bottom: isize, items: &[String], selected: usize) {
    let row_h = screen.line_height(GlyphStyle::Regular) + 4;
    let visible = rows_that_fit(bottom - top, row_h).max(1);
    let state = ListState { selected, top: (selected + 1).saturating_sub(visible) };
    screen.list(top, bottom, items, &state);
}

fn footer_for(t: &Timers) -> &'static str {
    if t.confirm_text().is_some() {
        return "y yes   n / F4 no";
    }
    if t.menu().is_some() {
        return "↑↓ choose  Enter select  F1/F4 close";
    }
    match t.screen() {
        ScreenId::Home => "Space start/pause  Enter open  s settings  F4 quit",
        ScreenId::Pomodoro => "Space start/pause  n next  r restart  s settings",
        ScreenId::Stopwatch => "Space start/pause  l lap  r reset  F4 back",
        ScreenId::Countdowns => "Enter open  Space go  n new  e change  d delete",
        ScreenId::CountdownRun => "Space start/pause  ↑ +1 min  r reset  x stop",
        ScreenId::NewName => "type  Enter next  F4 cancel",
        ScreenId::NewDuration => "type  Enter add  F4 cancel",
        ScreenId::Settings => "↑↓ choose  Enter toggle/set  ←→ adjust  F4 back",
        ScreenId::Help => "F4 / Backspace close",
    }
}

fn title_for(t: &Timers) -> &'static str {
    match t.screen() {
        ScreenId::Home => "Timers",
        ScreenId::Pomodoro => "Pomodoro",
        ScreenId::Stopwatch => "Stopwatch",
        ScreenId::Countdowns | ScreenId::CountdownRun => "Countdowns",
        ScreenId::NewName | ScreenId::NewDuration if t.editing() => "Change countdown",
        ScreenId::NewName | ScreenId::NewDuration => "New countdown",
        ScreenId::Settings => "Settings",
        ScreenId::Help => "Help",
    }
}

fn state_label(t: &TimerCore) -> &'static str {
    match t.state() {
        TimerState::Running => "Running",
        TimerState::Paused => "Paused",
        TimerState::Stopped => "Ready: Space starts",
    }
}

fn progress_bar(screen: &Screen, y: isize, fraction: f32) {
    let (l, r) = (MARGIN + 10, screen.size().x - MARGIN - 10);
    screen.frame(Point::new(l, y), Point::new(r, y + 14), 1);
    let fill = ((r - l - 4) as f32 * fraction.clamp(0.0, 1.0)) as isize;
    if fill > 0 {
        screen.fill(Point::new(l + 2, y + 2), Point::new(l + 2 + fill, y + 12), PixelColor::Dark);
    }
}

/// One centred line; returns the y below it.
fn centered(screen: &Screen, y: isize, style: GlyphStyle, text: &str) -> isize {
    let h = screen.line_height(style);
    screen.text_centered(Point::new(MARGIN, y), Point::new(screen.size().x - MARGIN, y + h), style, text);
    y + h
}

fn icon(screen: &Screen, which: usize, x: isize, y: isize) {
    match which {
        0 => pictures::tomato(screen, x as i32, y as i32, true),
        1 => pictures::watch(screen, x as i32, y as i32),
        _ => pictures::hourglass(screen, x, y - 13, 26, 0.4, false),
    }
}

/// Three timers side by side, live, each started from here with Space.
fn home(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let (w, small, bold) = (screen.size().x, screen.line_height(GlyphStyle::Small), screen.line_height(GlyphStyle::Bold));
    let foot = bottom - small - 6;
    let card_h = (foot - top) / 3;
    for (i, c) in t.home_cards(now).iter().enumerate() {
        let y = top + i as isize * card_h;
        let selected = i == t.home_selected();
        icon(screen, i, 26, y + 21);
        screen.text_in(Point::new(44, y + 7), Point::new(w / 2 + 30, y + 7 + bold), GlyphStyle::Bold, c.title);
        let state = if selected && c.state == "ready" { "Space starts" } else { c.state };
        screen.text_right(Point::new(w - 14, y + 9), 120, GlyphStyle::Small, state);
        // Share what height is left between the lines.
        let big = (card_h - 12 - bold - small - 14 - 18).clamp(20, 52);
        let mut at = y + 10 + bold;
        pictures::numerals(screen, w / 2, at, big, w - 60, &c.time);
        at += big + 6;
        if let Some(p) = c.progress {
            progress_bar(screen, at, p);
        }
        at += 18;
        screen.text_centered(Point::new(MARGIN, at), Point::new(w - MARGIN, at + small), GlyphStyle::Small, &c.detail);
        screen.frame(Point::new(2, y), Point::new(w - 3, y + card_h - 6), if selected { 3 } else { 1 });
    }
    screen.text_centered(Point::new(MARGIN, foot), Point::new(w - MARGIN, foot + small), GlyphStyle::Small, &t.quick_line());
}

fn pomodoro(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let (w, small) = (screen.size().x, screen.line_height(GlyphStyle::Small));
    let p = &t.pomodoro;
    let mut y = centered(screen, top + 8, GlyphStyle::Bold, p.phase().label()) + 8;
    y += pictures::numerals(screen, w / 2, y, 84, w - 40, &format_remaining(p.timer.remaining_ms(now).unwrap_or(0))) + 14;
    progress_bar(screen, y, p.timer.progress(now));
    let state = match t.ends_at(&p.timer, now) {
        Some(at) => format!("Until {at}"),
        None => state_label(&p.timer).into(),
    };
    y = centered(screen, y + 18, GlyphStyle::Small, &state) + 16;
    // One tomato for each session of the set.
    let n = p.settings().cycles as i32;
    let left = w as i32 / 2 - (n - 1) * 12;
    for i in 0..n {
        pictures::tomato(screen, left + i * 24, y as i32 + 6, i < p.cycle() as i32);
    }
    y += 30;
    let words = small + 6;
    let mut floor = bottom - words;
    if let Some(days) = t.last_days(14).filter(|d| bottom - y > 70 + words && d.iter().any(|n| *n > 0)) {
        history(screen, floor - 100, floor, &days, t.weekday().unwrap_or(0));
        floor -= 106;
    }
    // A big one that ripens as the work goes on.
    let r = ((floor - y - 14) / 2).min(74);
    if r > 24 {
        let ripe = if p.phase() == timer_core::pomodoro::Phase::Work { p.timer.progress(now) } else { 1.0 };
        pictures::ripening(screen, w as i32 / 2, (floor - r - 2) as i32, r as i32, ripe);
    }
    centered(screen, bottom - words + 2, GlyphStyle::Small, &t.praise());
}

/// Two weeks of finished sessions, a block each.
fn history(screen: &Screen, top: isize, bottom: isize, days: &[u32], weekday: usize) {
    let small = screen.line_height(GlyphStyle::Small);
    let w = screen.size().x - 2 * MARGIN;
    let step = w / days.len() as isize;
    let left = MARGIN + (w - step * days.len() as isize) / 2;
    let floor = bottom - small - 2;
    let most = days.iter().copied().max().unwrap_or(0).max(8) as isize;
    let block = ((floor - top) / most).clamp(3, 12);
    screen.line(Point::new(left, floor), Point::new(left + step * days.len() as isize, floor));
    for (i, n) in days.iter().enumerate() {
        let x = left + i as isize * step;
        let day = (weekday + 7 * days.len() - (days.len() - 1 - i)) % 7;
        let room = ((floor - top) / block) as u32;
        screen.fill_rects(
            (0..(*n).min(room) as isize).map(|k| {
                let y = floor - 2 - k * block;
                (Point::new(x + 3, y - block + 2), Point::new(x + step - 4, y))
            }),
            PixelColor::Dark,
        );
        screen.text_centered(Point::new(x, floor + 3), Point::new(x + step, floor + 3 + small), GlyphStyle::Small, &"MTWTFSS"[day..=day]);
        if i + 1 == days.len() {
            screen.fill(Point::new(x + 3, floor + 1), Point::new(x + step - 4, floor + 3), PixelColor::Dark);
        }
    }
}

fn stopwatch(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let w = screen.size().x;
    let (total, split) = t.stopwatch_text(now);
    let mut y = top + 14;
    y += pictures::numerals(screen, w / 2, y, 72, w - 24, &total) + 12;
    let laps = t.stopwatch.laps();
    y = centered(screen, y, GlyphStyle::Regular, &format!("Lap {}  {split}", laps.len() + 1)) + 4;
    y = centered(screen, y, GlyphStyle::Small, state_label(&t.stopwatch.timer)) + 8;
    if laps.is_empty() {
        return;
    }
    screen.line(Point::new(MARGIN, y), Point::new(w - MARGIN, y));
    y += 6;
    let row = screen.line_height(GlyphStyle::Regular) + 2;
    let marks = t.stopwatch.best_and_worst();
    let longest = laps.iter().copied().max().unwrap_or(1).max(1);
    // Newest first, scrolled back by lap_scroll.
    for (k, i) in (0..laps.len()).rev().skip(t.lap_scroll()).take(rows_that_fit(bottom - y, row)).enumerate() {
        let at = y + k as isize * row;
        let mark = match marks {
            Some((best, _)) if best == i => "quickest",
            Some((_, worst)) if worst == i => "slowest",
            _ => "",
        };
        screen.text_in(Point::new(MARGIN + 4, at), Point::new(MARGIN + 34, at + row), GlyphStyle::Regular, &(i + 1).to_string());
        screen.text_right(Point::new(138, at), 100, GlyphStyle::Regular, &format_tenths(laps[i]));
        // How long each lap was next to the longest one.
        let len = ((w - 230) as u64 * laps[i] / longest) as isize;
        screen.fill(Point::new(150, at + 6), Point::new(152 + len, at + row - 8), PixelColor::Dark);
        screen.text_right(Point::new(w - MARGIN, at + 3), 64, GlyphStyle::Small, mark);
    }
}

fn countdowns(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let w = screen.size().x;
    let rows = t.countdown_rows(now);
    if rows.is_empty() {
        pictures::hourglass(screen, w / 2, top + 50, 110, 0.35, false);
        centered(screen, top + 190, GlyphStyle::Bold, "Nothing saved yet");
        centered(screen, top + 220, GlyphStyle::Regular, "Press n to add a countdown.");
        return;
    }
    let h = screen.line_height(GlyphStyle::Regular) + 13;
    let visible = rows_that_fit(bottom - top, h).max(1);
    let sel = t.countdown_selected();
    let first = (sel + 1).saturating_sub(visible);
    for (i, row) in rows.iter().enumerate().skip(first).take(visible) {
        let y = top + (i - first) as isize * h;
        let on = !row.state.is_empty();
        let style = if on { GlyphStyle::Bold } else { GlyphStyle::Regular };
        screen.text_in(Point::new(14, y + 3), Point::new(w - 160, y + h - 6), style, &row.name);
        if on && row.state != "running" {
            screen.text_right(Point::new(w - 90, y + 6), 64, GlyphStyle::Small, row.state);
        }
        screen.text_right(Point::new(w - 14, y + 3), 90, style, &row.time);
        if on {
            let len = ((w - 28) as f32 * row.progress) as isize;
            screen.line(Point::new(14, y + h - 6), Point::new(w - 14, y + h - 6));
            screen.fill(Point::new(14, y + h - 8), Point::new(14 + len, y + h - 5), PixelColor::Dark);
        }
        if i == sel {
            screen.frame(Point::new(4, y), Point::new(w - 5, y + h - 2), 2);
        }
    }
}

fn countdown(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let (Some(name), Some(timer)) = (t.countdowns.active_name(), t.countdowns.active()) else { return };
    let (w, small) = (screen.size().x, screen.line_height(GlyphStyle::Small));
    let mut y = centered(screen, top + 8, GlyphStyle::Bold, name) + 8;
    y += pictures::numerals(screen, w / 2, y, 84, w - 40, &format_remaining(timer.remaining_ms(now).unwrap_or(0))) + 12;
    let state = match t.ends_at(timer, now) {
        Some(at) => format!("Until {at}"),
        None => state_label(timer).into(),
    };
    y = centered(screen, y, GlyphStyle::Small, &state) + 10;
    let n = t.countdowns.live().len();
    let mut floor = bottom - 6;
    if n > 1 {
        floor -= small + 4;
        centered(screen, floor + 4, GlyphStyle::Small, &format!("← {} of {n} →", t.countdowns.current() + 1));
    }
    if floor - y > 60 {
        pictures::hourglass(screen, w / 2, y, (floor - y).min(230), timer.progress(now), timer.is_running());
    }
}

/// The big moment: something ran out.
fn rung(screen: &Screen, top: isize, bottom: isize, t: &Timers, now: u64) {
    let w = screen.size().x;
    let Some(r) = t.rung().last() else { return };
    pictures::bell(screen, w / 2, top + 70);
    let mut y = top + 185;
    let h = screen.line_height(GlyphStyle::ExtraLarge);
    // A long name takes two lines.
    screen.text_centered(Point::new(MARGIN, y), Point::new(w - MARGIN, y + 2 * h), GlyphStyle::ExtraLarge, &r.title);
    y += if r.title.chars().count() > 16 { 2 * h } else { h } + 6;
    y = centered(screen, y, GlyphStyle::Regular, &r.text) + 2;
    y = centered(screen, y, GlyphStyle::Small, &t.rung_ago(now)) + 14;
    let before: Vec<&str> = t.rung().iter().rev().skip(1).map(|r| r.title.as_str()).collect();
    if !before.is_empty() {
        y = centered(screen, y, GlyphStyle::Small, &format!("Also: {}", before.join(", "))) + 6;
    }
    if t.rung().iter().any(|r| r.countdown) && y + 30 < bottom {
        centered(screen, y, GlyphStyle::Regular, "Not quite? 1 to 9 adds minutes.");
    }
}

pub fn draw(screen: &Screen, t: &Timers, now: u64) {
    screen.clear();
    let ringing = t.ringing();
    let top = screen.header(if ringing { "Time's up" } else { title_for(t) });
    let mut bottom = screen.footer(if ringing { "Enter done  1-9 more minutes" } else { footer_for(t) });
    let width = screen.size().x;
    let small = screen.line_height(GlyphStyle::Small);
    if ringing {
        rung(screen, top, bottom, t, now);
        screen.flush();
        return;
    }
    if !t.status().is_empty() {
        bottom -= small * 2 + 4;
        screen.text_in(Point::new(MARGIN, bottom), Point::new(width - MARGIN, bottom + small * 2 + 2), GlyphStyle::Small, t.status());
    }

    match t.screen() {
        ScreenId::Home => home(screen, top, bottom, t, now),
        ScreenId::Pomodoro => pomodoro(screen, top, bottom, t, now),
        ScreenId::Stopwatch => stopwatch(screen, top, bottom, t, now),
        ScreenId::Countdowns => countdowns(screen, top, bottom, t, now),
        ScreenId::CountdownRun => countdown(screen, top, bottom, t, now),
        ScreenId::NewName => {
            let text = format!("Name (up to 20 characters):\n\n{}_", t.input());
            screen.text_in(Point::new(MARGIN, top + 10), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, &text);
        }
        ScreenId::NewDuration => {
            let text = format!("Duration for \"{}\"\nSS, MM:SS or H:MM:SS (up to 24 h):\n\n{}_", t.pending_name(), t.input());
            screen.text_in(Point::new(MARGIN, top + 10), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, &text);
        }
        ScreenId::Settings => list(screen, top, bottom, &t.settings_rows(), t.settings_selected()),
        ScreenId::Help => {
            screen.text_in(Point::new(MARGIN, top + 4), Point::new(width - MARGIN, bottom), GlyphStyle::Regular, t.help_text());
        }
    }

    if let Some(menu) = t.menu() {
        let items: Vec<String> = menu.labels().iter().map(|s| s.to_string()).collect();
        let h = (screen.line_height(GlyphStyle::Regular) + 4) * items.len() as isize + 12;
        // `list` always spans the screen, so the box around it does too.
        let tl = Point::new(0, top + 4);
        let br = Point::new(width - 1, (top + 4 + h).min(bottom));
        screen.fill(tl, br, PixelColor::Light);
        list(screen, tl.y + 4, br.y - 4, &items, menu.selected);
        screen.frame(tl, br, 2);
    }
    if let Some(text) = t.confirm_text() {
        let tl = Point::new(MARGIN + 10, top + 40);
        let br = Point::new(width - MARGIN - 10, top + 130);
        screen.fill(tl, br, PixelColor::Light);
        screen.frame(tl, br, 2);
        screen.text_in(Point::new(tl.x + 10, tl.y + 10), Point::new(br.x - 10, br.y - small - 12), GlyphStyle::Regular, text);
        screen.text_in(Point::new(tl.x + 10, br.y - small - 8), Point::new(br.x - 10, br.y - 4), GlyphStyle::Small, "y yes   n / F4 no");
    }
    screen.flush();
}
