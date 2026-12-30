//! First-use lessons. This only decides what the pet says next. Speech, window
//! handling and saving stay with the app, so the flow has no Windows calls.
use crate::pet::Dock;
use keycap_workbench::Report;
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_secs(9);
pub const FIRST_LINE: &str = LINES[0];
const LINES: [&str; 6] = [
    "Hello，|你好，|こんにちは，|안녕，|Bonjour，|Hola，|Привет。",
    "把我|拖到|屏幕|边上。",
    "右键|点我，|打开|工作台。",
    "挑一颗|键帽。",
    "做完|可以|放在|上面，|复制区|会复制|这颗|键帽的|格式，|准备区|可以|暂时|存放。",
    "点击|外面|可以|收起|工作台。",
];
const PUT: &str = "放进|左边|盘子。";
const RETURN_CAP: &str = "右键|点这颗|键帽，|就能|把它|放回去。";
const NEARER: &str = "再|靠边|一点。";

const HELLO: usize = 0;
const DRAG: usize = 1;
const OPEN: usize = 2;
const PICK: usize = 3;
const STORE: usize = 4;
const CLOSE: usize = 5;
const DONE: usize = LINES.len();

struct Grab {
    from: (i32, i32),
    slack: f32,
    moved: bool,
}

pub struct Tutorial {
    step: usize,
    line: Option<&'static str>,
    speaking: bool,
    // The current line answers a finished step. The next step follows it.
    reply: bool,
    // Someone is there. Finish two greetings, then start teaching.
    greeted: bool,
    stored: bool,
    // Another floating mode is showing, so nobody can hear or see the pet.
    paused: bool,
    told: u8,
    idle: Option<Instant>,
    bench: Report,
    grab: Option<Grab>,
}

impl Tutorial {
    pub fn new(step: usize, bench: Report) -> Self {
        let mut tutorial = Self {
            step: HELLO,
            line: None,
            speaking: false,
            reply: false,
            greeted: false,
            stored: false,
            paused: false,
            told: 0,
            idle: None,
            bench,
            grab: None,
        };
        tutorial.enter(step);
        tutorial
    }

    pub fn step(&self) -> usize {
        self.step
    }

    pub fn done(&self) -> bool {
        self.step >= DONE
    }

    pub fn finish(&mut self) {
        self.step = DONE;
        self.line = None;
        self.speaking = false;
        self.idle = None;
    }

    /// Hiding the pet cuts its sentence. Say the whole step again on return.
    pub fn pause(&mut self, paused: bool) {
        if paused == self.paused || self.done() {
            return;
        }
        self.paused = paused;
        if paused {
            self.idle = None;
            self.grab = None;
        } else if self.bench.visible {
            self.enter(self.step.max(PICK));
        } else {
            self.enter(self.step);
        }
    }

    pub fn waving(&self) -> bool {
        self.step == HELLO && (self.speaking || self.line.is_some() || self.idle.is_some())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.idle.map(|since| since + QUIET)
    }

    /// Words of the running sentence that may still be heard. None is all of it.
    pub fn keep(&self) -> Option<usize> {
        if self.line.is_some() || !self.speaking {
            Some(0)
        } else {
            self.greeted.then_some(2)
        }
    }

    /// Call while the pet is silent.
    pub fn advance(&mut self, now: Instant) -> Option<&'static str> {
        if self.speaking {
            self.speaking = false;
            if self.reply || self.greeted {
                self.enter(self.step + 1);
            } else if self.step == STORE && self.stored {
                self.reply_then_advance(RETURN_CAP);
            } else {
                self.idle = Some(now);
            }
        } else if self.deadline().is_some_and(|at| now >= at) {
            self.idle = None;
            if self.told < 2 {
                self.ask();
            } else if self.step == STORE && self.bench.visible {
                self.enter(CLOSE);
            }
        }
        let line = self.line.take();
        self.speaking = line.is_some();
        line
    }

    fn tell(&mut self, line: &'static str) {
        self.line = Some(line);
        // A sentence cut short here must not count as this one being heard.
        self.speaking = false;
        self.reply = false;
        self.greeted = false;
        self.idle = None;
    }

    fn reply_then_advance(&mut self, line: &'static str) {
        self.tell(line);
        self.reply = true;
    }

    fn ask(&mut self) {
        self.told += 1;
        self.tell(if self.step >= PICK && !self.bench.visible {
            LINES[OPEN]
        } else if self.step == PICK && self.bench.holding {
            PUT
        } else {
            LINES[self.step]
        });
    }

    fn enter(&mut self, step: usize) {
        // The workbench may already be open, by any route.
        self.step = if step == OPEN && self.bench.visible {
            PICK
        } else {
            step
        };
        if self.step == PICK {
            self.stored = false;
        }
        self.told = 0;
        self.ask();
    }

    /// A key or button went down. Presses on the pet end in `released`.
    pub fn pressed(&mut self, on_pet: bool, now: Instant) {
        if self.done() || self.paused {
            return;
        }
        if self.idle.is_some() {
            self.idle = Some(now);
        }
        if self.step == HELLO && !on_pet && !self.reply {
            if self.speaking || self.line.is_some() {
                self.greeted = true;
            } else {
                self.enter(DRAG);
            }
        }
    }

    pub fn grabbed(&mut self, at: (i32, i32), scale: f32) {
        self.grab = Some(Grab {
            from: at,
            slack: 6. * scale,
            moved: false,
        });
    }

    pub fn dragged(&mut self, at: (i32, i32)) {
        if let Some(grab) = &mut self.grab {
            let (x, y) = (at.0 - grab.from.0, at.1 - grab.from.1);
            grab.moved |= (x as f32).hypot(y as f32) >= grab.slack;
        }
    }

    pub fn released(&mut self, dock: Dock, now: Instant) {
        let Some(grab) = self.grab.take().filter(|_| !self.done()) else {
            return;
        };
        if !grab.moved {
            if self.step == HELLO {
                self.pressed(false, now);
            } else if !self.speaking && self.line.is_none() {
                self.ask();
            }
            return;
        }
        if self.step > DRAG || self.reply {
            return;
        }
        let reply = match dock {
            Dock::Free if self.step == HELLO => return self.enter(DRAG),
            Dock::Free => {
                // The full instruction has not started yet, so let it speak.
                if self.line.is_none() {
                    self.told = 1;
                    self.tell(NEARER);
                }
                return;
            }
            Dock::Left | Dock::Right => "抓稳|了。",
            Dock::Top => "挂住|了。",
            Dock::Bottom => "坐稳|了。",
        };
        self.step = DRAG;
        self.reply_then_advance(reply);
    }

    pub fn workbench(&mut self, bench: Report) {
        let old = std::mem::replace(&mut self.bench, bench);
        if self.done() || self.paused {
            return;
        }
        if bench.visible != old.visible {
            if bench.visible {
                self.enter(self.step.max(PICK));
            } else if self.step >= STORE {
                self.finish();
            } else if self.step == PICK {
                // Wait silently until the workbench is opened again.
                self.line = None;
                self.speaking = false;
                self.idle = None;
            }
            return;
        }
        if !bench.visible || self.step < PICK {
            return;
        }
        let placed = bench.placed > old.placed;
        if self.step == PICK {
            if placed || bench.tray > old.tray {
                self.stored = placed;
                self.enter(STORE);
            } else if bench.holding && !old.holding {
                self.told = 0;
                self.ask();
            }
        } else if placed && !self.stored {
            self.stored = true;
            // Finish the zone explanation first, even on a direct drop.
            // A late drop after the idle timeout can interrupt the closing line.
            if self.step == CLOSE || (!self.speaking && self.line.is_none()) {
                self.step = STORE;
                self.reply_then_advance(RETURN_CAP);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPENED: Report = Report {
        visible: true,
        holding: false,
        tray: 0,
        placed: 0,
    };

    // Speak the waiting line to its end.
    fn hear(t: &mut Tutorial, now: Instant) -> &'static str {
        let line = t.advance(now).expect("没有要说的话");
        assert_eq!(t.keep(), None);
        assert_eq!(t.advance(now), t.line);
        line
    }

    fn drop_at(t: &mut Tutorial, dock: Dock, now: Instant) {
        t.grabbed((0, 0), 1.);
        t.dragged((40, 0));
        t.released(dock, now);
    }

    #[test]
    fn six_steps_run_from_the_greeting_to_a_silent_end() {
        let now = Instant::now();
        let mut t = Tutorial::new(HELLO, Report::default());
        assert!(t.waving());
        assert_eq!(t.advance(now), Some(LINES[HELLO]));
        t.pressed(false, now);
        assert_eq!(t.keep(), Some(2));
        assert_eq!(t.advance(now), Some(LINES[DRAG]));
        assert!(!t.waving());
        t.pressed(false, now);
        assert_eq!(t.keep(), None, "教操作的话不被敲键打断");
        assert_eq!(t.advance(now), None);
        drop_at(&mut t, Dock::Free, now);
        assert_eq!(t.advance(now), Some(NEARER));
        drop_at(&mut t, Dock::Left, now);
        assert_eq!(t.keep(), Some(0));
        // The app cuts the sentence. The reply then leads to the next step.
        assert_eq!(t.advance(now), Some("抓稳|了。"));
        assert_eq!(t.step(), DRAG);
        assert_eq!(t.advance(now), Some(LINES[OPEN]));
        t.workbench(OPENED);
        assert_eq!(t.advance(now), Some(LINES[PICK]));
        t.workbench(Report { holding: true, ..OPENED });
        assert_eq!(t.advance(now), Some(PUT));
        t.workbench(Report { tray: 1, ..OPENED });
        assert_eq!(t.advance(now), Some(LINES[STORE]));
        t.workbench(Report { placed: 1, ..OPENED });
        assert_eq!((t.step(), t.keep()), (STORE, None), "说明要整句说完");
        assert_eq!(t.advance(now), Some(RETURN_CAP));
        assert_eq!(t.step(), STORE);
        assert_eq!(t.advance(now), Some(LINES[CLOSE]));
        t.workbench(Report { placed: 1, visible: false, ..OPENED });
        assert!(t.done());
        assert_eq!((t.keep(), t.line, t.deadline()), (Some(0), None, None));
    }

    #[test]
    fn a_line_repeats_once_and_then_costs_no_wakeups() {
        let start = Instant::now();
        let mut t = Tutorial::new(HELLO, Report::default());
        assert_eq!(t.advance(start), Some(LINES[HELLO]));
        assert_eq!(t.advance(start), None);
        assert_eq!(t.deadline(), Some(start + QUIET));
        assert_eq!(t.advance(start + QUIET / 2), None);
        assert_eq!(t.advance(start + QUIET), Some(LINES[HELLO]));
        assert_eq!(t.advance(start + QUIET), None);
        assert_eq!(t.advance(start + QUIET * 2), None);
        assert_eq!(t.deadline(), None);
        assert!(!t.waving());
        // A later key still starts the lesson, and activity delays the reminder.
        t.pressed(false, start);
        assert_eq!(t.advance(start), Some(LINES[DRAG]));
        assert_eq!(t.advance(start), None);
        t.pressed(false, start + QUIET / 2);
        assert_eq!(t.advance(start + QUIET), None);
        assert_eq!(t.advance(start + QUIET * 3 / 2), Some(LINES[DRAG]));
    }

    #[test]
    fn a_click_repeats_the_line_and_small_jitter_is_still_a_click() {
        let now = Instant::now();
        let mut t = Tutorial::new(DRAG, Report::default());
        hear(&mut t, now);
        t.pressed(true, now);
        t.grabbed((10, 10), 1.5);
        t.dragged((16, 13));
        t.released(Dock::Free, now);
        assert_eq!(t.advance(now), Some(LINES[DRAG]));
        t.grabbed((0, 0), 1.);
        t.released(Dock::Free, now);
        assert_eq!(t.keep(), None, "正在说就不重来");
        // Dragging during the greeting still explains where to go.
        let mut t = Tutorial::new(HELLO, Report::default());
        t.advance(now);
        t.pressed(true, now);
        assert_eq!(t.keep(), None);
        drop_at(&mut t, Dock::Free, now);
        assert_eq!(t.advance(now), Some(LINES[DRAG]));
        let mut t = Tutorial::new(HELLO, Report::default());
        t.advance(now);
        drop_at(&mut t, Dock::Bottom, now);
        assert_eq!(t.advance(now), Some("坐稳|了。"));
        assert_eq!(t.advance(now), Some(LINES[OPEN]));
    }

    #[test]
    fn opening_and_closing_the_workbench_early_keeps_the_lesson_in_order() {
        let now = Instant::now();
        let mut t = Tutorial::new(HELLO, Report::default());
        t.advance(now);
        t.workbench(OPENED);
        assert_eq!((t.step(), t.advance(now)), (PICK, Some(LINES[PICK])));
        t.workbench(Report::default());
        assert_eq!((t.keep(), t.advance(now)), (Some(0), None));
        assert_eq!(t.deadline(), None);
        // A click asks for the workbench instead of a cap that cannot be seen.
        t.grabbed((0, 0), 1.);
        t.released(Dock::Left, now);
        assert_eq!(t.advance(now), Some(LINES[OPEN]));
        t.workbench(OPENED);
        assert_eq!(t.advance(now), Some(LINES[PICK]));
        // Straight into a slot also teaches the slots, without saying it twice.
        t.workbench(Report { placed: 1, ..OPENED });
        assert_eq!(t.advance(now), Some(LINES[STORE]));
        assert_eq!(t.advance(now), Some(RETURN_CAP));
        assert_eq!(t.advance(now), Some(LINES[CLOSE]));
    }

    #[test]
    fn first_slot_drop_after_the_explanation_gives_one_return_hint() {
        let now = Instant::now();
        let mut t = Tutorial::new(STORE, OPENED);
        assert_eq!(hear(&mut t, now), LINES[STORE]);
        t.workbench(Report { holding: true, ..OPENED });
        t.workbench(OPENED);
        assert_eq!(t.advance(now), None, "拿起又取消不算放进格子");
        t.workbench(Report { placed: 1, ..OPENED });
        assert_eq!(t.advance(now), Some(RETURN_CAP));
        t.workbench(Report { placed: 2, ..OPENED });
        assert_eq!(t.keep(), None, "不打断归位提示");
        assert_eq!(t.advance(now), Some(LINES[CLOSE]), "不用先右键");
        t.workbench(Report { placed: 3, ..OPENED });
        assert_eq!(t.advance(now), None);
    }

    #[test]
    fn late_first_drop_still_teaches_return_and_closing_stops_the_hint() {
        let now = Instant::now();
        let mut t = Tutorial::new(CLOSE, OPENED);
        assert_eq!(t.advance(now), Some(LINES[CLOSE]));
        t.workbench(Report { placed: 1, ..OPENED });
        assert_eq!(t.advance(now), Some(RETURN_CAP));
        t.workbench(Report::default());
        assert!(t.done());
        assert_eq!((t.keep(), t.advance(now)), (Some(0), None));
    }

    #[test]
    fn hiding_the_pet_pauses_the_lesson_and_repeats_the_cut_step() {
        let now = Instant::now();
        let mut t = Tutorial::new(HELLO, Report::default());
        t.advance(now);
        t.pause(true);
        t.pressed(false, now);
        assert_eq!((t.step(), t.deadline()), (HELLO, None));
        t.pause(false);
        assert_eq!(t.advance(now), Some(LINES[HELLO]));
        assert!(t.waving());
        // Using the workbench meanwhile neither skips nor finishes anything.
        t.pause(true);
        t.workbench(OPENED);
        t.workbench(Report { tray: 1, ..OPENED });
        t.workbench(Report::default());
        assert_eq!(t.step(), HELLO);
        t.workbench(OPENED);
        t.pause(false);
        assert_eq!(t.advance(now), Some(LINES[PICK]));
        t.workbench(Report { placed: 1, ..OPENED });
        assert_eq!(t.advance(now), Some(LINES[STORE]));
        t.pause(true);
        t.pause(false);
        assert_eq!(t.advance(now), Some(LINES[STORE]), "没说完的说明要重说");
    }

    #[test]
    fn late_events_after_the_end_are_ignored() {
        let now = Instant::now();
        let mut t = Tutorial::new(CLOSE, OPENED);
        t.advance(now);
        t.grabbed((0, 0), 1.);
        t.finish();
        t.released(Dock::Free, now);
        t.workbench(Report::default());
        t.workbench(OPENED);
        t.pressed(false, now);
        t.pause(true);
        t.pause(false);
        assert!(t.done());
        assert_eq!(t.advance(now + QUIET * 2), None);
    }

    #[test]
    fn slots_are_optional_and_unfinished_steps_resume_with_the_workbench_closed() {
        let mut now = Instant::now();
        let mut t = Tutorial::new(STORE, Report::default());
        assert_eq!(hear(&mut t, now), LINES[OPEN]);
        t.workbench(OPENED);
        for _ in 0..2 {
            assert_eq!(hear(&mut t, now), LINES[STORE]);
            now += QUIET;
        }
        assert_eq!(t.advance(now), Some(LINES[CLOSE]));
        // Replaying with the workbench open never asks to open it.
        let mut t = Tutorial::new(DRAG, OPENED);
        t.advance(now);
        drop_at(&mut t, Dock::Top, now);
        assert_eq!(t.advance(now), Some("挂住|了。"));
        assert_eq!(t.advance(now), Some(LINES[PICK]));
    }
}
