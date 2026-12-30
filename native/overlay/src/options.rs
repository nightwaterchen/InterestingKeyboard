use super::CanvasMode;
use std::{env, io, path::PathBuf};

pub(crate) struct Options {
    pub(crate) mode: Option<CanvasMode>,
    pub(crate) open_settings: Option<bool>,
    pub(crate) fps: u32,
    pub(crate) keys: u32,
    pub(crate) seconds: u32,
    pub(crate) delay: u32,
    pub(crate) exit: Option<u32>,
    pub(crate) log: Option<PathBuf>,
    pub(crate) mixed: bool,
    pub(crate) hidden_replay: bool,
}

impl Options {
    pub(crate) fn parse() -> io::Result<Self> {
        let mut args = env::args_os().skip(1);
        let mut options = Self {
            mode: None,
            open_settings: None,
            fps: 0, // follow the display containing the launch point
            keys: 0,
            seconds: 120,
            delay: 3,
            exit: None,
            log: None,
            mixed: false,
            hidden_replay: false,
        };
        while let Some(arg) = args.next() {
            let mut integer = |min: u32, max: u32| -> io::Result<u32> {
                args.next()
                    .and_then(|arg| arg.to_str()?.parse::<u32>().ok())
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("参数 {arg:?} 需要 {min}–{max} 的整数"),
                        )
                    })
            };
            match arg.to_str() {
                Some("--workbench") => options.open_settings = Some(false),
                Some("--settings") => options.open_settings = Some(true),
                Some("--bounded-canvas") => options.mode = Some(CanvasMode::Bounded),
                Some("--local-canvas") => options.mode = Some(CanvasMode::preferred_local()),
                Some("--local-visuals") => options.mode = Some(CanvasMode::LocalVisuals),
                Some("--local-composite") => options.mode = Some(CanvasMode::LocalComposite),
                Some("--small-surface") => options.mode = Some(CanvasMode::Small),
                Some("--full-surface") => options.mode = Some(CanvasMode::Full),
                Some("--fps") => options.fps = integer(15, 240)?,
                Some("--replay-keys") => options.keys = integer(1, 120)?,
                Some("--replay-seconds") => options.seconds = integer(1, 1800)?,
                Some("--replay-delay") => options.delay = integer(0, 300)?,
                Some("--exit-after") => options.exit = Some(integer(1, 3600)?),
                Some("--log") => {
                    options.log = Some(
                        args.next()
                            .ok_or_else(|| io::Error::other("--log 需要路径"))?
                            .into(),
                    )
                }
                Some("--hidden-replay") => options.hidden_replay = true,
                Some("--mixed-replay") => options.mixed = true,
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("未知参数 {arg:?}"),
                    ));
                }
            }
        }
        if options.hidden_replay && options.exit.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--hidden-replay 需指定 --exit-after",
            ));
        }
        Ok(options)
    }
}
