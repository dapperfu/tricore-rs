//! The CAN view: every frame, or the latest values by the DBC.

use super::{View, dialog};
use crate::dbc;
use std::time::Duration;

/// The two sides of the CAN view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanView {
    /// Every frame, in `candump -ta` form.
    Frames,
    /// The latest values, by the DBC.
    Messages,
}

impl View {
    /// The floating CAN window, when it is popped out.
    pub(super) fn can_window(&mut self, ctx: &egui::Context) {
        if !self.show_can || !self.can_popped {
            return;
        }
        let mut open = true;
        egui::Window::new("CAN")
            .open(&mut open)
            .default_size([560.0, 320.0])
            .show(ctx, |ui| self.can_contents(ui));
        self.show_can = open;
    }

    /// The toolbar of the CAN view, and below it the frames or the messages.
    pub(super) fn can_contents(&mut self, ui: &mut egui::Ui) {
        let (mut load_dbc, mut unload_dbc) = (false, false);
        let mut board = self.session.board.lock().expect("board lock");
        ui.horizontal_wrapped(|ui| {
            if !self.can_popped {
                ui.strong("CAN");
            }
            ui.selectable_value(&mut self.can_view, CanView::Frames, "Frames")
                .on_hover_text("Every frame, as candump shows it");
            ui.selectable_value(&mut self.can_view, CanView::Messages, "Messages")
                .on_hover_text("The latest values, by the DBC file");
            ui.separator();
            ui.label(format!("{} frames", board.can.len()));
            if ui.button("Clear").clicked() {
                board.can.clear();
            }
            let label = if self.can_popped { "Dock" } else { "Pop out" };
            if ui.button(label).clicked() {
                self.can_popped = !self.can_popped;
            }
            if !self.can_popped
                && ui
                    .button("✕")
                    .on_hover_text("Close (reopen from View)")
                    .clicked()
            {
                self.show_can = false;
            }
            ui.separator();
            load_dbc = ui.button("Load DBC…").clicked();
            if let Some(d) = &self.decoder {
                ui.weak(&d.name);
                unload_dbc = ui
                    .small_button("✕")
                    .on_hover_text("Unload the DBC")
                    .clicked();
                if self.can_view == CanView::Messages {
                    ui.checkbox(&mut self.can_diff, "diff")
                        .on_hover_text("Highlight a changed value in amber for 1 s");
                }
            }
        });
        if unload_dbc {
            drop(board);
            self.unload_dbc();
            return;
        }
        if load_dbc {
            // The simulation needs the board while the dialog is open.
            drop(board);
            let picked = dialog("Load DBC", self.elf.parent())
                .add_filter("CAN database", &["dbc", "DBC"])
                .pick_file();
            if let Some(p) = picked {
                self.notice = None;
                self.load_dbc(&[p]);
            }
            return;
        }
        ui.separator();
        if self.can_view == CanView::Messages {
            drop(board);
            match &self.decoder {
                Some(d) => signal_table(ui, d, self.can_diff),
                None => {
                    ui.label("Load the .dbc file of this program to see its messages here.");
                }
            }
            return;
        }
        let row = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::both()
            .id_salt("can")
            .min_scrolled_height(0.0)
            .stick_to_bottom(true)
            .auto_shrink(false)
            .show_rows(ui, row, board.can.len(), |ui, range| {
                for line in &board.can[range] {
                    ui.monospace(line);
                }
            });
    }
}

/// Message, signal, rate and value for every signal in the DBC, one row each,
/// updated in place.
fn signal_table(ui: &mut egui::Ui, d: &dbc::Decoder, diff: bool) {
    use egui_extras::{Column, TableBuilder};
    let amber = egui::Color32::from_rgb(255, 176, 0);
    let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
    let rows: Vec<(&dbc::Message, &dbc::Signal)> = d
        .dbc
        .messages
        .values()
        .flat_map(|m| m.signals.iter().map(move |s| (m, s)))
        .collect();
    // Long names end in an ellipsis, so that the values stay in sight.
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    let width = ui.available_width();
    // A narrow view has no room for the rate; it is in the tooltip.
    let wide = width >= 340.0;
    let part = |p: f32| Column::initial(width * p).at_least(40.0).clip(true);
    let mut table = TableBuilder::new(ui)
        // Another width, other columns.
        .id_salt(("can-signals", (width / 50.0) as u32))
        .striped(true)
        .resizable(true)
        .auto_shrink(false)
        // By default it is at least 200 high and pushes the toolbar out of a low view.
        .min_scrolled_height(0.0)
        .column(part(0.32))
        .column(part(0.28));
    if wide {
        table = table.column(part(0.16));
    }
    table
        .column(Column::remainder().at_least(40.0).clip(true))
        .header(row_h, |mut h| {
            for t in ["Message", "Signal", "Rate", "Value"] {
                if wide || t != "Rate" {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            }
        })
        .body(|body| {
            body.rows(row_h, rows.len(), |mut row| {
                let (m, s) = rows[row.index()];
                let st = d.state.get(&m.id);
                let id = m.id & !dbc::EXT_FLAG;
                let rate = st
                    .and_then(|st| st.rate())
                    .map_or("—".into(), |r| format!("{r:.1} Hz"));
                row.col(|ui| {
                    ui.monospace(format!("{id:03X} {}", m.name))
                        .on_hover_text(&rate);
                });
                row.col(|ui| {
                    ui.monospace(&s.name);
                });
                if wide {
                    row.col(|ui| {
                        ui.monospace(&rate);
                    });
                }
                row.col(|ui| match st.and_then(|st| st.last.get(&s.name)) {
                    Some((v, changed)) => {
                        let mut text = egui::RichText::new(v).monospace();
                        if diff && changed.elapsed() < Duration::from_secs(1) {
                            text = text.background_color(amber).color(egui::Color32::BLACK);
                        }
                        ui.label(text);
                    }
                    None => {
                        ui.weak("—");
                    }
                });
            });
        });
}
