//! A local output channel for scripted tutorials and feature feedback.
//! It does not open a text field, read input text or call a remote service.
use crate::{
    App, Key,
    physics::{Direction, V},
};
use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};
use windows::{Data::Text::WordsSegmenter, core::HSTRING};

// Optional bars let tutorial copy set the exact beats without changing the
// characters printed on the caps. Plain sentences use the local segmenter.
pub const EXAMPLE: &str = "Hello！|试试|把我|拖到|屏幕|边缘。";

const LETTER_GAP_MS: u64 = 100;

pub struct Speech {
    queue: VecDeque<Beat>,
    letters: VecDeque<char>,
    word_len: usize,
    said: usize,
    next_word: Instant,
    pub next: Instant,
}

impl Speech {
    fn new(queue: VecDeque<Beat>, now: Instant) -> Self {
        Self {
            queue,
            letters: VecDeque::new(),
            word_len: 0,
            said: 0,
            next_word: now,
            next: now,
        }
    }

    /// Limit the greeting by whole words. A skipped line emits no more caps.
    pub fn keep(&mut self, words: usize) {
        self.queue.truncate(words.saturating_sub(self.said));
        if words < self.said {
            self.letters.clear();
        }
    }

    fn next_letter(&mut self, now: Instant) -> Option<char> {
        if self.letters.is_empty() {
            let beat = self.queue.pop_front()?;
            self.said += 1;
            self.letters.extend(beat.word.chars());
            self.word_len = self.letters.len();
            let count = self.word_len as u64;
            let duration = if beat.word.is_ascii() {
                570 + count * 62
            } else {
                470 + count * 130
            };
            // Keep the original beat, but leave a pause even after a long word.
            let beat_ms = duration.max((count + 1) * LETTER_GAP_MS);
            self.next_word = now + Duration::from_millis(beat_ms + beat.pause);
        }
        let ch = self.letters.pop_front()?;
        self.next = if self.letters.is_empty() {
            self.next_word
        } else {
            now + Duration::from_millis(LETTER_GAP_MS)
        };
        Some(ch)
    }

    /// Stay close to the normal launch axis. The lead cap needs a small
    /// head start because gravity slows it before the next one leaves.
    pub(super) fn launch_vector(&self, direction: Direction) -> V {
        let gaps = (self.word_len - 1) as f32;
        // The letter was popped already. First = -1, last = +1, single = 0.
        let progress = (gaps - 2. * self.letters.len() as f32) / gaps.max(1.);
        let speed = 1. - progress * (0.08 * gaps).min(0.22);
        let angle = if self.word_len == 1 { 0. } else { -10. - 2. * progress };
        let (cross, along) = angle.to_radians().sin_cos();
        let axis = match direction {
            Direction::Up => V::new(cross, -along),
            Direction::Down => V::new(cross, along),
            Direction::Left => V::new(-along, cross),
            Direction::Right => V::new(along, cross),
        };
        axis * speed
    }
}

struct Beat {
    word: String,
    pause: u64,
}

// Spoken characters need a larger reading size than the small legends
// printed on a normal keyboard. Keep the same ivory shell and ink.
pub(crate) fn letter_style(label: &str) -> serde_json::Value {
    let mut style = keycap_profile::default_cap_style(label);
    style["font_text"] = serde_json::json!(label);
    style["font_size"] = serde_json::json!(45.);
    style
}

fn han(c: char) -> bool {
    matches!(c,'㐀'..='鿿'|'豈'..='﫿'|'𠀀'..='𲎯')
}

fn beats(text: &str) -> VecDeque<Beat> {
    let mut queue = VecDeque::<Beat>::new();
    let mut chars = text.chars().peekable();
    let mut segmenter = None;
    let scripted = text.contains('|');
    while let Some(c) = chars.next() {
        if !c.is_alphanumeric() {
            if let Some(last) = queue.back_mut() {
                last.pause = last.pause.max(match c {
                    '，' | ',' | '、' | '：' | ':' => 155,
                    '。' | '.' | '！' | '!' | '？' | '?' | '\n' => 330,
                    _ => 0,
                });
            }
            continue;
        }
        let chinese = han(c);
        let mut run = String::from(c);
        while let Some(&next) = chars.peek() {
            if (next.is_alphanumeric() && han(next) == chinese)
                || (!chinese
                    && matches!(next, '’' | '\'' | '-')
                    && chars
                        .clone()
                        .nth(1)
                        .is_some_and(|x| x.is_ascii_alphanumeric()))
            {
                run.push(chars.next().unwrap());
            } else {
                break;
            }
        }
        if chinese && !scripted {
            // A tutorial may supply explicit beats with spaces. For natural
            // sentences let the installed Chinese dictionaries find boundaries.
            let words = segmenter
                .get_or_insert_with(|| {
                    WordsSegmenter::CreateWithLanguage(&HSTRING::from("zh-CN")).ok()
                })
                .as_ref()
                .and_then(|s| s.GetTokens(&HSTRING::from(&run)).ok())
                .map(|tokens| {
                    tokens
                        .into_iter()
                        .filter_map(|w| w.Text().ok().map(|v| v.to_string_lossy()))
                        .collect::<Vec<_>>()
                });
            if let Some(words) = words.filter(|v| v.concat() == run) {
                queue.extend(words.into_iter().map(|word| Beat { word, pause: 0 }));
                continue;
            }
            let chars: Vec<_> = run.chars().collect();
            queue.extend(chars.chunks(2).map(|letters| Beat {
                word: letters.iter().collect(),
                pause: 0,
            }));
        } else {
            queue.push_back(Beat {
                word: run,
                pause: 0,
            });
        }
    }
    queue
}

impl App {
    fn letter_side(&self) -> u32 {
        let work = self.desktop.screens[self.hud.screen].work;
        let width = (work.right - work.left) as f32;
        let normal = self.launch_settings.size("full_104", "A").0;
        (normal as f32 * 0.89).min((width - 18.) / 16.).floor().max(1.) as u32
    }

    pub(crate) fn say(&mut self, sentence: &str, now: Instant) -> io::Result<()> {
        if self.hud.pet.is_none() || self.speech.is_some() {
            return Ok(());
        }
        let queue = beats(sentence);
        if queue.is_empty() {
            return Ok(());
        }
        self.wheel_release.clear();
        self.keys.clear_pressed();
        // Only the first key is needed immediately. Warm the rest of this
        // word too, so CJK glyph preparation cannot stall a rapid burst.
        let side = self.letter_side();
        let upcoming = queue.iter().flat_map(|beat| beat.word.chars());
        self.renderer.warm_letters(upcoming.skip(1).take(40).map(|ch| (ch, side)));
        self.speech = Some(Speech::new(queue, now));
        self.speak_beat(now).inspect_err(|_| self.speech = None)
    }

    pub(crate) fn warm_speech(&mut self, sentence: &str) {
        let queue = beats(sentence);
        if queue.is_empty() {
            return;
        }
        let side = self.letter_side();
        let upcoming = queue.iter().flat_map(|beat| beat.word.chars());
        self.renderer.warm_letters(upcoming.take(48).map(|ch| (ch, side)));
    }

    pub(crate) fn speak_beat(&mut self, now: Instant) -> io::Result<()> {
        let Some(speech) = &mut self.speech else {
            return Ok(());
        };
        let Some(ch) = speech.next_letter(now) else {
            self.speech = None;
            return Ok(());
        };
        let side = self.letter_side();
        let label = ch.to_string();
        let value = letter_style(&label);
        let style = keycap_spec::KeycapStyle::from(&value);
        let cap = self.renderer.sprite(
            &self.world,
            &self.keys,
            Key::new(0, 0, false),
            &label,
            (side, side),
            &style,
        )?;
        // Never replace the user's last physical key on the stem.
        self.launch_cap(cap, now);
        if let Some(motion) = &mut self.hud.pet {
            motion.eject(now, false);
        }
        self.update_hud(false, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanvasMode, devices::Apartment, window::Window};
    use keycap_profile::Profile;
    use serde_json::json;

    #[test]
    fn speech_follows_the_automatic_launch_at_each_edge() {
        use crate::{
            pet::Dock,
            physics::World,
            window::{Desktop, Monitor},
        };
        use windows_sys::Win32::Foundation::{POINT, RECT};

        let _apartment = Apartment::start().unwrap();
        let mut profile = Profile::load_in(
            std::env::temp_dir().join(format!("keycap-edges-{}", std::process::id())),
        )
        .unwrap();
        profile.data["overlay_floating"] = json!("pet");
        let mut app = App::new(
            Window::test_instance(),
            profile,
            Some(CanvasMode::Bounded),
            true,
        )
        .unwrap();
        let mut early = [0; 3];
        for (w, h, scale) in [
            (1280, 800, 1.),
            (1920, 1080, 1.),
            (3840, 2160, 1.),
            (1280, 800, 1.35),
            (1920, 1080, 0.55),
            (1366, 768, 1.),
        ] {
            app.profile.data["keycap_ui_scale"] = json!(scale);
            app.launch_settings = crate::launch::LaunchSettings::from(&app.profile.data);
            let real = RECT {
                left: 0,
                right: w,
                top: 0,
                bottom: h,
            };
            let work = RECT {
                bottom: h - 56,
                ..real
            };
            app.desktop = Desktop {
                rect: real,
                screens: vec![Monitor {
                    real,
                    work,
                    scale: 1.,
                }],
            };
            for (dock, x, y) in [
                (Dock::Free, 251, h - 272),
                (Dock::Free, w / 2 - 68, 64),
                (Dock::Bottom, w / 2 - 68, h - 220),
                (Dock::Left, 0, h / 2 - 84),
                (Dock::Top, w / 2 - 68, 0),
                (Dock::Right, w - 136, h / 2 - 84),
                (Dock::Bottom, 0, h - 220),
                (Dock::Bottom, w - 136, h - 220),
            ] {
                app.world = World::new(w, h, V::default(), app.desktop.grounds(true));
                app.hud.anchor = Some(POINT { x, y });
                app.hud.pet.as_mut().unwrap().place(dock);
                let start = Instant::now();
                app.update_hud(false, start).unwrap();
                // Compare the leading cap against a real key under the same
                // launch plan, before gravity and collisions alter its path.
                let key = Key::new(65, 30, false);
                app.input(key, true, start).unwrap();
                app.input(key, false, start).unwrap();
                let origin = app.world.bodies[0].position;
                app.world.step();
                let first_step = app.world.bodies[0].position - origin;
                app.world = World::new(w, h, V::default(), app.desktop.grounds(true));
                app.update_hud(false, start).unwrap();
                app.say(EXAMPLE, start).unwrap();
                assert_eq!(app.world.spawned, 1);
                let stem = app.world.bodies[0].position;
                for tick in 0..720 {
                    let now = start + Duration::from_secs_f64(tick as f64 / 120.);
                    if app.speech.as_ref().is_some_and(|s| now >= s.next) {
                        app.speak_beat(now).unwrap();
                    }
                    app.world.step();
                    if tick == 0 {
                        let delta = app.world.bodies[0].position - stem;
                        let distance = delta.x.hypot(delta.y);
                        let forward = first_step * (1. / first_step.x.hypot(first_step.y));
                        let dot = (delta.x * forward.x + delta.y * forward.y) / distance;
                        assert!(dot > 0.85, "{w} {dock:?} {delta:?} {first_step:?}");
                        let speed = distance / first_step.x.hypot(first_step.y);
                        assert!((1.0..=1.24).contains(&speed), "{w} {dock:?} {speed}");
                    }
                    for body in &app.world.bodies {
                        if body.age(now) == Duration::from_millis(300) {
                            early[body.letter.as_ref().unwrap().impacts() as usize] += 1;
                        }
                        if body.letter.as_ref().unwrap().impacts() < 2 {
                            assert_eq!(body.angle, 0.);
                        }
                    }
                    app.world.expire(now);
                }
                assert_eq!(app.world.spawned, 15);
                assert!(app.speech.is_none());
            }
        }
        eprintln!("发射后 300 毫秒的碰撞分布（零次、一次、至少两次）{early:?}");
        assert_eq!(early.iter().sum::<usize>(), 720);
        // In the fixed replay most caps should still be clear of any contact.
        assert!(early[0] >= 480 && early[2] <= 144, "{early:?}");
    }

    #[test]
    fn every_word_follows_the_same_launch_axis_in_any_language() {
        for word in ["好", "键帽", "안녕하세요", "Привет", "abcdefghijklmnopqrst"] {
            for direction in [Direction::Up, Direction::Down, Direction::Right, Direction::Left] {
                let mut speech = Speech::new(beats(&format!("{word}|{word}")), Instant::now());
                let mut launches = Vec::new();
                while speech.next_letter(speech.next).is_some() {
                    let aim = speech.launch_vector(direction);
                    let (cross, along) = match direction {
                        Direction::Up => (aim.x, -aim.y),
                        Direction::Down => (aim.x, aim.y),
                        Direction::Left => (aim.y, -aim.x),
                        Direction::Right => (aim.y, aim.x),
                    };
                    let speed = aim.x.hypot(aim.y);
                    assert!((0.779..=1.221).contains(&speed));
                    let angle = cross.atan2(along).to_degrees();
                    assert!(angle.abs() <= 12.01);
                    launches.push((angle, speed));
                }
                let (first, second) = launches.split_at(word.chars().count());
                assert_eq!(first, second);
                if first.len() == 1 {
                    assert_eq!(first[0], (0., 1.));
                }
                assert!(first.windows(2).all(|a| a[0].0 > a[1].0 && a[0].1 > a[1].1));
                let last = first.last().unwrap();
                assert!((first[0].0 - last.0).abs() <= 4.01);
                assert!((first[0].1 + last.1 - 2.).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn greeting_finishes_two_words_but_skipping_cancels_unsent_letters() {
        let now = Instant::now();
        let mut speech = Speech::new(beats("Hi，|你好，|Bonjour。"), now);
        assert_eq!(speech.next_letter(now), Some('H'));
        speech.keep(2);
        assert_eq!(speech.next_letter(speech.next), Some('i'));
        assert_eq!(speech.next, now + Duration::from_millis(570 + 2 * 62 + 155));
        assert_eq!(speech.next_letter(speech.next), Some('你'));
        speech.keep(2);
        assert_eq!(speech.next_letter(speech.next), Some('好'));
        assert_eq!(speech.next_letter(speech.next), None);

        speech.queue = beats("键帽|放回去");
        assert_eq!(speech.next_letter(now), Some('键'));
        speech.keep(0);
        assert_eq!(speech.next_letter(speech.next), None);
    }

    #[test]
    fn words_and_letters_keep_reading_order_and_pause_live_input() {
        let _apartment = Apartment::start().unwrap();
        let example = beats(EXAMPLE);
        assert_eq!(
            example.iter().map(|b| b.word.as_str()).collect::<Vec<_>>(),
            ["Hello", "试试", "把我", "拖到", "屏幕", "边缘"]
        );
        let words = beats("Hello, I’m Ready！试试把我拖到屏幕边缘。");
        let labels: Vec<_> = words.iter().map(|b| b.word.as_str()).collect();
        eprintln!("分词 {labels:?}");
        assert_eq!(&labels[0..3], &["Hello", "I’m", "Ready"]);
        assert_eq!(labels[3..].concat(), "试试把我拖到屏幕边缘");
        assert!(labels.len() > 4 && labels[3..].iter().any(|word| word.chars().count() > 1));
        assert!(words[0].pause > 0 && words[2].pause > words[0].pause);
        let start = Instant::now();
        let mut profile = Profile::load_in(
            std::env::temp_dir().join(format!("keycap-say-{}", std::process::id())),
        )
        .unwrap();
        profile.data["overlay_floating"] = json!("pet");
        let mut app = App::new(
            Window::test_instance(),
            profile,
            Some(CanvasMode::Bounded),
            true,
        )
        .unwrap();
        let key = Key::new(65, 30, false);
        app.input(key, true, start).unwrap();
        app.say("Hello 屏幕", start).unwrap();
        assert_eq!(app.world.bodies.len(), 1);
        app.input(key, false, start).unwrap();
        app.input(key, true, start).unwrap();
        app.input(key, false, start).unwrap();
        assert_eq!(app.world.spawned, 1);
        app.say("NO", start).unwrap();
        assert_eq!(app.world.spawned, 1);
        for (i, ms) in [100, 200, 300, 400, 880, 980, 1610].into_iter().enumerate() {
            let due = start + Duration::from_millis(ms);
            assert_eq!(app.speech.as_ref().unwrap().next, due);
            app.speak_beat(due).unwrap();
            assert_eq!(app.world.bodies.len(), (i + 2).min(7));
        }
        assert!(app.speech.is_none());
        assert_eq!(app.world.spawned, 7);
        assert!(app.renderer.last.is_none());
        app.input(key, true, start + Duration::from_secs(4))
            .unwrap();
        app.input(key, false, start + Duration::from_secs(4))
            .unwrap();
        assert_eq!(app.world.spawned, 8);
        assert!(app.world.bodies.back().unwrap().letter.is_none());
    }
}
