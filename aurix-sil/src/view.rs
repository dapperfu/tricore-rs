//! The window.

mod bars;
mod board;
mod can;
mod capture;

use crate::config::{self, Config, Format};
use crate::hostcan::CanBind;
use crate::panes::{self, Screen};
use crate::record::Recording;
use crate::session::{HIST_S, Session, Setup, set_status};
use crate::{dbc, is_elf, plot, project, xcp};
use aurix_kit::chip::Input;
use aurix_kit::{
    Kit,
    io::{Io, States},
    picture::Picture,
};
use can::CanView;
use capture::{Clip, Shot, Tour};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

/// An open dialog that starts in `dir`.
fn dialog(title: &str, dir: Option<&Path>) -> rfd::FileDialog {
    let d = rfd::FileDialog::new().set_title(title);
    match dir {
        Some(dir) => d.set_directory(dir),
        None => d,
    }
}

fn read_dbc(path: &Path) -> Result<dbc::Dbc, String> {
    std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|b| dbc::Dbc::parse(&String::from_utf8_lossy(&b)))
        .map_err(|e| format!("DBC {}: {e}", path.display()))
}

pub struct View {
    session: Session,
    pot: u16,
    sent_pot: Option<u16>,
    /// BUTTON1 stays pressed by the input bar.
    latched: bool,
    /// The mouse holds BUTTON1 or RESET, on the picture or in the input bar.
    held: [bool; 2],
    /// What the board was last told of its buttons, BUTTON1 and RESET.
    sent_buttons: [bool; 2],
    elf: PathBuf,
    /// What could not be loaded, until it is closed.
    notice: Option<String>,
    can_bind: CanBind,
    /// Text of the custom interface field in Settings.
    can_custom: String,
    /// The board that is simulated.
    kit: &'static Kit,
    picture: Picture,
    io: Io,
    show_io: bool,
    show_can: bool,
    /// The CAN view floats in a window of its own instead of under the board.
    can_popped: bool,
    /// The loaded DBC; the CAN view shows its signals in a table.
    decoder: Option<dbc::Decoder>,
    /// What the CAN view shows. Loading a DBC chooses the messages.
    can_view: CanView,
    /// Highlight changed values in amber for a second.
    can_diff: bool,
    /// `[record]`: recording starts with each session and is saved on exit.
    record: Option<config::Record>,
    /// The other ELFs started with this one (their boards run in child processes).
    peers: Vec<PathBuf>,
    /// The simulation has a GDB server on `gdb_port`.
    gdb: bool,
    gdb_port: u16,
    /// Run speed, a multiple of real time, and run-as-fast-as-possible.
    speed: f64,
    max: bool,
    /// `[calibration]`: where the A2L is and the XCP CAN ids.
    cal_cfg: config::Calibration,
    /// Scheduled images: (virtual ns, file), soonest first.
    shots: Vec<(u64, PathBuf)>,
    clips: Vec<Clip>,
    /// Toolbar videos are scaled to virtual time.
    scaled: bool,
    /// A screenshot has been asked for and not yet delivered.
    in_flight: bool,
    tour: Option<Tour>,
    /// The hold last given to the harness.
    hold: Option<u64>,
    stop_at: Option<u64>,
    stopped_at_end: bool,
    /// Close the window once everything scheduled is done.
    exit: bool,
    exiting: bool,
    /// Videos still being finished by ffmpeg.
    finishing: Vec<thread::JoinHandle<()>>,
    plot: plot::Plot,
    show_plot: bool,
    /// The board with its plot. Without it the tool has the window.
    show_board: bool,
    panes: panes::Panes,
    /// Screenshots that have been taken, and where egui delivers them.
    taken: Receiver<(Shot, Arc<egui::ColorImage>)>,
    deliver: Sender<(Shot, Arc<egui::ColorImage>)>,
}

impl View {
    /// The A2L files of this window's ELF and its peers, in order.
    fn a2l_files(&self) -> Vec<PathBuf> {
        let peers = self
            .peers
            .iter()
            .map(|e| e.with_extension("a2l"))
            .filter(|a| a.is_file());
        self.a2l().into_iter().chain(peers).collect()
    }

    /// The A2L of this board's program, if there is one.
    fn a2l(&self) -> Option<PathBuf> {
        let path = self
            .cal_cfg
            .a2l
            .clone()
            .unwrap_or_else(|| self.elf.with_extension("a2l"));
        path.is_file().then_some(path)
    }

    /// The tool needs the room that the floating CAN view covers. The View
    /// menu brings it back.
    fn make_room(&mut self) {
        if self.can_popped && !self.panes.xcp_open() {
            self.show_can = false;
        }
    }

    fn open_xcp(&mut self) {
        self.make_room();
        let a2l = self.a2l();
        let ids = (self.cal_cfg.cmd_id, self.cal_cfg.res_id);
        self.panes
            .open_xcp(&self.session.bus, &self.elf, a2l.as_deref(), ids);
    }

    /// The switches of the board view and the XCP pane.
    fn pane_switches(&mut self, ui: &mut egui::Ui) {
        ui.toggle_value(&mut self.show_board, "🖥 Board")
            .on_hover_text("The board with its plot");
        let mut xcp = self.panes.xcp_open();
        let about = "Measure and calibrate the program over the simulated CAN bus";
        if ui
            .toggle_value(&mut xcp, "📈 XCP")
            .on_hover_text(about)
            .changed()
        {
            if xcp {
                self.open_xcp()
            } else {
                self.panes.close_xcp()
            }
        }
        ui.toggle_value(&mut self.show_io, "IO").on_hover_text(
            "All LEDs, buttons, parts and connector pins, with the state of each pad",
        );
    }

    /// Start xcp-client with one server connection per A2L.
    fn launch_xcp(&self, a2ls: &[PathBuf]) {
        let exe = std::env::var("XCP_CLIENT").unwrap_or_else(|_| "xcp-client".into());
        let mut cmd = std::process::Command::new(&exe);
        for a in a2ls {
            cmd.arg("--a2l").arg(a);
        }
        // Point xcp-client at the CAN interface this board is bound to.
        if let Ok(Some(iface)) = self.can_bind.resolve() {
            let session =
                std::env::temp_dir().join(format!("aurix-sil-xcp-{}.toml", std::process::id()));
            let text = format!("[connection]\ntransport = \"socketcan\"\ntarget = \"{iface}\"\n");
            if std::fs::write(&session, text).is_ok() {
                cmd.arg("--config").arg(&session);
            }
        }
        if let Err(e) = cmd.spawn() {
            self.session.board.lock().expect("board lock").status = format!("{exe}: {e}");
        }
    }

    /// The calibration watcher for this ELF, if it has an A2L with
    /// scalar calibrations.
    fn snoop(&self) -> Option<xcp::Snoop> {
        let path = self
            .cal_cfg
            .a2l
            .clone()
            .unwrap_or_else(|| self.elf.with_extension("a2l"));
        let a2l = xcp::A2l::load(&path).ok()?;
        (!a2l.chars.is_empty())
            .then(|| xcp::Snoop::new(a2l, self.cal_cfg.cmd_id, self.cal_cfg.res_id))
    }

    fn start_session(&mut self) {
        self.session = Session::start(Setup {
            kit: self.kit,
            elf: self.elf.clone(),
            can: self.can_bind.clone(),
            gdb: self.gdb.then_some(self.gdb_port),
            snoop: self.snoop(),
            pot: self.pot,
        });
        let a2l = self.a2l();
        self.panes
            .xcp_restart(&self.session.bus, &self.elf, a2l.as_deref());
        self.push_pace();
        self.hold = None;
    }

    fn load(&mut self, elf: PathBuf) {
        self.session.end();
        self.elf = elf;
        self.save_cfg_recording();
        self.start_session();
        self.sent_pot = None;
        self.latched = false;
        self.sent_buttons = [false; 2];
        if self.record.is_some() {
            self.start_recording();
        }
    }

    /// Loads a program, with the A2L and DBC files in its folder.
    fn select_elf(&mut self, elf: PathBuf) {
        if !is_elf(&elf) {
            self.notice = Some(format!("{}: not an ELF file", elf.display()));
            return;
        }
        self.notice = None;
        self.cal_cfg.a2l = project::a2l(&elf);
        // The signals of another program would be wrong for this one.
        self.unload_dbc();
        self.load_dbc(&project::dbcs(&elf));
        self.load(elf);
    }

    /// Takes the messages of all these files. One that cannot be read is named.
    fn load_dbc(&mut self, paths: &[PathBuf]) {
        let (mut all, mut names) = (dbc::Dbc::default(), Vec::new());
        for p in paths {
            match read_dbc(p) {
                Ok(d) => {
                    all.messages.extend(d.messages);
                    names.push(p.file_name().unwrap_or_default().to_string_lossy());
                }
                Err(e) => self.notify(e),
            }
        }
        if !names.is_empty() {
            self.decoder = Some(dbc::Decoder::new(all, names.join(", ")));
            self.can_view = CanView::Messages;
        }
    }

    fn unload_dbc(&mut self) {
        self.decoder = None;
        self.can_view = CanView::Frames;
    }

    fn notify(&mut self, text: String) {
        self.notice = Some(match self.notice.take() {
            Some(n) => format!("{n}\n{text}"),
            None => text,
        });
    }

    /// Chooses the program, for the menu and the toolbar.
    fn select_button(&mut self, ui: &mut egui::Ui) {
        let about = "Load a program, with the A2L, DBC and source files in its folder";
        if ui.button("Select ELF…").on_hover_text(about).clicked() {
            ui.close();
            let picked = dialog("Select ELF", self.elf.parent())
                .add_filter("ELF", &["elf", "ELF"])
                .add_filter("All files", &["*"])
                .pick_file();
            if let Some(p) = picked {
                self.select_elf(p);
            }
        }
    }

    fn stop_sim(&mut self) {
        self.session.end();
        self.save_cfg_recording();
        set_status(&self.session.board, "simulation stopped");
    }

    /// Hands the speed to the harness; pacing starts over from here.
    fn push_pace(&self) {
        let (speed, max) = (self.speed, self.max);
        self.session.ctrl.update(|s| {
            s.speed = speed;
            s.max = max;
            s.pace += 1;
        });
    }

    fn start_recording(&self) {
        let mut board = self.session.board.lock().expect("board lock");
        board.rec = Some(Recording::new(
            self.kit.board,
            self.elf.display().to_string(),
        ));
        board.status = "recording".into();
    }

    /// Stops recording and returns what was recorded.
    fn take_recording(&self) -> Option<Recording> {
        self.session.board.lock().expect("board lock").rec.take()
    }

    fn save_recording(&self, rec: &Recording, base: &Path, formats: &[Format]) {
        let status = match rec.save_all(base, formats) {
            Ok(files) => format!(
                "saved {} samples, {} calibration events to {}",
                rec.samples.len(),
                rec.cal.len(),
                files
                    .iter()
                    .map(|f| f.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Err(e) => format!("could not save recording: {e}"),
        };
        eprintln!("{status}");
        set_status(&self.session.board, status);
    }

    fn save_cfg_recording(&self) {
        if let (Some(r), Some(mut rec)) = (&self.record, self.take_recording()) {
            if !r.calibrations {
                rec.cal.clear();
            }
            self.save_recording(&rec, &r.file, &r.formats);
        }
    }

    /// Stops the recording and asks where to save it: the name chosen is
    /// written as both .mf4 and .h5.
    fn save_recording_as(&self) {
        let Some(rec) = self.take_recording() else {
            return;
        };
        let stem = self
            .elf
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "recording".into());
        let path = rfd::FileDialog::new()
            .set_title("Save recording (writes .mf4 and .h5)")
            .set_file_name(&stem)
            .save_file();
        match path {
            Some(path) => self.save_recording(&rec, &path, &[Format::Mf4, Format::H5]),
            // Cancelled: keep the samples so they can be saved later.
            None => self.session.board.lock().expect("board lock").rec = Some(rec),
        }
    }

    fn recording(&self) -> Option<usize> {
        let board = self.session.board.lock().expect("board lock");
        board.rec.as_ref().map(|r| r.samples.len())
    }

    fn run(&self) {
        self.session.ctrl.update(|s| s.running = true);
    }

    fn stop(&self) {
        self.session.ctrl.update(|s| {
            s.running = false;
            s.steps = 0;
        });
    }

    fn step(&self) {
        self.session.ctrl.update(|s| s.steps += 1);
    }

    pub fn new(
        cc: &eframe::CreationContext<'_>,
        kit: &'static Kit,
        cfg: Config,
        peers: Vec<PathBuf>,
    ) -> Self {
        let can = CanBind::parse(&cfg.sim.can);
        let mut plot = plot::Plot::new(cfg.plot.window.clamp(0.01, HIST_S));
        for s in &cfg.plot.signals {
            for a in s.axis.iter().filter_map(|a| plot::Axis::parse(a)) {
                plot.set(&s.name, a);
            }
        }
        let mut shots: Vec<(u64, PathBuf)> = cfg
            .image
            .iter()
            .map(|i| (i.at_ns(), i.file.clone()))
            .collect();
        shots.sort_by_key(|s| s.0);
        let clips = cfg.video.iter().map(Clip::scheduled).collect();
        let (deliver, taken) = channel();
        let mut view = Self {
            session: Session::stopped(),
            elf: cfg.sim.elf[0].clone(),
            notice: None,
            can_custom: match &can {
                CanBind::Iface(i) => i.clone(),
                CanBind::Off => "slcan0".into(),
            },
            can_bind: can,
            kit,
            picture: Picture::new(&cc.egui_ctx, kit),
            io: Io::new(kit),
            show_io: cfg.panes.io,
            show_can: true,
            can_popped: false,
            decoder: None,
            can_view: CanView::Frames,
            can_diff: false,
            pot: 2048,
            sent_pot: None,
            latched: false,
            held: [false; 2],
            sent_buttons: [false; 2],
            record: cfg.record,
            peers,
            gdb: cfg.sim.gdb.is_some(),
            gdb_port: cfg.sim.gdb.unwrap_or(1234),
            speed: cfg.sim.speed,
            max: cfg.sim.max,
            cal_cfg: cfg.calibration,
            shots,
            clips,
            scaled: true,
            in_flight: false,
            tour: None,
            hold: None,
            stop_at: cfg.sim.stop_at.map(config::secs_ns),
            stopped_at_end: false,
            exit: cfg.sim.exit,
            exiting: false,
            finishing: Vec::new(),
            plot,
            show_plot: cfg.plot.show,
            show_board: cfg.panes.board,
            panes: panes::Panes::default(),
            taken,
            deliver,
        };
        if cfg.panes.xcp {
            view.open_xcp();
        }
        if cfg.sim.start {
            // Hold at the first capture before the first quantum runs.
            let hold = view.next_hold();
            view.start_session();
            view.hold = hold;
            view.session.ctrl.update(|s| s.hold_at = hold);
            if view.record.is_some() {
                view.start_recording();
            }
        }
        // Without one in the config, those beside the ELF, as for the A2L.
        let dbcs = cfg
            .sim
            .dbc
            .map_or_else(|| project::dbcs(&view.elf), |p| vec![p]);
        view.load_dbc(&dbcs);
        view
    }
}

impl eframe::App for View {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint();
        let (t, speedup, status, lights) = {
            let b = self.session.board.lock().expect("board lock");
            (b.t, b.speedup, b.status.clone(), b.lights())
        };
        self.capture_begin(t);
        self.panes.poll();
        self.held = [false; 2];
        self.menu_bar(ui);
        self.tool_bar(ui, t, speedup);
        self.input_bar(ui);
        if let Some(n) = self.notice.clone() {
            egui::Panel::top("notice").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("✕").on_hover_text("Close").clicked() {
                        self.notice = None;
                    }
                    ui.colored_label(ui.visuals().warn_fg_color, n);
                });
            });
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.label(status);
        });
        let frames = std::mem::take(&mut self.session.board.lock().expect("board lock").frames);
        if let Some(d) = &mut self.decoder {
            frames.iter().for_each(|f| d.feed(f));
        }
        // The view that is captured now has the window to itself.
        let alone = self
            .tour
            .as_ref()
            .and_then(|tour| tour.left.front())
            .map(|(s, _)| *s);
        let tool = alone == Some(Screen::Xcp);
        if !tool {
            self.can_window(&ctx);
        }
        if alone.is_none() {
            self.io_window(&ctx);
        }
        let note = (!self.session.ctrl.running())
            .then_some("Stopped. ▶ Run lets the program go on, for XCP too.");
        let of = self
            .elf
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.panes
            .show_undocked(&ctx, &mut self.plot.window, note, &of, tool);
        let width = ui.available_width();
        let docked = self.panes.docked();
        let can = self.can_docked();
        if tool {
            self.panes.show(ui, &mut self.plot.window, note);
        } else if !self.show_board {
            if docked {
                // The tool keeps the full height beside it.
                if can {
                    egui::Panel::left("can_alone")
                        .resizable(true)
                        .default_size(width * 0.28)
                        .min_size(240.0)
                        .show(ui, |ui| self.can_contents(ui));
                }
                self.panes.show(ui, &mut self.plot.window, note);
            } else if can {
                egui::CentralPanel::default().show(ui, |ui| self.can_contents(ui));
            } else {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.weak("Nothing is docked here. Board and XCP in the toolbar open a view.")
                    });
                });
            }
        } else if docked && alone.is_none() {
            // The tool gets the most room: the board stands above the CAN view
            // and the plot beside them.
            egui::Panel::left("board")
                .resizable(true)
                .default_size(width * 0.28)
                .min_size(240.0)
                .show(ui, |ui| {
                    if self.show_plot {
                        // Each layout keeps the split it was given.
                        let (id, part) = if can {
                            ("plot_below_can", 0.35)
                        } else {
                            ("plot", 0.6)
                        };
                        egui::Panel::bottom(id)
                            .resizable(true)
                            .default_size(ui.available_height() * part)
                            .min_size(160.0)
                            .show(ui, |ui| self.plot_contents(ui));
                    }
                    self.board_and_can(ui, lights, "can_beside_tools", 0.45);
                });
            self.panes.show(ui, &mut self.plot.window, note);
        } else {
            if self.show_plot {
                egui::Panel::right("plot")
                    .resizable(true)
                    .default_size(width * 0.38)
                    .min_size(260.0)
                    .show(ui, |ui| self.plot_contents(ui));
            }
            self.board_and_can(ui, lights, "can", 0.3);
        }
        self.send_buttons();
        self.capture_end(&ctx, t);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.session.ctrl.shutdown();
        self.save_cfg_recording();
        for i in 0..self.clips.len() {
            if !self.clips[i].done {
                self.finish_clip(i);
            }
        }
        for h in self.finishing.drain(..) {
            let _ = h.join();
        }
    }
}

impl View {
    /// Tells the board about its buttons, if they have changed.
    fn send_buttons(&mut self) {
        let pressed = [self.latched || self.held[0], self.held[1]];
        let before = std::mem::replace(&mut self.sent_buttons, pressed);
        for n in 0..pressed.len() {
            if pressed[n] != before[n] {
                self.session.ctrl.input(Input::Button(n, pressed[n]));
            }
        }
    }

    /// The list of all IO, if it is open. Without a simulation the pads have no state.
    fn io_window(&mut self, ctx: &egui::Context) {
        let states = {
            let mut b = self.session.board.lock().expect("board lock");
            b.io_open = self.show_io && !self.session.ctrl.quitting();
            if b.io_open {
                b.io.clone()
            } else {
                States::new()
            }
        };
        if self.show_io {
            self.io.window(ctx, self.kit, &mut self.show_io, &states);
        }
    }

    fn can_docked(&self) -> bool {
        self.show_can && !self.can_popped
    }

    /// The board and, if it is docked, the CAN view under it, as wide as the
    /// board's column. It starts with `part` of the height.
    fn board_and_can(
        &mut self,
        ui: &mut egui::Ui,
        lights: ([f32; 3], [f32; 6]),
        id: &'static str,
        part: f32,
    ) {
        if self.can_docked() {
            let height = ui.available_height();
            egui::Panel::bottom(id)
                .resizable(true)
                .default_size(height * part)
                .min_size(80.0)
                .max_size(height * 0.8)
                .show(ui, |ui| self.can_contents(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.board_view(ui, lights));
    }

    /// The channel table and the plot.
    fn plot_contents(&mut self, ui: &mut egui::Ui) {
        let b = self.session.board.lock().expect("board lock");
        self.plot.learn(&b.cal);
        ui.horizontal(|ui| {
            ui.strong("Channels");
            ui.label("Time scale");
            ui.add(
                egui::DragValue::new(&mut self.plot.window)
                    .range(0.01..=HIST_S)
                    .speed(0.05)
                    .max_decimals(3)
                    .suffix(" s"),
            )
            .on_hover_text(
                "Time scale: seconds of virtual time across this plot and that of the XCP pane",
            );
        });
        self.plot.table(ui, &b.hist, &b.cal);
        ui.separator();
        self.plot.draw(ui, &b.hist, &b.cal, b.t as f64 / 1e9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{KIT, program};

    /// Draws one frame and returns the texts in it.
    fn texts(v: &mut View, ctx: &egui::Context) -> String {
        places(v, ctx)
            .into_iter()
            .map(|(t, ..)| t)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Draws one frame and returns each text, where it is, and the area it may be in.
    fn places(v: &mut View, ctx: &egui::Context) -> Vec<(String, egui::Rect, egui::Rect)> {
        let mut frame = eframe::Frame::_new_kittest();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 820.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| eframe::App::ui(v, ui, &mut frame));
        let text = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.visual_bounding_rect(),
                s.clip_rect,
            )),
            _ => None,
        };
        let texts = out.shapes.iter().filter_map(text).collect();
        out.drop_without_applying_deltas();
        texts
    }

    /// An ELF brings the A2L and DBC files of its folder.
    #[test]
    fn select_an_elf() {
        let from = program("Buttons_Pot_CAN");
        let root = std::env::temp_dir().join(format!("aurix-sil-select-{}", std::process::id()));
        for d in ["full", "bare"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::copy(&from, root.join(d).join("App.elf")).unwrap();
        }
        let (full, bare) = (root.join("full/App.elf"), root.join("bare/App.elf"));
        let a2l = root.join("full/names.a2l");
        std::fs::write(&a2l, "").unwrap();
        std::fs::write(root.join("full/bad.dbc"), "nothing").unwrap();
        std::fs::write(root.join("full/bus.dbc"), "BO_ 291 Pot: 8 Board\n").unwrap();
        std::fs::write(root.join("full/lamp.dbc"), "BO_ 292 Lamp: 8 Board\n").unwrap();

        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(from);
        (cfg.sim.can, cfg.sim.start) = ("off".into(), false);
        let mut v = View::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            KIT,
            cfg,
            Vec::new(),
        );
        // egui lays out the second row of the toolbar after the first frame.
        texts(&mut v, &ctx);
        let t = texts(&mut v, &ctx);
        assert!(t.contains("Select ELF…"), "{t}");
        // The program it starts with has its DBC too, and only its own.
        assert_eq!(v.decoder.as_ref().unwrap().name, "Buttons_Pot_CAN.dbc");
        assert_eq!(v.can_view, CanView::Messages);
        assert!(t.contains("Rate"), "{t}");
        v.can_view = CanView::Frames;
        texts(&mut v, &ctx);
        assert!(!texts(&mut v, &ctx).contains("Rate"));

        v.select_elf(full.clone());
        assert_eq!((&v.elf, v.a2l()), (&full, Some(a2l.clone())));
        let d = v.decoder.as_ref().unwrap();
        assert_eq!(
            (d.name.as_str(), d.dbc.messages.len()),
            ("bus.dbc, lamp.dbc", 2)
        );
        assert_eq!(v.can_view, CanView::Messages);
        assert!(!v.session.ctrl.quitting());
        texts(&mut v, &ctx);
        assert!(texts(&mut v, &ctx).contains("bad.dbc"));

        // What is not an ELF changes nothing.
        v.select_elf(a2l.clone());
        assert_eq!((&v.elf, v.a2l()), (&full, Some(a2l)));
        assert!(v.notice.as_ref().unwrap().contains("not an ELF"));

        // Nothing of the program before is left.
        v.select_elf(bare.clone());
        assert_eq!((&v.elf, v.a2l(), &v.notice), (&bare, None, &None));
        assert!(v.decoder.is_none() && v.can_view == CanView::Frames);
        v.session.end();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The board can be hidden, and a tool undocked and docked again.
    #[test]
    fn board_and_docking() {
        let elf = program("Buttons_Pot_CAN");
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(elf);
        (cfg.sim.can, cfg.sim.start, cfg.panes.xcp) = ("off".into(), false, true);
        let mut v = View::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            KIT,
            cfg,
            Vec::new(),
        );
        let draw = |v: &mut View| {
            texts(v, &ctx);
            texts(v, &ctx)
        };
        let has = |t: &str, line: &str| t.lines().any(|l| l == line);
        // The CAN view would take the place of what is hidden.
        v.show_can = false;
        // "Channels" heads the plot of the board.
        let t = draw(&mut v);
        assert!(has(&t, "Channels") && has(&t, "Undock"), "{t}");
        v.show_board = false;
        let t = draw(&mut v);
        assert!(!has(&t, "Channels") && has(&t, "Undock"), "{t}");

        // Undocked it stays open, and leaves the main window to the rest.
        v.panes.xcp_out = true;
        let t = draw(&mut v);
        assert!(
            has(&t, "Dock") && !has(&t, "Undock") && t.contains("Nothing is docked"),
            "{t}"
        );
        assert!(v.panes.xcp_open() && !v.panes.docked());
        v.show_board = true;
        let t = draw(&mut v);
        assert!(has(&t, "Channels") && has(&t, "Dock"), "{t}");
        v.panes.xcp_out = false;
        assert!(has(&draw(&mut v), "Undock") && v.panes.docked());
    }

    /// The IO list has the state of the pads once the board runs, and none after it.
    #[test]
    fn io_list() {
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(program("Buttons_Pot_CAN"));
        (cfg.sim.can, cfg.panes.io) = ("off".into(), true);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut v = View::new(&cc, KIT, cfg, Vec::new());
        let start = std::time::Instant::now();
        while !texts(&mut v, &ctx).contains("input, pull-up") {
            assert!(start.elapsed().as_secs() < 20);
            thread::sleep(std::time::Duration::from_millis(20));
        }
        let t = texts(&mut v, &ctx);
        assert!(t.contains("LED1") && t.contains("P00.5"), "{t}");
        v.session.end();
        let t = texts(&mut v, &ctx);
        assert!(t.contains("LED1") && !t.contains("pull-up"), "{t}");
        v.show_io = false;
        assert!(!texts(&mut v, &ctx).contains("BUTTON1\nP00.7"));
    }

    /// The CAN view is docked under the board and no wider; XCP beside them
    /// has the full height.
    #[test]
    fn can_is_under_the_board() {
        let elf = program("Buttons_Pot_CAN");
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(elf);
        (cfg.sim.can, cfg.sim.start, cfg.panes.xcp) = ("off".into(), false, true);
        let mut v = View::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            KIT,
            cfg,
            Vec::new(),
        );
        // Where "Messages" of the CAN view and "Undock" of XCP are.
        let look = |v: &mut View| {
            for _ in 0..3 {
                texts(v, &ctx);
            }
            let all = places(v, &ctx);
            ["Messages", "Undock"]
                .map(|n| all.iter().find(|p| p.0 == n).map(|p| (p.1, p.2)).unwrap())
        };
        for board in [true, false] {
            v.show_board = board;
            let [(can, can_area), (xcp, xcp_area)] = look(&mut v);
            assert!(can_area.contains_rect(can), "{can} outside {can_area}");
            assert!(
                can_area.right() <= xcp.left() && can_area.right() <= xcp_area.left() + 1.0,
                "{can_area} {xcp_area}"
            );
            assert!(
                xcp_area.bottom() >= can_area.bottom(),
                "{can_area} {xcp_area}"
            );
            // With the board, the CAN view is under it.
            assert_eq!(can.top() > xcp.bottom() + 50.0, board, "{can} {xcp}");
        }
    }

    /// Each open view is captured alone, to a file of its own, and then the
    /// window is as before.
    #[test]
    fn captures_every_view() {
        let elf = program("Buttons_Pot_CAN");
        let dir = std::env::temp_dir().join(format!("aurix-sil-views-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(elf);
        (cfg.sim.can, cfg.sim.start, cfg.panes.xcp) = ("off".into(), false, true);
        let mut v = View::new(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            KIT,
            cfg,
            Vec::new(),
        );
        v.panes.xcp_out = true;
        let has = |t: &str, line: &str| t.lines().any(|l| l == line);
        let image = Arc::new(egui::ColorImage::filled([4, 4], egui::Color32::RED));
        assert_eq!(v.screens(), [Screen::Sil, Screen::Xcp]);

        v.shoot_screens(1_500_000_000);
        let names = ["sil", "xcp"].map(|s| format!("Buttons_Pot_CAN_1.500s_{s}.png"));
        let left = &mut v.tour.as_mut().unwrap().left;
        assert!(left.iter().map(|(_, p)| p).eq(names.iter().map(Path::new)));
        left.iter_mut().for_each(|(_, p)| *p = dir.join(&*p));
        assert_eq!(v.next_hold(), Some(1_500_000_000));
        texts(&mut v, &ctx);
        assert!(has(&texts(&mut v, &ctx), "Channels"));
        v.deliver.send((Shot::Screen, Arc::clone(&image))).unwrap();
        texts(&mut v, &ctx);
        let t = texts(&mut v, &ctx);
        assert!(!has(&t, "Channels") && has(&t, "Dock"), "{t}");
        v.deliver.send((Shot::Screen, image)).unwrap();
        texts(&mut v, &ctx);
        let t = texts(&mut v, &ctx);
        assert!(has(&t, "Channels") && has(&t, "Dock"), "{t}");
        assert!(v.tour.is_none() && v.panes.xcp_out && v.next_hold().is_none());
        assert!(names.iter().all(|n| dir.join(n).is_file()));

        // A view that is not open gets no file.
        v.show_board = false;
        assert_eq!(v.screens(), [Screen::Xcp]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The mouse presses BUTTON1 on the picture for as long as it is held, and RESET once.
    #[test]
    fn buttons_on_the_picture() {
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        cfg.sim.elf.push(program("Buttons_Pot_CAN"));
        (cfg.sim.can, cfg.sim.start) = ("off".into(), false);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut v = View::new(&cc, KIT, cfg, Vec::new());
        let mut frame = eframe::Frame::_new_kittest();
        let size = egui::vec2(1400.0, 820.0);
        let mut draw = |v: &mut View, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| eframe::App::ui(v, ui, &mut frame));
            let picture = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Mesh(m) if m.texture_id == v.picture.texture() => {
                    Some(m.calc_bounds())
                }
                _ => None,
            });
            out.drop_without_applying_deltas();
            picture.unwrap()
        };
        for _ in 0..3 {
            draw(&mut v, Vec::new());
        }
        let picture = draw(&mut v, Vec::new());
        assert!(picture.height() > picture.width());
        let mouse = |pos: egui::Pos2, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        // The places of the buttons, as parts of the upright picture.
        for (i, y) in [(0, 97.5 / 1396.0), (1, 97.5 / 1396.0)] {
            let x = [59.5, 144.5][i] / 725.0;
            let at = picture.min + picture.size() * egui::vec2(x, y);
            draw(&mut v, vec![egui::Event::PointerMoved(at)]);
            draw(&mut v, vec![mouse(at, true)]);
            draw(&mut v, Vec::new());
            assert!(v.sent_buttons[i] && !v.sent_buttons[1 - i], "{i}");
            draw(&mut v, vec![mouse(at, false)]);
            draw(&mut v, Vec::new());
            assert_eq!(v.sent_buttons, [false; 2]);
        }
        // The switch in the input bar holds it.
        v.latched = true;
        draw(&mut v, Vec::new());
        assert_eq!(v.sent_buttons, [true, false]);
    }
}
