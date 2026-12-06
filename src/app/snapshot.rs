//! `LEGATO_SNAPSHOT=out.png`: the window photographs itself once it has had a
//! few seconds to load, writes the PNG and closes. For checking what a screen
//! looks like where no screenshot tool may look at the desktop.
//!
//! `LEGATO_SNAPSHOT_CLICKS="1.5:820,770;3:820,770"` clicks there, at those
//! seconds, before the picture: what a screen does, and not only how it
//! looks; `r` before the point (`2:r820,770`) right-clicks, `s` holds Maj
//! (`2:s820,770`), and `>` drags to a second point (`2:s600,400>800,500`),
//! still held at the end with `~` (`2:s600,400>800,500~`). `LEGATO_SNAPSHOT_TYPE="2.5:contr;3:o"` types, the same way, and
//! `LEGATO_SNAPSHOT_KEYS="3:Ctrl+S;4:Enter"` presses keys, and
//! `LEGATO_SNAPSHOT_WHEEL="5:1200,400:-300,0"` turns the wheel there by that
//! many points, -x scrolling right.
//!
//! `LEGATO_SNAPSHOT_HOLD=0.15`: once the last of those is in, the clock egui
//! reads steps 1/60 s a frame, and the picture is taken that long after it:
//! an animation photographed at a set instant, however long frames take;
//! with `LEGATO_SNAPSHOT_FILM=1`, every frame from the first event to it as
//! well (`out-007.png` for the seventh), to look for a frame where
//! something blinks. Filmed, the clock steps from the first event on, and
//! the events come on it: an even film of a whole gesture, a drag too,
//! however long frames take.

use std::io::Write;
use std::time::{Duration, Instant};

use eframe::egui;

pub(crate) struct Snapshot {
    path: std::path::PathBuf,
    at: Instant,
    asked: bool,
    start: Instant,
    /// Clicks still to make, by second — Maj held or not, dragged to a
    /// point or not — and one being released.
    clicks: Vec<(f32, egui::Pos2, egui::PointerButton, bool, Option<(egui::Pos2, bool)>)>,
    release: Option<(egui::Pos2, egui::PointerButton, Option<(egui::Pos2, bool)>)>,
    shift: bool,
    typing: Vec<(f32, String)>,
    keys: Vec<(f32, egui::Key, egui::Modifiers)>,
    wheel: Vec<(f32, egui::Pos2, egui::Vec2)>,
    hold: Option<f64>,
    /// The fixed clock: egui's time and the second since launch it began
    /// at, and the frames since.
    held: Option<(f64, f32, u32)>,
    /// `LEGATO_SNAPSHOT_FILM=1`: each frame photographed too, from the first
    /// event on — when it comes, when the last one does, and the frames
    /// shot since.
    film: Option<(f32, f32, u32)>,
}

/// `LEGATO_SNAPSHOT_SIZE=1400x700`: the window's size, for a screen as a short
/// window shows it; 1400×900 otherwise, the page's captures' size.
pub fn size() -> [f32; 2] {
    std::env::var("LEGATO_SNAPSHOT_SIZE").ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
    }).unwrap_or([1400.0, 900.0])
}

impl Snapshot {
    pub fn from_env() -> Option<Snapshot> {
        let path = std::env::var_os("LEGATO_SNAPSHOT")?;
        let wait = std::env::var("LEGATO_SNAPSHOT_AFTER").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
        let clicks = std::env::var("LEGATO_SNAPSHOT_CLICKS")
            .unwrap_or_default()
            .split(';')
            .filter_map(|c| {
                let (t, xy) = c.split_once(':')?;
                let (shift, xy) = match xy.strip_prefix('s') {
                    Some(rest) => (true, rest),
                    None => (false, xy),
                };
                let (button, xy) = match xy.strip_prefix('r') {
                    Some(rest) => (egui::PointerButton::Secondary, rest),
                    None => (egui::PointerButton::Primary, xy),
                };
                let point = |xy: &str| {
                    let (x, y) = xy.split_once(',')?;
                    Some(egui::pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
                };
                let (from, to) = match xy.split_once('>') {
                    Some((a, b)) => (point(a)?, Some((point(b.trim_end_matches('~'))?, !b.ends_with('~')))),
                    None => (point(xy)?, None),
                };
                Some((t.trim().parse().ok()?, from, button, shift, to))
            })
            .collect();
        let typing = std::env::var("LEGATO_SNAPSHOT_TYPE")
            .unwrap_or_default()
            .split(';')
            .filter_map(|t| {
                let (at, text) = t.split_once(':')?;
                Some((at.trim().parse().ok()?, text.to_string()))
            })
            .collect();
        let keys = std::env::var("LEGATO_SNAPSHOT_KEYS")
            .unwrap_or_default()
            .split(';')
            .filter_map(|k| {
                let (t, combo) = k.split_once(':')?;
                let mut m = egui::Modifiers::NONE;
                let mut key = None;
                for part in combo.split('+') {
                    match part.trim() {
                        "Ctrl" => m.command = true,
                        "Shift" => m.shift = true,
                        "Alt" => m.alt = true,
                        name => key = egui::Key::from_name(name),
                    }
                }
                Some((t.trim().parse().ok()?, key?, m))
            })
            .collect();
        let pair = |xy: &str| {
            let (x, y) = xy.split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        };
        let wheel = std::env::var("LEGATO_SNAPSHOT_WHEEL")
            .unwrap_or_default()
            .split(';')
            .filter_map(|w| {
                let mut parts = w.splitn(3, ':');
                let t = parts.next()?.trim().parse().ok()?;
                let ((x, y), (dx, dy)) = (pair(parts.next()?)?, pair(parts.next()?)?);
                Some((t, egui::pos2(x, y), egui::vec2(dx, dy)))
            })
            .collect();
        let hold = std::env::var("LEGATO_SNAPSHOT_HOLD").ok().and_then(|s| s.parse().ok());
        let mut s = Snapshot { path: path.into(), at: Instant::now() + Duration::from_secs(wait), asked: false, start: Instant::now(), clicks, release: None, shift: false, typing, keys, wheel, hold, held: None, film: None };
        if std::env::var_os("LEGATO_SNAPSHOT_FILM").is_some() {
            let times = || s.clicks.iter().map(|c| c.0).chain(s.typing.iter().map(|t| t.0)).chain(s.keys.iter().map(|k| k.0)).chain(s.wheel.iter().map(|w| w.0));
            s.film = Some((times().fold(f32::INFINITY, f32::min), times().fold(0.0, f32::max), 0));
        }
        Some(s)
    }

    fn pending(&self) -> bool {
        !self.clicks.is_empty() || self.release.is_some() || !self.typing.is_empty() || !self.keys.is_empty() || !self.wheel.is_empty()
    }

    /// Puts the due clicks into the window's input, as a press then a release.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        use egui::Event;
        // Stopped once the picture is asked for: it comes a frame or more
        // later, and must show the instant asked.
        let mut now = self.start.elapsed().as_secs_f32();
        if self.held.is_none() && self.film.is_some_and(|(first, ..)| now >= first) {
            self.held = Some((raw.time.unwrap_or(0.0), now, 0));
        }
        if let Some((t0, s0, n)) = &mut self.held {
            if !self.asked {
                *n += 1;
            }
            raw.time = Some(*t0 + *n as f64 / 60.0);
            if self.film.is_some() {
                now = *s0 + *n as f32 / 60.0;
            }
        }
        let held = egui::Modifiers { shift: self.shift, ..Default::default() };
        // Maj is let go the frame after the button, which the click is read on.
        if self.shift && self.release.is_none() {
            self.shift = false;
            raw.events.push(Event::ModifiersChanged(egui::Modifiers::NONE));
        }
        match self.release.take() {
            // A drag: there in two moves, released the frame after — or
            // held, for the picture of it under way.
            Some((pos, button, Some((to, released)))) => {
                raw.events.push(Event::PointerMoved(pos + (to - pos) / 2.0));
                raw.events.push(Event::PointerMoved(to));
                self.release = released.then_some((to, button, None));
            }
            Some((pos, button, None)) => {
                raw.events.push(Event::PointerButton { pos, button, pressed: false, modifiers: held });
            }
            None => {}
        }
        if let Some(i) = self.typing.iter().position(|(t, _)| *t <= now) {
            let (_, text) = self.typing.remove(i);
            raw.events.push(Event::Text(text));
        }
        if let Some(i) = self.keys.iter().position(|(t, ..)| *t <= now) {
            let (_, key, modifiers) = self.keys.remove(i);
            let modifiers = egui::Modifiers { ctrl: modifiers.command, ..modifiers };
            // Held for this frame too, let go on the next like Maj after a
            // click: some shortcuts read the input's modifiers, not the event's.
            if modifiers.any() {
                raw.events.push(Event::ModifiersChanged(modifiers));
                self.shift = true;
            }
            raw.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
            // What egui-winit makes of these, the system's clipboard behind.
            match key {
                egui::Key::C if modifiers.command => raw.events.push(Event::Copy),
                egui::Key::X if modifiers.command => raw.events.push(Event::Cut),
                _ => {}
            }
        }
        if let Some(i) = self.wheel.iter().position(|(t, ..)| *t <= now) {
            let (_, pos, delta) = self.wheel.remove(i);
            raw.events.push(Event::PointerMoved(pos));
            raw.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() });
        }
        if self.release.is_none()
            && let Some(i) = self.clicks.iter().position(|(t, ..)| *t <= now)
        {
            let (_, pos, button, shift, to) = self.clicks.remove(i);
            self.shift = shift;
            let modifiers = egui::Modifiers { shift, ..Default::default() };
            if shift {
                raw.events.push(Event::ModifiersChanged(modifiers));
            }
            raw.events.push(Event::PointerMoved(pos));
            raw.events.push(Event::PointerButton { pos, button, pressed: true, modifiers });
            self.release = Some((pos, button, to));
        }
        if self.hold.is_some() && self.held.is_none() && !self.pending() {
            self.held = Some((raw.time.unwrap_or(0.0), now, 0));
        }
    }

    /// Asks for the picture when it is time; it is written when it comes.
    pub fn frame(&mut self, ctx: &egui::Context) {
        // The picture is read back from the GPU on a later frame: on a still
        // screen, with nothing else drawing, it would never come.
        if self.asked {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        if let Some(hold) = self.hold {
            // Every frame of the way too, numbered: a blink is a frame.
            if let Some((first, _, n)) = &mut self.film
                && self.start.elapsed().as_secs_f32() >= *first
            {
                *n += 1;
                let n = *n - 1;
                let path = self.path.with_file_name(format!("{}-{n:03}.png", self.path.file_stem().unwrap_or_default().to_string_lossy()));
                ctx.request_screenshot(move |img| {
                    if let Err(e) = write_png(&path, img.width(), img.height(), img.as_raw()) {
                        eprintln!("legato: capture not written: {e:#}");
                    }
                });
            }
            // Filmed, `hold` counts from the last event, on the fixed clock.
            let hold = hold + self.film.zip(self.held).map_or(0.0, |((_, last, _), (_, s0, _))| (last - s0).max(0.0) as f64);
            if self.pending() || !self.held.is_some_and(|(_, _, n)| n as f64 / 60.0 >= hold) {
                ctx.request_repaint_after(Duration::from_millis(if self.held.is_some() { 0 } else { 50 }));
                return;
            }
        } else if Instant::now() < self.at || self.pending() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        self.asked = true;
        let (path, done) = (self.path.clone(), ctx.clone());
        ctx.request_screenshot(move |img| {
            if let Err(e) = write_png(&path, img.width(), img.height(), img.as_raw()) {
                eprintln!("legato: capture not written: {e:#}");
            }
            done.send_viewport_cmd(egui::ViewportCommand::Close);
            done.request_repaint();
        });
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

/// An RGBA image as the smallest valid PNG: one IDAT, no filtering.
fn write_png(path: &std::path::Path, w: usize, h: usize, rgba: &[u8]) -> anyhow::Result<()> {
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for row in rgba.chunks(w * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&raw)?;
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", z.finish()?), (b"IEND", vec![])] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(&data);
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    }
    std::fs::write(path, out)?;
    Ok(())
}

/// `LEGATO_FRAMES=out.tsv`: a line per frame, for measuring what a screen or
/// an animation costs — seconds since the start, ms since the frame before
/// began, ms the frame before took on the CPU (eframe's `cpu_usage`: the
/// update, tessellation and painting), and ms the GPU spent on the window's
/// work since, where the kernel says (`drm-engine-render`: i915 and others).
pub(crate) struct Frames {
    /// Unbuffered, so that a window killed mid-measure has written it all.
    out: std::fs::File,
    start: Instant,
    last: Instant,
    gpu: u64,
}

/// ns the GPU's render engine has spent on this process, all its DRM files
/// together (each client is counted once: one file may be open twice).
fn gpu_ns() -> u64 {
    let mut seen = std::collections::HashSet::new();
    let Ok(dir) = std::fs::read_dir("/proc/self/fdinfo") else { return 0 };
    dir.flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|info| {
            let field = |k: &str| info.lines().find_map(|l| l.strip_prefix(k)).map(str::trim);
            let id = field("drm-client-id:")?.to_string();
            let ns = field("drm-engine-render:")?.trim_end_matches(" ns").parse::<u64>().ok()?;
            seen.insert(id).then_some(ns)
        })
        .sum()
}

impl Frames {
    pub fn from_env() -> Option<Frames> {
        let file = std::fs::File::create(std::env::var_os("LEGATO_FRAMES")?).ok()?;
        Some(Frames { out: file, start: Instant::now(), last: Instant::now(), gpu: gpu_ns() })
    }

    pub fn frame(&mut self, frame: &eframe::Frame) {
        let now = Instant::now();
        let cpu = frame.info().cpu_usage.unwrap_or(0.0) * 1e3;
        let gpu = gpu_ns();
        let _ = writeln!(self.out, "{:.4}\t{:.2}\t{cpu:.2}\t{:.2}", (now - self.start).as_secs_f64(), (now - self.last).as_secs_f64() * 1e3, gpu.saturating_sub(self.gpu) as f64 / 1e6);
        (self.last, self.gpu) = (now, gpu);
    }
}
