//! Pictures and videos of the window, asked for in the toolbar or by the configuration.

use super::View;
use crate::capture;
use crate::config;
use crate::panes::Screen;
use crate::session::set_status;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

/// A video being captured: from the config, or started from the toolbar.
pub struct Clip {
    pub(super) file: PathBuf,
    /// Virtual ns; `stop` is u64::MAX for a toolbar video until it is stopped.
    pub(super) start: u64,
    pub(super) stop: u64,
    pub(super) fps: u32,
    /// Frames on virtual time (plays at 1x whatever the run speed), not wall time.
    pub(super) scaled: bool,
    pub(super) video: Option<capture::Video>,
    /// Virtual time of the next frame, for a scaled clip.
    pub(super) next: u64,
    /// Wall clock at the first frame, for an unscaled clip.
    pub(super) wall0: Option<Instant>,
    pub(super) done: bool,
}

impl Clip {
    /// A toolbar video from now on, until it is stopped.
    pub fn manual(file: PathBuf, now: u64, scaled: bool) -> Self {
        Self {
            file,
            start: now,
            stop: u64::MAX,
            fps: 30,
            scaled,
            video: None,
            next: now,
            wall0: None,
            done: false,
        }
    }

    pub fn scheduled(v: &config::Video) -> Self {
        Self {
            file: v.file.clone(),
            stop: config::secs_ns(v.stop),
            fps: v.fps.clamp(1, 120),
            ..Self::manual(PathBuf::new(), config::secs_ns(v.start), v.scaled)
        }
    }

    /// Seconds captured so far, for a toolbar video that runs.
    pub fn manual_seconds(&self) -> Option<f64> {
        let runs = !self.done && self.stop == u64::MAX;
        runs.then(|| self.video.as_ref().map_or(0.0, capture::Video::seconds))
    }

    fn period(&self) -> u64 {
        1_000_000_000 / u64::from(self.fps.max(1))
    }
}

/// What a screenshot is taken for.
pub enum Shot {
    /// Scheduled images and video frames, at this virtual time.
    Sync(u64),
    /// The toolbar's screenshot button.
    Manual(PathBuf),
    /// The view that `Tour` shows.
    Screen,
}

/// Frames a view is drawn before it is captured, so that its layout is settled.
const SETTLE: u32 = 4;

/// Captures of the open views, one after the other. Each has the window to
/// itself for a moment, and virtual time stands still meanwhile.
pub struct Tour {
    /// Virtual time of the captures.
    pub(super) t: u64,
    pub(super) left: VecDeque<(Screen, PathBuf)>,
    /// Frames the first of `left` has been drawn.
    pub(super) frames: u32,
    pub(super) saved: Vec<String>,
}

impl View {
    /// `<elf>_<t>s.<ext>` in the working directory, for toolbar captures.
    pub(super) fn capture_name(&self, t: u64, ext: &str) -> PathBuf {
        let stem = self.elf.file_stem().unwrap_or_default().to_string_lossy();
        PathBuf::from(format!("{stem}_{:.3}s.{ext}", t as f64 / 1e9))
    }

    /// Ends a clip and finishes its file in the background.
    pub(super) fn finish_clip(&mut self, i: usize) {
        self.clips[i].done = true;
        if let Some(v) = self.clips[i].video.take() {
            let board = Arc::clone(&self.session.board);
            self.finishing.push(thread::spawn(move || {
                let status = v.finish().unwrap_or_else(|e| e);
                eprintln!("{status}");
                set_status(&board, status);
            }));
        } else {
            set_status(
                &self.session.board,
                format!("{}: no frames captured", self.clips[i].file.display()),
            );
        }
    }

    /// Where the harness must hold next so the window can capture: the
    /// next image, the next frame of a scaled video, and `stop_at`.
    pub(super) fn next_hold(&self) -> Option<u64> {
        let shots = self.shots.iter().map(|s| s.0);
        let clips = self
            .clips
            .iter()
            .filter(|c| !c.done && c.scaled)
            .map(|c| c.next.max(c.start));
        let stop = self.stop_at.filter(|_| !self.stopped_at_end);
        let tour = self.tour.as_ref().map(|tour| tour.t);
        shots.chain(clips).chain(stop).chain(tour).min()
    }

    /// Takes a captured frame at virtual time `t`: saves the images due and
    /// feeds the videos.
    fn on_frame(&mut self, t: u64, img: &egui::ColorImage) {
        let (due, later): (Vec<_>, Vec<_>) = self.shots.drain(..).partition(|s| s.0 <= t);
        self.shots = later;
        for (_, file) in due {
            let status = match capture::save_image(img, &file) {
                Ok(()) => format!("saved {} at t = {:.3} s", file.display(), t as f64 / 1e9),
                Err(e) => e,
            };
            eprintln!("{status}");
            set_status(&self.session.board, status);
        }
        for i in 0..self.clips.len() {
            let c = &mut self.clips[i];
            if c.done || t < c.start {
                continue;
            }
            let count = if c.scaled {
                let mut n = 0;
                while c.next <= t && c.next < c.stop {
                    n += 1;
                    c.next += c.period();
                }
                n
            } else if t < c.stop {
                let wall0 = *c.wall0.get_or_insert_with(Instant::now);
                let due = (wall0.elapsed().as_secs_f64() * f64::from(c.fps)) as u64 + 1;
                due.saturating_sub(c.video.as_ref().map_or(0, |v| v.frames)) as u32
            } else {
                0
            };
            if count > 0 {
                match &mut c.video {
                    Some(v) => v.push(img, count),
                    None => match capture::Video::start(&c.file, c.fps, img) {
                        Ok(mut v) => {
                            v.push(img, count - 1);
                            c.video = Some(v);
                        }
                        Err(e) => {
                            c.done = true;
                            eprintln!("{e}");
                            set_status(&self.session.board, e);
                            continue;
                        }
                    },
                }
            }
            if (c.scaled && c.next >= c.stop) || (!c.scaled && t >= c.stop) {
                self.finish_clip(i);
            }
        }
    }

    /// Asks for a picture of this frame; `capture_begin` gets it.
    pub(super) fn shoot(&self, ctx: &egui::Context, shot: Shot) {
        let deliver = self.deliver.clone();
        ctx.request_screenshot(move |img| {
            let _ = deliver.send((shot, img));
        });
    }

    /// The views that are open, docked or not.
    pub(super) fn screens(&self) -> Vec<Screen> {
        let open = [
            (self.show_board, Screen::Sil),
            (self.panes.xcp_open(), Screen::Xcp),
        ];
        open.into_iter()
            .filter(|(open, _)| *open)
            .map(|(_, s)| s)
            .collect()
    }

    /// Starts to capture every open view to a file of its own.
    pub(super) fn shoot_screens(&mut self, t: u64) {
        let name = |s: Screen| {
            let stem = self.capture_name(t, "png").with_extension("");
            (
                s,
                PathBuf::from(format!("{}_{}.png", stem.display(), s.suffix())),
            )
        };
        let left = self.screens().into_iter().map(name).collect();
        self.tour = Some(Tour {
            t,
            left,
            frames: 0,
            saved: Vec::new(),
        });
    }

    /// Saves the view that was captured, and goes on to the next one.
    fn screen_taken(&mut self, img: &egui::ColorImage) {
        let Some(tour) = &mut self.tour else { return };
        if let Some((_, path)) = tour.left.pop_front() {
            tour.saved.push(match capture::save_image(img, &path) {
                Ok(()) => format!("saved {}", path.display()),
                Err(e) => e,
            });
        }
        tour.frames = 0;
        if tour.left.is_empty() {
            set_status(&self.session.board, tour.saved.join(", "));
            self.tour = None;
        }
    }

    /// Before drawing: takes delivered screenshots and moves the hold on.
    pub(super) fn capture_begin(&mut self, t: u64) {
        while let Ok((shot, img)) = self.taken.try_recv() {
            match shot {
                Shot::Sync(t) => {
                    self.in_flight = false;
                    self.on_frame(t, &img);
                }
                Shot::Manual(path) => {
                    let status = match capture::save_image(&img, &path) {
                        Ok(()) => format!("saved {}", path.display()),
                        Err(e) => e,
                    };
                    set_status(&self.session.board, status);
                }
                Shot::Screen => self.screen_taken(&img),
            }
        }
        // Unscaled videos past their end get no more frames.
        for i in 0..self.clips.len() {
            if !self.clips[i].done && !self.clips[i].scaled && t >= self.clips[i].stop {
                self.finish_clip(i);
            }
        }
        if let Some(stop) = self.stop_at
            && !self.stopped_at_end
            && t >= stop
        {
            self.stopped_at_end = true;
            self.stop();
            set_status(
                &self.session.board,
                format!("stopped at t = {:.3} s", t as f64 / 1e9),
            );
        }
        let hold = self.next_hold();
        if hold != self.hold {
            self.hold = hold;
            self.session.ctrl.update(|s| s.hold_at = hold);
        }
    }

    /// After drawing: asks for a screenshot of this frame when one is due,
    /// and closes the window when a `[sim] exit` run is done.
    pub(super) fn capture_end(&mut self, ctx: &egui::Context, t: u64) {
        if let Some(tour) = &mut self.tour {
            // Scheduled captures wait: they are of the window as the user has it.
            tour.frames += 1;
            if tour.frames == SETTLE {
                self.shoot(ctx, Shot::Screen);
            }
            return;
        }
        let alive = !self.session.ctrl.quitting();
        let held = self.hold.is_some_and(|h| t >= h);
        let wall = self
            .clips
            .iter()
            .any(|c| !c.done && !c.scaled && t >= c.start && t < c.stop);
        if alive && !self.in_flight && (held || wall) {
            self.in_flight = true;
            self.shoot(ctx, Shot::Sync(t));
        }
        let pending = !self.shots.is_empty() || self.clips.iter().any(|c| !c.done);
        let at_end = self.stop_at.is_none() || self.stopped_at_end;
        if self.exit && !self.exiting && !pending && at_end && !self.in_flight {
            self.exiting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
