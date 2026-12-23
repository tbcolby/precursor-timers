//! Numerals and small pictures, drawn from rectangles.

use gam::menu::*;
use precursor_appkit::screen::Screen;

type Rect = (Point, Point);

fn r(x0: isize, y0: isize, x1: isize, y1: isize) -> Rect { (Point::new(x0, y0), Point::new(x1, y1)) }

/// Which of the seven strokes each digit has: top, upper left, upper right, middle, lower left, lower right, bottom.
const STROKES: [u8; 10] = [0b1110111, 0b0010010, 0b1011101, 0b1011011, 0b0111010, 0b1101011, 0b1101111, 0b1010010, 0b1111111, 0b1111011];

/// Width of `text` (digits, `:`, `.` and `-`) when `h` pixels high.
fn width(text: &str, h: isize) -> isize { text.chars().map(|c| advance(c, h)).sum::<isize>() - h / 8 }

fn advance(c: char, h: isize) -> isize { if matches!(c, ':' | '.') { h * 3 / 8 } else { h / 2 + h / 8 + 2 } }

/// Large numerals centred on `cx`, as high as fits in `max_w` but no more than `h`.
/// Returns the height used.
pub fn numerals(s: &Screen, cx: isize, y: isize, h: isize, max_w: isize, text: &str) -> isize {
    let mut h = h;
    while h > 16 && width(text, h) > max_w {
        h -= 2;
    }
    let mut x = cx - width(text, h) / 2;
    for c in text.chars() {
        numeral(s, x, y, h, c);
        x += advance(c, h);
    }
    h
}

fn numeral(s: &Screen, x: isize, y: isize, h: isize, c: char) {
    let (w, t) = (h / 2 + 1, (h / 9).max(3));
    let dot = |cy: isize| r(x + t / 2, cy - t / 2, x + t / 2 + t, cy - t / 2 + t);
    match c {
        ':' => s.fill_rects([dot(y + h * 3 / 10), dot(y + h * 7 / 10)], PixelColor::Dark),
        '.' => s.fill_rects([dot(y + h - t / 2 - 1)], PixelColor::Dark),
        '-' => s.fill_rects(across(x, y + h / 2, w, t), PixelColor::Dark),
        _ => {
            let Some(d) = c.to_digit(10) else { return };
            let on = STROKES[d as usize];
            let (half, right) = (h / 2, x + w - 1);
            let mid = t / 2;
            for (bit, line) in [(6, y + mid), (3, y + half), (0, y + h - 1 - mid)] {
                if on & (1 << bit) != 0 {
                    s.fill_rects(across(x, line, w, t), PixelColor::Dark);
                }
            }
            for (bit, col, top) in [(5, x + mid, y), (4, right - mid, y), (2, x + mid, y + half), (1, right - mid, y + half)] {
                if on & (1 << bit) != 0 {
                    s.fill_rects(down(col, top, half, t), PixelColor::Dark);
                }
            }
        }
    }
}

/// A stroke with pointed ends, so that corners meet with a hairline between them.
fn across(x: isize, y: isize, w: isize, t: isize) -> impl Iterator<Item = Rect> {
    (-(t / 2)..=t / 2).map(move |i| r(x + i.abs() + 2, y + i, x + w - 3 - i.abs(), y + i))
}

fn down(x: isize, y: isize, h: isize, t: isize) -> impl Iterator<Item = Rect> {
    (-(t / 2)..=t / 2).map(move |i| r(x + i, y + i.abs() + 2 + t / 3, x + i, y + h - 1 - i.abs() - t / 3))
}

/// A tomato, 18 pixels wide: full for a session done, an outline for one to come.
pub fn tomato(s: &Screen, cx: i32, cy: i32, full: bool) {
    s.circles([((cx, cy), 8)], 1, full);
    let p = |x: i32, y: i32| Point::new((cx + x) as isize, (cy + y) as isize);
    s.fill(p(-5, -9), p(5, -8), PixelColor::Dark);
    s.fill(p(-1, -12), p(0, -8), PixelColor::Dark);
    if full {
        s.fill(p(-5, -3), p(-4, 0), PixelColor::Light);
        s.fill(p(-3, -5), p(-2, -4), PixelColor::Light);
    }
}

/// A large tomato, dark up to how `ripe` it is (0 to 1).
pub fn ripening(s: &Screen, cx: i32, cy: i32, rad: i32, ripe: f32) {
    // A little wider than high.
    let half = |dy: i32| isqrt((rad * rad - dy * dy) as isize) as i32 * 9 / 8;
    let p = |x: i32, y: i32| Point::new((cx + x) as isize, (cy + y) as isize);
    let level = rad - (2.0 * rad as f32 * ripe.clamp(0.0, 1.0)) as i32;
    let mut edge = 0;
    let mut rows = Vec::new();
    for dy in -rad..=rad {
        let h = half(dy);
        let next = if dy < 0 { edge } else if dy < rad { half(dy + 1) } else { 0 };
        edge = h;
        if dy >= level {
            rows.push((p(-h, dy), p(h, dy)));
        } else {
            // The outline has to reach the row before it.
            let inner = next.min(h - 2).max(0);
            rows.extend([(p(-h, dy), p(-inner, dy)), (p(inner, dy), p(h, dy))]);
        }
    }
    s.fill_rects(rows, PixelColor::Dark);
    // The stalk and five leaves, white round them so that they show on a ripe one.
    let leaves = [(-30, 9), (-17, 17), (0, 21), (17, 17), (30, 9)];
    for (dark, fat) in [(false, 4), (true, 1)].into_iter().filter(|(dark, _)| *dark || ripe > 0.8) {
        let c = if dark { PixelColor::Dark } else { PixelColor::Light };
        for (x, y) in leaves {
            let (x, y) = (x * rad / 60, y * rad / 60);
            s.fill_rects((0..=16).map(|i| {
                let f = fat + (16 - i) / 5;
                (p(x * i / 16 - f, -rad + 2 + y * i / 16 - fat), p(x * i / 16 + f, -rad + 2 + y * i / 16 + fat))
            }), c);
        }
    }
    s.fill(p(-2, -rad - 9), p(2, -rad + 2), PixelColor::Dark);
    // A shine.
    if ripe > 0.75 {
        s.fill_rects((0..rad / 3).map(|i| (p(-rad * 7 / 10 + i / 3, -rad / 4 - i), p(-rad * 7 / 10 + i / 3 + 2, -rad / 4 - i))), PixelColor::Light);
    }
}

/// A stopwatch the size of a tomato.
pub fn watch(s: &Screen, cx: i32, cy: i32) {
    s.circles([((cx, cy), 8), ((cx, cy), 7)], 1, false);
    let p = |x: i32, y: i32| Point::new((cx + x) as isize, (cy + y) as isize);
    s.fill(p(-2, -12), p(2, -11), PixelColor::Dark);
    s.fill(p(0, -11), p(0, -9), PixelColor::Dark);
    s.line(p(0, 0), p(0, -5));
    s.line(p(0, 0), p(3, 2));
}

/// Half the width of the glass, `d` pixels from the neck, in an hourglass whose bulbs are `h` high.
fn glass(d: isize, h: isize, w: isize) -> isize {
    // Straight near the caps, then drawn in to the neck.
    let knee = h * 6 / 10;
    if d >= knee { w } else { 2 + (w - 2) * d * (2 * knee - d) / (knee * knee) }
}

/// An hourglass: `done` is 0 for full on top, 1 for run through. `falling` draws the stream.
pub fn hourglass(s: &Screen, cx: isize, top: isize, height: isize, done: f32, falling: bool) {
    let (h, w) = ((height - 12) / 2, height / 4);
    let neck = top + 6 + h;
    let done = done.clamp(0.0, 1.0);
    for y in [top, top + height - 5] {
        s.fill_rects([r(cx - w - 7, y, cx + w + 7, y + 4), r(cx - w - 4, y + 1, cx + w + 4, y + 3)], PixelColor::Dark);
    }
    // The walls.
    let wall = |dy: isize| {
        let g = glass(dy.abs(), h, w);
        let y = neck + dy;
        [r(cx - g - 2, y, cx - g - 1, y), r(cx + g + 1, y, cx + g + 2, y)]
    };
    s.fill_rects((-h..h).flat_map(wall), PixelColor::Dark);
    // As much sand as fills four fifths of a bulb, by area, so that it runs at an even pace.
    let area = |d: isize| 2 * glass(d, h, w) + 1;
    let all: isize = (0..h * 4 / 5).map(area).sum();
    let fallen = (all as f32 * done) as isize;
    let (mut left, mut level) = (all - fallen, 0);
    while left > 0 && level < h {
        left -= area(level);
        level += 1;
    }
    s.fill_rects((0..level).map(|d| { let g = glass(d, h, w) - 1; r(cx - g, neck - d, cx + g, neck - d) }), PixelColor::Dark);
    let (mut left, mut pile) = (fallen, 0);
    while left > 0 && pile < h - 1 {
        left -= area(h - 1 - pile);
        pile += 1;
    }
    // The pile is a little higher in the middle.
    let floor = neck + h - 1;
    let hill = pile.min(6);
    s.fill_rects((0..pile + hill).map(|i| {
        let g = glass((h - 1 - i).max(0), h, w) - 1;
        let g = if i > pile - hill { (g * (pile + hill - i) / (2 * hill)).min(g) } else { g };
        r(cx - g, floor - i, cx + g, floor - i)
    }), PixelColor::Dark);
    if falling && done < 1.0 {
        s.fill(Point::new(cx, neck), Point::new(cx, floor - pile), PixelColor::Dark);
    }
}

/// A ringing bell, 90 pixels wide and 90 high.
pub fn bell(s: &Screen, cx: isize, top: isize) {
    let half = |y: isize| match y {
        0..=7 => 4,
        8..=35 => 10 + isqrt((y - 8) * 14),
        36..=58 => 30 + (y - 36) * (y - 36) / 50,
        _ => 44,
    };
    s.fill_rects((0..68).map(|y| r(cx - half(y), top + y, cx + half(y), top + y)), PixelColor::Dark);
    // A shine down the left side, and the clapper.
    s.fill_rects((16..50).map(|y| r(cx - half(y) + 6, top + y, cx - half(y) + 8, top + y)), PixelColor::Light);
    s.fill(Point::new(cx - 44, top + 59), Point::new(cx + 44, top + 60), PixelColor::Light);
    s.circles([((cx as i32, top as i32 + 74), 8)], 1, true);
    // Sound to both sides.
    for (i, len) in [(0, 14), (1, 24), (2, 34)] {
        let x = 56 + i * 12;
        s.fill_rects(
            [-1, 1].into_iter().flat_map(|side| {
                (-len..=len).map(move |d: isize| {
                    let bend = (len * len - d * d) * 6 / (len * len);
                    let x = cx + side * (x + bend);
                    r(x - 1, top + 38 + d, x + 1, top + 38 + d)
                })
            }),
            PixelColor::Dark,
        );
    }
}

fn isqrt(v: isize) -> isize { (0..).take_while(|i| i * i <= v).last().unwrap_or(0) }
