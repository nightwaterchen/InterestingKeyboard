pub const WIDTH: i32 = 1920;
pub const HEIGHT: i32 = 1080;
pub const FLOOR: f32 = 1040.0;
pub const CENTER: (f32, f32) = (960.0, 140.0);
pub const FRAMES: usize = 1320;
pub const SCENES: [Scene; 3] = [Scene::Single, Scene::Burst, Scene::Mixed];

#[derive(Clone, Copy)]
pub enum Scene {
    Single,
    Burst,
    Mixed,
}

impl Scene {
    pub fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Burst => "burst",
            Self::Mixed => "mixed",
        }
    }

    pub fn launch(self, frame: usize) -> Option<((u32, u32), &'static str)> {
        match self {
            Self::Single => (frame == 0).then_some(((108, 108), "up")),
            Self::Burst => (frame < 320 && frame.is_multiple_of(4)).then_some(((108, 108), "up")),
            Self::Mixed => {
                let launches = [
                    ((108, 108), "up"),
                    ((675, 108), "up"),
                    ((108, 216), "up"),
                    ((243, 108), "up"),
                    ((108, 108), "left"),
                    ((216, 108), "right"),
                    ((108, 108), "down"),
                    ((297, 108), "up"),
                ];
                if frame.is_multiple_of(8) {
                    launches.get(frame / 8).copied()
                } else {
                    None
                }
            }
        }
    }
}
