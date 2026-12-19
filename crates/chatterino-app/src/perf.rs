//! A performance log, for finding out what a running app spends its time,
//! memory and network on.
//!
//! With the "Performance log" setting on (it writes
//! `Misc/performance-log.txt`), or `CHATTERINO_PERF_LOG` set to a file
//! name, a line is written to that file every few seconds: how often the window was drawn and why, how
//! long drawing took, how many chat events arrived, and what the image
//! store holds and downloaded. Without it nothing is counted.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write as _;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::images::ImageStats;

/// The file to write the log to (truncated at start).
pub const PERF_LOG: &str = "CHATTERINO_PERF_LOG";

/// How often a line is written.
const INTERVAL: Duration = Duration::from_secs(5);

/// What happened since the last line.
#[derive(Default)]
struct Counts {
    /// Passes that drew the window.
    frames: u32,
    /// Passes of the logic: one before every frame, and those that ran
    /// alone because the window was hidden.
    logic: u32,
    /// Time spent in our own code while drawing.
    draw_time: Duration,
    slowest: Duration,
    /// The draw time by part of the window, in the order drawn.
    parts: Vec<(&'static str, Duration)>,
    /// Events from Twitch chat.
    events: usize,
    /// Who asked for each frame (`Context::repaint_causes`).
    causes: HashMap<String, u32>,
}

pub struct PerfLog {
    file: Option<File>,
    /// Set by [`PERF_LOG`]; the setting then changes nothing.
    from_env: bool,
    /// What the "Performance log" setting last said.
    setting: bool,
    since: Instant,
    counts: Counts,
    frame_started: Option<Instant>,
    /// When the last part of this frame was done.
    part_started: Option<Instant>,
}

/// The rest of a log line, which only the app knows.
pub struct Snapshot {
    pub images: ImageStats,
    pub channels: usize,
    pub messages: usize,
    pub focused: bool,
    /// The process's memory in bytes: what is in RAM (Task Manager's
    /// working set) and what it has committed (private bytes on Windows,
    /// virtual size elsewhere).
    pub process: Option<(usize, usize)>,
    /// Every texture egui holds (ours, the font atlas, icons) and their
    /// bytes.
    pub egui_textures: usize,
    pub egui_texture_bytes: usize,
    /// The font atlas, which grows with each new glyph drawn.
    pub font_atlas: [usize; 2],
}

/// [`Snapshot::process`] for this process.
pub fn process_memory() -> Option<(usize, usize)> {
    memory_stats::memory_stats().map(|m| (m.physical_mem, m.virtual_mem))
}

/// The egui half of a [`Snapshot`]: texture count, bytes and the atlas.
pub fn egui_textures(ctx: &egui::Context) -> (usize, usize, [usize; 2]) {
    let manager = ctx.tex_manager();
    let manager = manager.read();
    let mut bytes = 0;
    let mut atlas = [0, 0];
    for (id, meta) in manager.allocated() {
        bytes += meta.bytes_used();
        if *id == egui::TextureId::default() {
            atlas = meta.resolution;
        }
    }
    (manager.num_allocated(), bytes, atlas)
}

/// "# Rusterino 0.1.1 (commit abc1234) built with rustc 1.x".
fn build_line() -> String {
    format!(
        "# Rusterino {}{} (commit {}{}) built with {}",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) { " DEBUG" } else { "" },
        env!("CHATTERINO_GIT_HASH"),
        if env!("CHATTERINO_GIT_MODIFIED") == "1" {
            " modified"
        } else {
            ""
        },
        env!("CHATTERINO_RUSTC_VERSION"),
    )
}

/// A log longer than this starts over when the app starts; a shorter one
/// is added to, so a restart (an update, a crash, the computer rebooting)
/// doesn't lose what came before. A line every 5 seconds is about 7 MB a
/// day.
const MAX_LOG_BYTES: u64 = 32 * 1024 * 1024;

fn create(path: &std::path::Path) -> Option<File> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let long = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES);
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .append(!long)
        .write(true)
        .truncate(long)
        .open(path);
    match opened {
        Ok(mut file) => {
            // Which build each run is from, as the About page says it.
            let _ = writeln!(file, "{}", build_line()).and_then(|()| file.flush());
            Some(file)
        }
        Err(err) => {
            tracing::warn!(?path, %err, "could not create the performance log");
            None
        }
    }
}

impl PerfLog {
    pub fn from_env() -> Self {
        let file = std::env::var_os(PERF_LOG)
            .filter(|p| !p.is_empty())
            .and_then(|path| create(std::path::Path::new(&path)));
        Self {
            from_env: file.is_some(),
            file,
            setting: false,
            since: Instant::now(),
            counts: Counts::default(),
            frame_started: None,
            part_started: None,
        }
    }

    /// The "Performance log" setting: turning it on starts a new log at
    /// `path`, turning it off closes it.
    pub fn set_enabled(&mut self, on: bool, path: impl FnOnce() -> Option<std::path::PathBuf>) {
        if self.from_env || on == self.setting {
            return;
        }
        self.setting = on;
        self.file = if on {
            path().and_then(|p| create(&p))
        } else {
            None
        };
        self.since = Instant::now();
        self.counts = Counts::default();
    }

    pub fn enabled(&self) -> bool {
        self.file.is_some()
    }

    /// Chat events were applied.
    pub fn events(&mut self, n: usize) {
        if !self.enabled() {
            return;
        }
        self.counts.events += n;
    }

    /// The logic ran.
    pub fn logic(&mut self) {
        if !self.enabled() {
            return;
        }
        self.counts.logic += 1;
    }

    /// Drawing begins.
    pub fn frame_start(&mut self, ctx: &egui::Context) {
        if !self.enabled() {
            return;
        }
        self.frame_started = Some(Instant::now());
        self.part_started = self.frame_started;
        self.counts.frames += 1;
        for cause in ctx.repaint_causes() {
            let file = cause.file.rsplit(['/', '\\']).next().unwrap_or(cause.file);
            let mut name = format!("{file}:{}", cause.line);
            if !cause.reason.is_empty() {
                name = format!("{name}({})", cause.reason);
            }
            *self.counts.causes.entry(name).or_default() += 1;
        }
    }

    /// The part of the frame drawn since the last call (or since the
    /// frame began) is done.
    pub fn part(&mut self, name: &'static str) {
        let Some(started) = self.part_started.replace(Instant::now()) else {
            return;
        };
        let took = started.elapsed();
        match self.counts.parts.iter_mut().find(|(n, _)| *n == name) {
            Some((_, total)) => *total += took,
            None => self.counts.parts.push((name, took)),
        }
    }

    /// Drawing is done.
    pub fn frame_end(&mut self) {
        self.part_started = None;
        if let Some(started) = self.frame_started.take() {
            let took = started.elapsed();
            self.counts.draw_time += took;
            self.counts.slowest = self.counts.slowest.max(took);
        }
    }

    /// Whether it is time to write a line.
    pub fn due(&self) -> bool {
        self.enabled() && self.since.elapsed() >= INTERVAL
    }

    /// Writes a line and starts counting again.
    pub fn write(&mut self, snapshot: &Snapshot) {
        let elapsed = self.since.elapsed();
        let Some(file) = &mut self.file else { return };
        let counts = std::mem::take(&mut self.counts);
        self.since = Instant::now();
        let line = format_line(elapsed, &counts, snapshot);
        if writeln!(file, "{line}")
            .and_then(|()| file.flush())
            .is_err()
        {
            self.file = None;
        }
    }
}

fn format_line(elapsed: Duration, counts: &Counts, snap: &Snapshot) -> String {
    let secs = elapsed.as_secs_f64().max(0.001);
    let mut causes: Vec<_> = counts.causes.iter().collect();
    causes.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let causes: Vec<String> = causes
        .iter()
        .take(6)
        .map(|(name, n)| format!("{name}x{n}"))
        .collect();
    let avg_ms = if counts.frames == 0 {
        0.0
    } else {
        counts.draw_time.as_secs_f64() * 1000.0 / f64::from(counts.frames)
    };
    let parts: Vec<String> = counts
        .parts
        .iter()
        .map(|(name, total)| {
            let ms = total.as_secs_f64() * 1000.0 / f64::from(counts.frames.max(1));
            format!("{name}:{ms:.2}")
        })
        .collect();
    let mb = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
    let (ram_mb, committed_mb) = snap.process.map_or((0.0, 0.0), |(ram, c)| (mb(ram), mb(c)));
    let i = &snap.images;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "t={now} ram_mb={ram_mb:.1} committed_mb={committed_mb:.1} fps={:.1} logic_only/s={:.1} draw_ms avg={avg_ms:.2} max={:.2} events/s={:.1} \
         focused={} channels={} messages={} images ready={} loading={} failed={} animated={} \
         textures={} texture_mb={:.1} downloaded={} downloaded_mb={:.2} egui_textures={} egui_texture_mb={:.1} \
         font_atlas={}x{} causes=[{}] parts_ms=[{}]",
        f64::from(counts.frames) / secs,
        f64::from(counts.logic.saturating_sub(counts.frames)) / secs,
        counts.slowest.as_secs_f64() * 1000.0,
        counts.events as f64 / secs,
        snap.focused,
        snap.channels,
        snap.messages,
        i.ready,
        i.loading,
        i.failed,
        i.animated,
        i.textures,
        i.texture_bytes as f64 / (1024.0 * 1024.0),
        i.downloads,
        i.downloaded_bytes as f64 / (1024.0 * 1024.0),
        snap.egui_textures,
        mb(snap.egui_texture_bytes),
        snap.font_atlas[0],
        snap.font_atlas[1],
        causes.join(" "),
        parts.join(" "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_starts_and_stops_the_log() {
        let path = std::env::temp_dir().join(format!("rusterino-perf-{}.txt", std::process::id()));
        let mut log = PerfLog {
            file: None,
            from_env: false,
            setting: false,
            since: Instant::now(),
            counts: Counts::default(),
            frame_started: None,
            part_started: None,
        };
        log.events(3);
        assert_eq!(log.counts.events, 0, "nothing is counted while off");
        log.set_enabled(true, || Some(path.clone()));
        assert!(log.enabled() && path.exists());
        let text = std::fs::read_to_string(&path).unwrap();
        let wanted = format!("# Rusterino {} (commit ", env!("CARGO_PKG_VERSION"));
        assert!(
            text.replace(" DEBUG", "").starts_with(&wanted),
            "the log begins with the build: {text}"
        );
        log.events(3);
        assert_eq!(log.counts.events, 3);
        log.set_enabled(false, || None);
        assert!(!log.enabled());
        // Turning it on again (or the next start) adds to the log.
        log.set_enabled(true, || Some(path.clone()));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("# Rusterino ").count(), 2, "{text}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_line_has_rates_and_the_busiest_causes_first() {
        let mut counts = Counts {
            frames: 50,
            events: 100,
            draw_time: Duration::from_millis(100),
            slowest: Duration::from_millis(7),
            ..Counts::default()
        };
        counts.parts.push(("setup", Duration::from_millis(25)));
        counts.parts.push(("tabs", Duration::from_millis(75)));
        counts.causes.insert("app.rs:1".to_owned(), 3);
        counts.causes.insert("images.rs:2".to_owned(), 40);
        let snap = Snapshot {
            images: ImageStats {
                ready: 2,
                textures: 9,
                texture_bytes: 3 * 1024 * 1024,
                ..ImageStats::default()
            },
            channels: 4,
            messages: 1000,
            focused: true,
            process: Some((200 * 1024 * 1024, 250 * 1024 * 1024)),
            egui_textures: 12,
            egui_texture_bytes: 5 * 1024 * 1024,
            font_atlas: [2048, 1024],
        };
        let line = format_line(Duration::from_secs(5), &counts, &snap);
        assert!(line.contains("fps=10.0"), "{line}");
        assert!(line.contains("ram_mb=200.0 committed_mb=250.0"), "{line}");
        assert!(
            line.contains("egui_textures=12 egui_texture_mb=5.0 font_atlas=2048x1024"),
            "{line}"
        );
        assert!(line.contains("events/s=20.0"), "{line}");
        assert!(line.contains("draw_ms avg=2.00 max=7.00"), "{line}");
        assert!(line.contains("textures=9 texture_mb=3.0"), "{line}");
        assert!(
            line.contains("causes=[images.rs:2x40 app.rs:1x3]"),
            "{line}"
        );
        assert!(line.ends_with("parts_ms=[setup:0.50 tabs:1.50]"), "{line}");
    }
}
