//! What the wheel, the screen and the buttons mean, by Q2 Pod's own rules, so
//! that nothing here is quicker than its menus. The numbers are its own
//! (patch/playback.c, navigation.c, coverflow.c and offsets.inc of
//! DiamondBond/q2-pod). Times are milliseconds from any one start.

/// Wheel travel (200 a turn) for a row at a Wheel Sensitivity of 50%.
const TICK: i32 = 28;
/// Travel is counted in sixteenths, so that every sensitivity differs.
const FINE: i32 = 16;
/// A press can brush the wheel: what it turns just after one is dropped.
const BRUSH_MS: u64 = 200;
/// A finger has left the wheel when it has been still this long: Q2 Pod drops
/// a part step at the lift, which apps are not told of.
const REST_MS: u64 = 200;
/// Steps no further apart than this are one spin.
const RUN_MS: u64 = 140;
/// A spin through more rows than this gathers speed...
const SHORT_LIST: usize = 16;
/// ...after this long, by a row each `RAMP_MS`, to `MOST` at a time.
const FIRST_MS: u64 = 700;
const RAMP_MS: u64 = 200;
const MOST: i32 = 8;
/// At an end, a step after this pause goes round to the other.
const EDGE_MS: u64 = 200;

/// `WHEELSENSITIVITY` in Q2 Pod's config.ini: 10 to 200 in tens, else 50.
pub fn sensitivity(config: &str) -> i32 {
    let mut ours = false;
    for l in config.lines().map(str::trim) {
        if l.starts_with('[') { ours = l == "[Q2POD]"; }
        else if let (true, Some(("WHEELSENSITIVITY", v))) = (ours, l.split_once('=').map(|(k, v)| (k.trim(), v.trim()))) { return v.parse().ok().filter(|v| (10..=200).contains(v) && v % 10 == 0).unwrap_or(50); }
    }
    50
}

/// The wheel in a list.
pub struct Dial { per: i32, turned: i32, last: u64, deaf: u64, spin: Spin, edge: Option<(i32, u64)> }
#[derive(Default)]
struct Spin { dir: i32, from: u64, last: u64, gaps: [u64; 2] }
impl Dial {
    pub fn new(percent: i32) -> Dial { Dial { per: (TICK * FINE * 50 + percent / 2) / percent, turned: 0, last: 0, deaf: 0, spin: Spin::default(), edge: None } }
    /// A button went down or up.
    pub fn pressed(&mut self, now: u64) { self.deaf = now + BRUSH_MS; self.turned = 0; self.spin = Spin::default(); }
    /// The row to go to from `at` of `rows` after `travel`, positive anticlockwise.
    pub fn turn(&mut self, travel: i32, now: u64, mut at: usize, rows: usize) -> usize {
        if now < self.deaf || rows == 0 { return at; }
        let travel = -travel * FINE;
        if now - self.last > REST_MS || travel.signum() * self.turned.signum() < 0 { self.turned = 0; }
        self.last = now;
        self.turned += travel;
        while self.turned.abs() >= self.per {
            let dir = self.turned.signum();
            self.turned -= dir * self.per;
            at = self.step(dir, now, at, rows);
        }
        at
    }
    fn step(&mut self, dir: i32, now: u64, at: usize, rows: usize) -> usize {
        let s = &mut self.spin;
        let gap = now - s.last;
        // slowing down to land on a row starts over at one
        let slowing = gap > RUN_MS / 2 && s.gaps.iter().all(|&g| g != 0 && gap >= 2 * g);
        if dir != s.dir || gap > RUN_MS || slowing { *s = Spin { dir, from: now, last: now, gaps: [0; 2] }; }
        else { if gap != 0 { s.gaps = [gap, s.gaps[0]]; } s.last = now; }
        let run = now - s.from;
        let by = if rows <= SHORT_LIST || run < FIRST_MS { 1 } else { (2 + ((run - FIRST_MS) / RAMP_MS) as i32).min(MOST) };
        let to = (at as i32 + dir * by).clamp(0, rows as i32 - 1) as usize;
        if to != at { self.edge = None; return to; }
        self.spin = Spin::default();
        if self.edge.is_some_and(|(d, t)| d == dir && now - t >= EDGE_MS) { self.edge = None; return rows - 1 - at; }
        self.edge = Some((dir, now));
        at
    }
}

/// The wheel in a game. A step through an iPod's lists, and through the menus
/// of its games, takes 8 of the wheel's 96 detents: that much comes of the
/// travel that moves Q2 Pod's own menus one row, whatever its sensitivity.
pub struct Wheel { percent: i64, part: i64, last: u64, deaf: u64 }
impl Wheel {
    pub fn new(percent: i32) -> Wheel { Wheel { percent: percent as i64, part: 0, last: 0, deaf: 0 } }
    /// Only a wheel at rest can be brushed; a turn goes on through a press.
    pub fn pressed(&mut self, now: u64) { if now.saturating_sub(self.last) > RUN_MS { self.deaf = now + BRUSH_MS; } }
    /// Detents for `travel`, both positive anticlockwise; `game`: the game's
    /// own percentage of that.
    pub fn turn(&mut self, travel: i32, now: u64, game: i32) -> i32 {
        const WHOLE: i64 = TICK as i64 * 50 * 100;
        if now < self.deaf { return 0; }
        let by = travel as i64 * 8 * self.percent * game as i64;
        if by.signum() * self.part.signum() < 0 { self.part = 0; }
        self.last = now;
        self.part += by;
        let detents = self.part / WHOLE;
        self.part -= detents * WHOLE;
        detents as i32
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way { Left, Right, Up, Down }
/// A finger on the screen: a tap, or one press of a direction for a swipe,
/// however long. Turning a corner without lifting is another.
pub struct Finger { x: i32, y: i32, moved: bool, went: Option<Way> }
impl Finger {
    /// AWTK's: further than this is no tap.
    const TAP: i32 = 10;
    const SWIPE: i32 = 60;
    pub fn down(x: i32, y: i32) -> Finger { Finger { x, y, moved: false, went: None } }
    pub fn moved(&mut self, x: i32, y: i32) -> Option<Way> {
        let (dx, dy) = (x - self.x, y - self.y);
        self.moved |= dx.abs() > Self::TAP || dy.abs() > Self::TAP;
        if dx.abs().max(dy.abs()) < Self::SWIPE { return None; }
        let way = if dx.abs() > dy.abs() { if dx > 0 { Way::Right } else { Way::Left } } else if dy > 0 { Way::Down } else { Way::Up };
        (self.x, self.y) = (x, y);
        (self.went != Some(way)).then(|| { self.went = Some(way); way })
    }
    /// It is not a tap any more, whatever it does.
    pub fn used(&mut self) { self.moved = true; }
    pub fn tapped(&self) -> bool { !self.moved }
}

/// A finger on the covers: they follow it, and go on as fast as it left them.
pub struct Drag { x: i32, y: i32, from: f32, caught: bool, on: bool, off: bool, trail: Vec<(i32, u64)> }
#[derive(PartialEq, Debug)]
pub enum Lift { Tap, To(usize), Nothing }
impl Drag {
    /// Finger travel for a cover.
    const COVER: f32 = 90.0;
    const SLOP: i32 = 8;
    /// `at`: where the covers are; `moving`: this stops them, and is no tap.
    pub fn down(x: i32, y: i32, at: f32, moving: bool) -> Drag { Drag { x, y, from: at, caught: moving, on: false, off: false, trail: Vec::new() } }
    /// Where the covers should be; None: this is not a drag.
    pub fn moved(&mut self, x: i32, y: i32, now: u64, covers: usize) -> Option<f32> {
        if self.off { return None; }
        if !self.on {
            let (dx, dy) = ((x - self.x).abs(), (y - self.y).abs());
            if dx < Self::SLOP && dy < Self::SLOP { return None; }
            if dy > dx { self.off = true; return None; }
            (self.on, self.x) = (true, x); // from here, so that they don't jump
        }
        self.trail.push((x, now));
        if self.trail.len() > 8 { self.trail.remove(0); }
        let at = self.from - (x - self.x) as f32 / Self::COVER;
        let end = covers.saturating_sub(1) as f32;
        // past an end they give, less and less
        Some(if at < 0.0 { (at / 3.0).max(-0.4) } else if at > end { end + ((at - end) / 3.0).min(0.4) } else { at })
    }
    pub fn lift(&self, now: u64, at: f32, covers: usize) -> Lift {
        if self.off && !self.caught { return Lift::Nothing; }
        if !self.on && !self.caught { return Lift::Tap; }
        // px a second over the last 100 ms, none if it had stopped
        let mut v = 0.0;
        if let Some(&(x1, t1)) = self.trail.last().filter(|p| now.saturating_sub(p.1) <= 60) {
            let (x0, t0) = *self.trail.iter().find(|p| t1 - p.1 <= 100).unwrap();
            if t1 > t0 { v = ((x1 - x0) as f32 * 1000.0 / (t1 - t0) as f32).clamp(-6000.0, 6000.0); }
        }
        let mut to = (at - v * 0.4 / Self::COVER).round();
        if v >= 250.0 { to = to.min((at - 0.001).floor()); } else if v <= -250.0 { to = to.max((at + 0.001).ceil()); }
        Lift::To(to.clamp(0.0, covers.saturating_sub(1) as f32) as usize)
    }
}
/// Which cover a tap at `x` is on, from the middle one.
pub fn cover_at(x: i32, middle: i32) -> i32 {
    let d = x - middle;
    if d.abs() < 74 { 0 } else { d.signum() * (1 + (d.abs() - 74) / 42) }
}
/// Buttons that are down, so that a held one's repeats count for nothing.
#[derive(Default)]
pub struct Held(Vec<u32>);
impl Held {
    /// Whether this is news.
    pub fn news(&mut self, key: u32, down: bool) -> bool {
        let had = self.0.contains(&key);
        self.0.retain(|&k| k != key);
        if down { self.0.push(key); }
        had != down
    }
    pub fn clear(&mut self) { self.0.clear(); }
    /// The newest of `these` still down.
    pub fn last(&self, these: &[u32]) -> Option<u32> { self.0.iter().rev().copied().find(|k| these.contains(k)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Turn in single units, `ms` apart; rows gone through.
    fn spin(d: &mut Dial, units: i32, ms: f64, now: &mut f64, rows: usize, mut at: usize) -> usize {
        for _ in 0..units.abs() { *now += ms; at = d.turn(-units.signum(), *now as u64, at, rows); }
        at
    }
    #[test]
    fn a_row_takes_the_travel_it_does_in_q2_pod() {
        for (percent, travel) in [(50, 28), (100, 14), (200, 7), (10, 140), (150, 10)] {
            let (mut d, mut now) = (Dial::new(percent), 1000.0);
            assert_eq!(spin(&mut d, travel - 1, 5.0, &mut now, 9, 3), 3, "{percent}%");
            assert_eq!(spin(&mut d, 1, 5.0, &mut now, 9, 3), 4, "{percent}%");
        }
        let (mut d, mut now) = (Dial::new(50), 1000.0);
        assert_eq!(spin(&mut d, 200, 5.0, &mut now, 16, 0), 7, "a turn"); // seven rows, short list, no ramp
        // turning back is as precise as starting
        let mut d = Dial::new(50);
        assert_eq!(spin(&mut d, 27, 5.0, &mut now, 9, 3), 3);
        assert_eq!(spin(&mut d, -27, 5.0, &mut now, 9, 3), 3);
        assert_eq!(spin(&mut d, -1, 5.0, &mut now, 9, 3), 2);
        // and a part step is not kept for the next touch
        spin(&mut d, 27, 5.0, &mut now, 9, 3); now += 210.0;
        assert_eq!(spin(&mut d, 27, 5.0, &mut now, 9, 3), 3);
    }
    #[test]
    fn a_press_that_brushes_the_wheel_moves_nothing() {
        let mut d = Dial::new(50);
        d.pressed(1000);
        assert_eq!((d.turn(-40, 1100, 3, 9), d.turn(-28, 1201, 3, 9)), (3, 4));
        let mut w = Wheel::new(50);
        w.pressed(2000);
        assert_eq!(w.turn(20, 2100, 100), 0, "at rest");
        assert!(w.turn(28, 2201, 100) == 8 && { w.pressed(2210); w.turn(28, 2220, 100) } == 8, "a turn goes on");
    }
    #[test]
    fn a_long_list_gathers_speed_only_in_a_long_spin() {
        let (mut d, mut now) = (Dial::new(50), 1000.0);
        let half = spin(&mut d, 28 * 6, 4.0, &mut now, 100, 0); // 0.67 s
        assert_eq!(half, 6);
        let more = spin(&mut d, 28 * 10, 4.0, &mut now, 100, half);
        assert!(more > half + 20 && more < half + 80, "{more}");
        now += 300.0; // a pause: one at a time again
        assert_eq!(spin(&mut d, 28, 4.0, &mut now, 100, 50), 51);
    }
    #[test]
    fn an_end_holds_a_spin_and_a_pause_goes_round() {
        let (mut d, mut now) = (Dial::new(50), 1000.0);
        assert_eq!(spin(&mut d, 28 * 9, 4.0, &mut now, 4, 0), 3);
        now += 200.0;
        assert_eq!(spin(&mut d, 28, 4.0, &mut now, 4, 3), 0);
        assert_eq!(Dial::new(50).turn(-28, 9000, 0, 1), 0);
    }
    #[test]
    fn a_games_step_takes_a_rows_travel() {
        for percent in [10, 50, 100, 150, 200] {
            let mut w = Wheel::new(percent);
            let detents: i32 = (0..1400).map(|i| w.turn(1, 1000 + i, 100)).sum();
            assert_eq!(detents, 8 * percent, "{percent}%"); // 1400 is 50 rows at 50%
        }
        let turn = |game| { let mut w = Wheel::new(50); (0..200).map(|i| w.turn(-1, 1000 + i, game)).sum::<i32>() };
        assert_eq!([50, 100, 200].map(turn), [-28, -57, -114]); // an iPod's turn is 96
    }
    #[test]
    fn a_swipe_is_one_press_and_a_tap_stays_put() {
        let mut f = Finger::down(100, 100);
        assert_eq!((f.moved(109, 95), f.tapped()), (None, true));
        assert_eq!((f.moved(140, 100), f.tapped()), (None, false));
        assert_eq!([170, 235, 300, 370].map(|x| f.moved(x, 104)), [Some(Way::Right), None, None, None]);
        assert_eq!((f.moved(372, 170), f.moved(372, 250)), (Some(Way::Down), None));
        assert!(!f.tapped());
    }
    #[test]
    fn covers_follow_the_finger() {
        let drag = |ms: u64, by: i32, rest: u64| {
            let mut d = Drag::down(200, 100, 3.0, false);
            let (mut at, mut now) = (3.0, 1000);
            for i in 0..=by.abs() / 9 { now += ms; if let Some(p) = d.moved(200 + i * 9 * by.signum(), 100, now, 9) { at = p; } }
            (at, d.lift(now + rest, at, 9))
        };
        let (at, to) = drag(40, -108, 200); // slowly, then still
        assert!((at - 4.1).abs() < 0.02, "{at}"); assert_eq!(to, Lift::To(4));
        assert_eq!(drag(40, -36, 200).1, Lift::To(3), "less than half goes back");
        assert_eq!(drag(12, -45, 10).1, Lift::To(7), "a flick goes on"); // 750 px/s
        assert!(matches!(drag(12, 45, 10).1, Lift::To(0)));
        let mut d = Drag::down(200, 100, 3.0, false);
        assert_eq!((d.moved(204, 103, 1010, 9), d.lift(1020, 3.0, 9)), (None, Lift::Tap));
        assert_eq!((d.moved(205, 140, 1030, 9), d.moved(300, 140, 1040, 9), d.lift(1050, 3.0, 9)), (None, None, Lift::Nothing));
        assert_eq!(Drag::down(200, 100, 3.4, true).lift(1010, 3.4, 9), Lift::To(3), "stopping them opens nothing");
        let mut d = Drag::down(100, 100, 0.0, false);
        d.moved(110, 100, 1000, 9);
        assert!(d.moved(370, 100, 1400, 9).unwrap() >= -0.4);
        assert_eq!([187, 120, 280, 330, 60].map(|x| cover_at(x, 187)), [0, 0, 1, 2, -2]);
    }
    #[test]
    fn a_held_button_is_pressed_once() {
        let mut h = Held::default();
        assert_eq!([h.news(5, true), h.news(5, true), h.news(6, true), h.news(5, false), h.news(5, false)], [true, false, true, true, false]);
        assert_eq!(h.last(&[5, 6]), Some(6));
    }
    #[test]
    fn q2_pods_setting() {
        for (text, want) in [("", 50), ("[Q2POD]\nWHEELSENSITIVITY=100\n", 100), ("[SYSSET]\nWHEELSENSITIVITY=100\n", 50), ("[Q2POD]\r\n WHEELSENSITIVITY = 20 \r\n", 20), ("[Q2POD]\nWHEELSENSITIVITY=25", 50), ("[Q2POD]\nWHEELSENSITIVITY=0", 50), ("[Q2POD]\nWHEELSENSITIVITY=x", 50)] { assert_eq!(sensitivity(text), want, "{text:?}"); }
    }
}
