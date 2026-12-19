//! The performance log for the GPUI renderer, like egui's (`perf.rs` in
//! the app crate), so the two can be compared side by side.
//!
//! With the "Performance log" setting on (`Misc/performance-log.txt`) or
//! `CHATTERINO_PERF_LOG` set to a file name, a line is written every few
//! seconds: memory, how often windows were drawn, how long building them
//! took, chat events, and what the image store holds. The keys match
//! egui's log where they mean the same thing; `renderer=gpui` tells the
//! logs apart.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use chatterino_settings::keys;

use super::ChatWindow;

/// The file to write the log to (truncated at start).
const PERF_LOG: &str = "CHATTERINO_PERF_LOG";

/// How often a line is written.
const INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Counts {
    /// Windows drawn (each OS window counts).
    frames: u32,
    /// Ticks: background work woke the UI.
    ticks: u32,
    /// Time spent building windows' elements.
    draw_time: Duration,
    slowest: Duration,
    events: usize,
}

pub(super) struct PerfLog {
    file: Option<File>,
    /// Set by [`PERF_LOG`]; the setting then changes nothing.
    from_env: bool,
    setting: bool,
    since: Instant,
    counts: Counts,
}

/// The rest of a line, which only the window knows.
struct Snapshot {
    channels: usize,
    messages: usize,
    focused: bool,
    /// Ready, loading, failed and the ready ones' encoded bytes.
    images: [usize; 4],
    windows: usize,
}

fn create(path: &Path) -> Option<File> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match File::create(path) {
        Ok(mut file) => {
            let build = chatterino_session::updates::current_build();
            let _ = writeln!(
                file,
                "# Rusterino {}{} (commit {}) GPUI renderer",
                env!("CARGO_PKG_VERSION"),
                if cfg!(debug_assertions) { " DEBUG" } else { "" },
                build.commit,
            )
            .and_then(|()| file.flush());
            Some(file)
        }
        Err(err) => {
            tracing::warn!(?path, %err, "could not create the performance log");
            None
        }
    }
}

impl PerfLog {
    pub(super) fn from_env() -> Self {
        let file = std::env::var_os(PERF_LOG)
            .filter(|p| !p.is_empty())
            .and_then(|path| create(Path::new(&path)));
        Self {
            from_env: file.is_some(),
            file,
            setting: false,
            since: Instant::now(),
            counts: Counts::default(),
        }
    }

    fn set_enabled(&mut self, on: bool) {
        if self.from_env || on == self.setting {
            return;
        }
        self.setting = on;
        self.file = if on {
            chatterino_session::performance_log_path().and_then(|p| create(&p))
        } else {
            None
        };
        self.since = Instant::now();
        self.counts = Counts::default();
    }

    fn enabled(&self) -> bool {
        self.file.is_some()
    }

    /// A window is about to be built; pass the result to [`Self::drawn`].
    pub(super) fn draw_start(&self) -> Option<Instant> {
        self.enabled().then(Instant::now)
    }

    pub(super) fn drawn(&mut self, started: Option<Instant>) {
        let Some(started) = started else { return };
        let took = started.elapsed();
        self.counts.frames += 1;
        self.counts.draw_time += took;
        self.counts.slowest = self.counts.slowest.max(took);
    }

    fn write(&mut self, snap: &Snapshot) {
        let elapsed = self.since.elapsed();
        let Some(file) = &mut self.file else { return };
        let counts = std::mem::take(&mut self.counts);
        self.since = Instant::now();
        let line = format_line(elapsed, &counts, snap, memory());
        if writeln!(file, "{line}")
            .and_then(|()| file.flush())
            .is_err()
        {
            self.file = None;
        }
    }
}

/// What is in RAM and what is committed, in bytes.
fn memory() -> Option<(usize, usize)> {
    memory_stats::memory_stats().map(|m| (m.physical_mem, m.virtual_mem))
}

fn format_line(
    elapsed: Duration,
    counts: &Counts,
    snap: &Snapshot,
    process: Option<(usize, usize)>,
) -> String {
    let secs = elapsed.as_secs_f64().max(0.001);
    let mb = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
    let (ram_mb, committed_mb) = process.map_or((0.0, 0.0), |(ram, c)| (mb(ram), mb(c)));
    let avg_ms = if counts.frames == 0 {
        0.0
    } else {
        counts.draw_time.as_secs_f64() * 1000.0 / f64::from(counts.frames)
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let [ready, loading, failed, image_bytes] = snap.images;
    format!(
        "t={now} renderer=gpui ram_mb={ram_mb:.1} committed_mb={committed_mb:.1} fps={:.1} ticks/s={:.1} \
         draw_ms avg={avg_ms:.2} max={:.2} events/s={:.1} focused={} windows={} channels={} messages={} \
         images ready={ready} loading={loading} failed={failed} image_mb={:.1}",
        f64::from(counts.frames) / secs,
        f64::from(counts.ticks) / secs,
        counts.slowest.as_secs_f64() * 1000.0,
        counts.events as f64 / secs,
        snap.focused,
        snap.windows,
        snap.channels,
        snap.messages,
        mb(image_bytes),
    )
}

impl ChatWindow {
    /// Once per tick: follows the setting, counts, and writes a line when
    /// one is due.
    pub(super) fn perf_tick(&mut self, events: usize, cx: &gpui::App) {
        let on = self.session.settings.get(&keys::PERFORMANCE_LOG);
        self.perf.set_enabled(on);
        if !self.perf.enabled() {
            return;
        }
        self.perf.counts.ticks += 1;
        self.perf.counts.events += events;
        if self.perf.since.elapsed() < INTERVAL {
            return;
        }
        let channels = &self.session.state.channels;
        let snap = Snapshot {
            channels: channels.len(),
            messages: channels.iter().map(|c| c.messages.len()).sum(),
            focused: cx.active_window().is_some(),
            images: self.images.stats(),
            windows: self.session.layout.windows.len(),
        };
        self.perf.write(&snap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_rates_and_memory() {
        let counts = Counts {
            frames: 50,
            ticks: 25,
            events: 100,
            draw_time: Duration::from_millis(100),
            slowest: Duration::from_millis(7),
        };
        let snap = Snapshot {
            channels: 4,
            messages: 1000,
            focused: true,
            images: [2, 1, 0, 3 * 1024 * 1024],
            windows: 1,
        };
        let line = format_line(
            Duration::from_secs(5),
            &counts,
            &snap,
            Some((200 * 1024 * 1024, 250 * 1024 * 1024)),
        );
        assert!(
            line.contains("renderer=gpui ram_mb=200.0 committed_mb=250.0"),
            "{line}"
        );
        assert!(line.contains("fps=10.0 ticks/s=5.0"), "{line}");
        assert!(
            line.contains("draw_ms avg=2.00 max=7.00 events/s=20.0"),
            "{line}"
        );
        assert!(line.contains("channels=4 messages=1000"), "{line}");
        assert!(line.ends_with("image_mb=3.0"), "{line}");
    }
}
