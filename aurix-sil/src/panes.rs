//! The tool that opens beside the board: xcp-client, on the simulated CAN bus.

use std::path::Path;
use std::sync::{Arc, Mutex};

use xcp_client::session::Command;
use xcp_client::ui::{Tab, XcpApp};

use crate::bus::{self, Bus};
use crate::session::HIST_S;

/// The width, in points, from which the toolbar of the tool is one row with room for Undock at its
/// right end.
const XCP_ROW: f32 = 400.0;

/// The tool keeps this much space around its toolbar.
const TOOLBAR_MARGIN: egui::Vec2 = egui::vec2(8.0, 4.0);

/// How often the server is asked: a program that has just started may not
/// listen yet.
const TRIES: u32 = 3;

struct Xcp {
    app: XcpApp,
    bus: bus::Current,
    /// Connects left to try, once the last one has failed.
    tries: u32,
    asked: bool,
    /// Start DAQ again once connected: it ran before a restart.
    daq: bool,
}

impl Xcp {
    /// Connects by itself: the server is the program on the board.
    fn poll(&mut self) {
        let s = &self.app.sessions[0];
        let g = s.shared.lock().expect("xcp lock");
        if g.status.starts_with("connected") {
            self.tries = 0;
            if std::mem::take(&mut self.daq) {
                let on = s.selected.iter().enumerate().filter(|(_, on)| **on);
                let _ = s.tx.send(Command::Start {
                    selected: on.map(|(i, _)| i).collect(),
                });
            }
            return;
        }
        let failed = g
            .log
            .last()
            .is_some_and(|l| l.starts_with("CONNECT failed"));
        if self.tries == 0 || (self.asked && !failed) {
            return;
        }
        let (Some(module), Ok(opts)) = (g.module.clone(), s.opts()) else {
            return;
        };
        drop(g);
        if failed {
            // Not to be taken for the next answer.
            s.shared
                .lock()
                .expect("xcp lock")
                .log("CONNECT again".into());
        }
        self.tries -= 1;
        self.asked = true;
        let _ = s.tx.send(Command::Connect {
            kind: s.kind.clone(),
            target: s.target.clone(),
            module: Box::new(module),
            opts,
        });
    }
}

/// A view that fills the window while it is captured.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Sil,
    Xcp,
}

impl Screen {
    /// The end of the name of its file.
    pub fn suffix(self) -> &'static str {
        match self {
            Screen::Sil => "sil",
            Screen::Xcp => "xcp",
        }
    }
}

#[derive(Default)]
pub struct Panes {
    xcp: Option<Xcp>,
    /// The tool is undocked: in a window of its own, while it is open.
    pub xcp_out: bool,
}

impl Panes {
    pub fn xcp_open(&self) -> bool {
        self.xcp.is_some()
    }

    pub fn open_xcp(&mut self, bus: &Arc<Bus>, elf: &Path, a2l: Option<&Path>, ids: (u32, u32)) {
        let current: bus::Current = Arc::new(Mutex::new(Arc::clone(bus)));
        let session = bus::session(&current, elf, a2l, ids);
        let mut app = XcpApp::new(vec![session], false);
        // It connects by itself, so the first screen is what the program has.
        let measures = app.sessions[0]
            .shared
            .lock()
            .expect("xcp lock")
            .module
            .as_ref()
            .is_some_and(|m| !m.measurements.is_empty());
        let first = if measures {
            Tab::Measure
        } else {
            Tab::Calibrate
        };
        if let Some(at) = app.dock.find_tab(&first) {
            let _ = app.dock.set_active_tab(at);
        }
        self.xcp = Some(Xcp {
            app,
            bus: current,
            tries: TRIES,
            asked: false,
            daq: false,
        });
    }

    pub fn close_xcp(&mut self) {
        if let Some(x) = self.xcp.take() {
            // The worker does this, then ends as the session is gone.
            let _ = x.app.sessions[0].tx.send(Command::Stop);
            let _ = x.app.sessions[0].tx.send(Command::Disconnect);
        }
    }

    /// The program was started again, or another one.
    pub fn xcp_restart(&mut self, bus: &Arc<Bus>, elf: &Path, a2l: Option<&Path>) {
        let Some(x) = &mut self.xcp else { return };
        *x.bus.lock().expect("bus lock") = Arc::clone(bus);
        let s = &mut x.app.sessions[0];
        x.daq |= s.shared.lock().expect("xcp lock").daq_running;
        let _ = s.tx.send(Command::Lost);
        // The worker may take a moment; until then this would look connected.
        s.shared.lock().expect("xcp lock").status = "disconnected".into();
        bus::describe(s, elf, a2l);
        x.daq &= s.selected.contains(&true);
        x.tries = TRIES;
        x.asked = false;
    }

    /// Lets the tool go on, drawn or not.
    pub fn poll(&mut self) {
        if let Some(x) = &mut self.xcp {
            x.poll();
        }
    }

    /// Whether the tool is open in the main window.
    pub fn docked(&self) -> bool {
        self.xcp_open() && !self.xcp_out
    }

    /// Draws the tool, docked or not, into the rest of `ui`. `window` is the time scale, in
    /// seconds, that the XCP plot shares with the one of the board.
    pub fn show(&mut self, ui: &mut egui::Ui, window: &mut f64, note: Option<&str>) {
        show_note(ui, note);
        egui::CentralPanel::default().show(ui, |ui| self.xcp_pane(ui, window));
    }

    /// Draws the undocked tool in a window of its own. `of` names the program in the title. While
    /// it is `away`, in the main window to be captured, its window is empty: without it, the
    /// window would close and lose its place.
    pub fn show_undocked(
        &mut self,
        ctx: &egui::Context,
        window: &mut f64,
        note: Option<&str>,
        of: &str,
        away: bool,
    ) {
        if self.xcp_open() && self.xcp_out {
            let closed = own_window(ctx, "xcp_window", format!("XCP: {of}"), |ui| {
                if !away {
                    self.show(ui, window, note);
                }
            });
            self.xcp_out &= !closed;
        }
    }

    fn xcp_pane(&mut self, ui: &mut egui::Ui, window: &mut f64) {
        let Some(x) = &mut self.xcp else { return };
        with_dock_button(ui, "XCP", XCP_ROW, &mut self.xcp_out, |ui| {
            x.app.window_s = *window;
            x.app.show(ui);
            *window = x.app.window_s.min(HIST_S);
        });
    }
}

fn show_note(ui: &mut egui::Ui, note: Option<&str>) {
    if let Some(note) = note {
        egui::Panel::top("note").show(ui, |ui| ui.colored_label(ui.visuals().warn_fg_color, note));
    }
}

/// Draws a tool with Undock or Dock at the right end of its toolbar. In a pane
/// narrower than `row` the button would cover the toolbar, so it stands above it.
fn with_dock_button(
    ui: &mut egui::Ui,
    name: &str,
    row: f32,
    out: &mut bool,
    tool: impl FnOnce(&mut egui::Ui),
) {
    if ui.available_width() < row {
        ui.horizontal(|ui| {
            ui.strong(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                dock_button(ui, out)
            });
        });
        return tool(ui);
    }
    let mut at = ui.available_rect_before_wrap().shrink2(TOOLBAR_MARGIN);
    at.set_height(ui.spacing().interact_size.y);
    tool(ui);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    dock_button(
        &mut ui.new_child(
            egui::UiBuilder::new()
                .id_salt("dock")
                .max_rect(at)
                .layout(layout),
        ),
        out,
    );
}

fn dock_button(ui: &mut egui::Ui, out: &mut bool) {
    let (label, about) = if *out {
        ("Dock", "Put this back into the main window")
    } else {
        ("Undock", "Move this to a window of its own")
    };
    if ui.button(label).on_hover_text(about).clicked() {
        *out = !*out;
    }
}

/// Draws into a window of the desktop. Returns whether the user closed it.
fn own_window(
    ctx: &egui::Context,
    id: &str,
    title: String,
    mut draw: impl FnMut(&mut egui::Ui),
) -> bool {
    let builder = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([960.0, 720.0]);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(id), builder, |ui, _| {
        draw(ui);
        ui.ctx().input(|i| i.viewport().close_requested())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hostcan::CanBind;
    use crate::session::{Session, Setup};
    use crate::tests::{KIT, program};
    use std::time::{Duration, Instant};

    const LIMIT: Duration = Duration::from_secs(40);

    /// Undock is at the right end of the toolbar and covers none of it; in a narrow pane it is
    /// above it.
    #[test]
    fn undock_is_on_the_toolbar() {
        let elf = program("Buttons_Pot_CAN");
        let mut s = start(&elf);
        let mut p = Panes::default();
        p.open_xcp(&s.bus, &elf, None, (0x667, 0x7E1));
        // The panel around the tool has a margin of its own.
        for (width, same) in [(XCP_ROW + 20.0, true), (XCP_ROW - 20.0, false)] {
            let ctx = egui::Context::default();
            let mut found = [None; 2];
            for _ in 0..3 {
                let size = egui::vec2(width, 600.0);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let out = ctx.run_ui(input, |ui| p.show(ui, &mut 10.0, None));
                for c in &out.shapes {
                    if let egui::Shape::Text(t) = &c.shape {
                        let at = t.galley.rect.translate(t.pos.to_vec2());
                        if t.galley.text().ends_with("Start DAQ") {
                            found[0] = Some(at)
                        }
                        if t.galley.text() == "Undock" {
                            found[1] = Some(at)
                        }
                    }
                }
                out.drop_without_applying_deltas();
            }
            let (last, undock) = (found[0].unwrap(), found[1].unwrap());
            assert!(undock.right() > width - 30.0, "{width}: {undock:?}");
            if same {
                let off = (undock.center().y - last.center().y).abs();
                assert!(
                    off < 1.5 && undock.left() > last.right() + 8.0,
                    "{last:?} {undock:?}"
                );
            } else {
                assert!(undock.bottom() < last.top(), "{last:?} {undock:?}");
            }
        }
        p.close_xcp();
        s.end();
    }

    fn start(elf: &Path) -> Session {
        Session::start(Setup {
            kit: KIT,
            elf: elf.to_path_buf(),
            can: CanBind::Off,
            gdb: None,
            snoop: None,
            pot: 0,
        })
    }

    /// Does what the window does between two frames until `done`.
    fn until(p: &mut Panes, s: &Session, what: &str, mut done: impl FnMut(&mut Panes) -> bool) {
        let start = Instant::now();
        while !done(p) {
            p.poll();
            let log = p
                .xcp
                .as_ref()
                .map(|x| x.app.sessions[0].shared.lock().unwrap().log.clone());
            let status = s.board.lock().unwrap().status.clone();
            assert!(start.elapsed() < LIMIT, "{what}: {status} {log:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn connected(p: &mut Panes) -> bool {
        p.xcp.as_ref().unwrap().app.sessions[0].connected()
    }

    /// The times of the samples of the first measurement.
    fn times(p: &Panes) -> Vec<f64> {
        let g = p.xcp.as_ref().unwrap().app.sessions[0]
            .shared
            .lock()
            .unwrap();
        g.samples
            .get(&0)
            .map(|s| s.iter().map(|p| p[0]).collect())
            .unwrap_or_default()
    }

    #[test]
    fn xcp_measures_in_virtual_time_and_survives_a_reset() {
        let elf = program("Buttons_Pot_CAN");
        let mut p = Panes::default();
        let mut s = start(&elf);
        p.open_xcp(&s.bus, &elf, None, (0x7E0, 0x7E1));
        until(&mut p, &s, "connect", connected);
        {
            let x = p.xcp.as_mut().unwrap();
            let c = &mut x.app.sessions[0];
            c.selected[0] = true;
            c.shared.lock().unwrap().history_s = 0.5;
            c.tx.send(Command::Start { selected: vec![0] }).unwrap();
        }
        until(&mut p, &s, "samples", |p| {
            times(p)
                .last()
                .zip(times(p).first())
                .is_some_and(|(b, a)| b - a > 0.4 && *b > 1.0)
        });
        let t = times(&p);
        assert!(t.windows(2).all(|w| w[0] < w[1]));
        // The history is a time, and the axis is that of the board.
        assert!(t[t.len() - 1] - t[0] < 0.7, "{t:?}");
        assert!((s.board.lock().unwrap().t as f64 / 1e9 - t[t.len() - 1]).abs() < 0.5);

        // Reset: it connects and measures again by itself.
        s.end();
        let s = start(&elf);
        p.xcp_restart(&s.bus, &elf, None);
        until(&mut p, &s, "samples after the reset", |p| {
            connected(p) && times(p).len() > 3
        });
        assert!(times(&p)[0] < 1.0 + t[0]);
        p.close_xcp();
    }
}
