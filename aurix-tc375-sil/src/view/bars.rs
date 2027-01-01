//! The bars above the board: menu, tools and inputs.

use super::View;
use super::capture::{Clip, Shot};
use crate::chip::{self, Input};
use crate::hostcan::{self, CanBind};

const RED: egui::Color32 = egui::Color32::from_rgb(220, 40, 40);

impl View {
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    self.select_button(ui);
                    if ui.button("Reload").clicked() {
                        ui.close();
                        self.load(self.elf.clone());
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Simulation", |ui| {
                    let running = self.session.ctrl.running();
                    if ui.add_enabled(!running, egui::Button::new("Run")).clicked() {
                        self.run();
                        ui.close();
                    }
                    if ui.add_enabled(running, egui::Button::new("Stop")).clicked() {
                        self.stop();
                        ui.close();
                    }
                    if ui
                        .add_enabled(!running, egui::Button::new("Step"))
                        .clicked()
                    {
                        self.step();
                        ui.close();
                    }
                    let a2ls = self.a2l_files();
                    if !a2ls.is_empty() {
                        ui.separator();
                        let label = format!("Launch XCP client ({} A2L)", a2ls.len());
                        if ui.button(label).on_hover_text(
                            a2ls.iter().map(|a| a.display().to_string()).collect::<Vec<_>>().join("\n"),
                        ).clicked() {
                            self.launch_xcp(&a2ls);
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Record", |ui| {
                    let rec = self.recording();
                    if ui
                        .add_enabled(rec.is_none(), egui::Button::new("Start recording"))
                        .on_hover_text("Sample the LEDs, BUTTON1 and POT at every 1 ms SYNC, and XCP calibrations")
                        .clicked()
                    {
                        self.start_recording();
                        ui.close();
                    }
                    if ui
                        .add_enabled(rec.is_some(), egui::Button::new("Stop and save…"))
                        .on_hover_text("Save as both .mf4 (MDF4) and .h5 (HDF5)")
                        .clicked()
                    {
                        ui.close();
                        self.save_recording_as();
                    }
                    if ui
                        .add_enabled(rec.is_some(), egui::Button::new("Discard"))
                        .clicked()
                    {
                        self.take_recording();
                        ui.close();
                    }
                });
                ui.menu_button("Settings", |ui| {
                    ui.label(format!("CAN bus on the host ({})", hostcan::KIND));
                    let before = self.can_bind.clone();
                    let mut bind = before.clone();
                    ui.radio_value(&mut bind, CanBind::Iface("vcan0".into()), "vcan0");
                    ui.radio_value(&mut bind, CanBind::Iface("can0".into()), "can0");
                    ui.horizontal(|ui| {
                        let custom = CanBind::Iface(self.can_custom.clone());
                        ui.radio_value(&mut bind, custom, "Other:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.can_custom).desired_width(80.0),
                        );
                    });
                    ui.radio_value(&mut bind, CanBind::Off, "Off (log only)");
                    match before.resolve() {
                        Ok(Some(i)) => ui.weak(format!("bound to {i}")),
                        Ok(None) => ui.weak("not bound"),
                        Err(e) => ui.weak("interface missing").on_hover_text(e),
                    };
                    if bind != before {
                        self.can_bind = bind;
                        ui.close();
                        // A stopped simulation takes the new bus when it is started.
                        if !self.session.ctrl.quitting() {
                            self.load(self.elf.clone());
                        }
                    }
                });
                ui.menu_button("View", |ui| {
                    self.pane_switches(ui);
                    ui.add_enabled(self.panes.xcp_open(), egui::Checkbox::new(&mut self.panes.xcp_out, "Undock XCP"));
                    ui.separator();
                    ui.add_enabled(self.show_board, egui::Checkbox::new(&mut self.show_plot, "Plot"));
                    ui.checkbox(&mut self.show_can, "CAN");
                    ui.add_enabled(
                        self.show_can,
                        egui::Checkbox::new(&mut self.can_popped, "Pop out CAN"),
                    );
                    ui.separator();
                    if ui.add_enabled(self.show_board, egui::Button::new("⟳ Rotate board")).clicked() {
                        self.rotation = (self.rotation + 1) % 4;
                    }
                });
            });
        });
    }

    /// Two rows. Top: running the simulation (run control, speed, time,
    /// start and stop). Bottom: getting data out (screenshot, video, recording) and
    /// the connections (GDB, CAN).
    pub(super) fn tool_bar(&mut self, ui: &mut egui::Ui, t: u64, speedup: f64) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("tools").show(ui, |ui| {
            let running = self.session.ctrl.running();
            let alive = !self.session.ctrl.quitting();
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!running, egui::Button::new("▶ Run")).clicked() {
                    self.run();
                }
                if ui.add_enabled(running, egui::Button::new("⏹ Stop")).clicked() {
                    self.stop();
                }
                if ui
                    .add_enabled(!running, egui::Button::new("⏭ Step"))
                    .on_hover_text("Run one 1 ms quantum")
                    .clicked()
                {
                    self.step();
                }
                ui.separator();
                ui.label("Speed");
                let sp = ui
                    .add_enabled(
                        !self.max,
                        egui::DragValue::new(&mut self.speed)
                            .range(0.01..=1000.0)
                            .speed(0.05)
                            .max_decimals(2)
                            .suffix("×"),
                    )
                    .on_hover_text("Multiple of real time: 2 runs twice as fast, 0.5 half as fast");
                let mx = ui
                    .checkbox(&mut self.max, "max")
                    .on_hover_text("Run as fast as the host allows");
                if sp.changed() || mx.changed() {
                    self.push_pace();
                }
                let actual = if running && alive {
                    format!("{speedup:>6.2}× actual")
                } else {
                    "     —× actual".into()
                };
                ui.monospace(actual).on_hover_text("Virtual time over wall time, last 0.5 s");
                ui.separator();
                ui.monospace(format!("t = {:>10.3} s", t as f64 / 1e9));
                ui.separator();
                if ui
                    .button("⟲ Reset")
                    .on_hover_text("Load the ELF again and start it. The RESET button on the board resets only the chip")
                    .clicked()
                {
                    self.load(self.elf.clone());
                }
                if alive {
                    if ui.button("⏏ Power off").on_hover_text("End the simulation").clicked() {
                        self.stop_sim();
                    }
                } else if ui.button("⏻ Power on").on_hover_text("Start the loaded ELF from reset").clicked() {
                    self.load(self.elf.clone());
                }
                let name = self
                    .elf
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(name).on_hover_text(self.elf.display().to_string());
            });
            ui.horizontal_wrapped(|ui| {
                self.select_button(ui);
                ui.separator();
                self.pane_switches(ui);
                ui.separator();
                if ui
                    .add_enabled(self.show_board, egui::Button::new("⟳ Rotate"))
                    .on_hover_text("Rotate the board 90° clockwise")
                    .clicked()
                {
                    self.rotation = (self.rotation + 1) % 4;
                }
                ui.separator();
                if ui
                    .button("📷 Screenshot")
                    .on_hover_text("Save the window as PNG in the working directory")
                    .clicked()
                {
                    let path = self.capture_name(t, "png");
                    self.shoot(&ctx, Shot::Manual(path));
                }
                let views = self.screens();
                let names = views.iter().map(|s| format!("_{}.png", s.suffix())).collect::<Vec<_>>().join(", ");
                if ui
                    .add_enabled(!views.is_empty() && self.tour.is_none(), egui::Button::new("📷 All views"))
                    .on_hover_text(format!("Show each open view in the whole window and save it in the working directory: {names}"))
                    .clicked()
                {
                    self.shoot_screens(t);
                }
                let recording_video = self.clips.iter().find_map(Clip::manual_seconds);
                match recording_video {
                    Some(secs) => {
                        if ui
                            .button(egui::RichText::new(format!("⏹ Video {secs:.1} s")).color(RED))
                            .clicked()
                            && let Some(i) = self.clips.iter().position(|c| c.manual_seconds().is_some()) {
                                self.finish_clip(i);
                            }
                    }
                    None => {
                        if ui
                            .add_enabled(alive, egui::Button::new("⏺ Video"))
                            .on_hover_text("Record the window as WebM (VP9) in the working directory")
                            .clicked()
                        {
                            let file = self.capture_name(t, "webm");
                            self.clips.push(Clip::manual(file, t, self.scaled));
                        }
                    }
                }
                ui.checkbox(&mut self.scaled, "scaled").on_hover_text(
                    "Take frames on virtual time, so the video plays at 1× whatever the run speed",
                );
                ui.separator();
                match self.recording() {
                    Some(n) => {
                        ui.colored_label(RED, format!("● REC {n}"));
                        if ui.button("Save…").on_hover_text("Stop and save as .mf4 and .h5").clicked() {
                            self.save_recording_as();
                        }
                    }
                    None => {
                        if ui
                            .button("● Record")
                            .on_hover_text("Sample the LEDs, BUTTON1 and POT at every 1 ms SYNC, and XCP calibrations")
                            .clicked()
                        {
                            self.start_recording();
                        }
                    }
                }
                ui.separator();
                let gdb_toggled = ui
                    .checkbox(&mut self.gdb, "GDB server")
                    .on_hover_text(format!("Restart with a GDB server: target remote 127.0.0.1:{}", self.gdb_port))
                    .changed();
                ui.add_enabled(!self.gdb, egui::DragValue::new(&mut self.gdb_port).range(1024..=65535));
                // The GDB server opens with the simulation, so a running one restarts.
                if gdb_toggled && alive {
                    self.load(self.elf.clone());
                }
                ui.separator();
                if !alive {
                    // The bus can be changed before the simulation starts.
                    self.can_picker(ui);
                } else {
                    let host = self.session.board.lock().expect("board lock").can_host.clone();
                    match host.unwrap_or_else(|| self.can_bind.resolve()) {
                        Ok(Some(i)) => ui.label(format!("CAN ⇄ {i}")).on_hover_text("Power off to change the CAN bus"),
                        Ok(None) => ui.weak("CAN not bound"),
                        Err(e) => ui
                            .colored_label(ui.visuals().warn_fg_color, "CAN not connected")
                            .on_hover_text(e),
                    };
                }
            });
        });
    }

    /// The toolbar's CAN bus editor, shown while the simulation is stopped.
    fn can_picker(&mut self, ui: &mut egui::Ui) {
        ui.label("CAN ⇄");
        let mut bind = self.can_bind.clone();
        let text = match &bind {
            CanBind::Off => "off".to_string(),
            CanBind::Iface(n) => n.clone(),
        };
        egui::ComboBox::from_id_salt("can_bind")
            .selected_text(text)
            .show_ui(ui, |ui| {
                for name in hostcan::ifaces() {
                    let iface = CanBind::Iface(name.clone());
                    ui.selectable_value(&mut bind, iface, name);
                }
                ui.selectable_value(&mut bind, CanBind::Off, "off (log only)");
            });
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut self.can_custom)
                    .hint_text("other, e.g. vcan1")
                    .desired_width(80.0),
            )
            .on_hover_text("Type an interface name and press Enter");
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let name = self.can_custom.trim();
            if !name.is_empty() {
                bind = CanBind::parse(name);
            }
        }
        self.can_bind = bind;
        if let Err(e) = self.can_bind.resolve() {
            ui.colored_label(ui.visuals().warn_fg_color, "missing")
                .on_hover_text(e);
        }
    }

    /// The potentiometer and the buttons of the board. The buttons are also on its picture.
    pub(super) fn input_bar(&mut self, ui: &mut egui::Ui) {
        let alive = !self.session.ctrl.quitting();
        egui::Panel::top("inputs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("POT");
                ui.add(egui::Slider::new(&mut self.pot, 0..=chip::POT_MAX).text("travel"));
                let volts = chip::microvolts(self.pot) as f64 / 1e6;
                ui.monospace(format!("{volts:.2} V"))
                    .on_hover_text("Voltage at AN0");
                ui.separator();
                ui.toggle_value(&mut self.latched, "BUTTON1")
                    .on_hover_text("Click to press and hold; click again to release");
                let reset = ui.add_enabled(alive, egui::Button::new("RESET"));
                let reset =
                    reset.on_hover_text("Hold the mouse to keep the chip in reset (/PORST)");
                // A click with the keyboard has no mouse that holds it.
                self.held[1] |= reset.is_pointer_button_down_on() || reset.clicked();
            });
        });
        if self.sent_pot != Some(self.pot) {
            self.session.ctrl.input(Input::Pot(self.pot));
            self.sent_pot = Some(self.pot);
        }
    }
}
