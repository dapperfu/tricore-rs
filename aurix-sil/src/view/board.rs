//! The picture of the board, with its LEDs and buttons.

use super::View;

impl View {
    /// Purpose: Show the board, and press its buttons with the mouse, for as long as it is held.
    /// Rationale: The input bar has both buttons too. `send_buttons` gives the board one state of
    /// both places.
    /// Requirements: None
    /// Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md
    pub(super) fn board_view(
        &mut self,
        ui: &mut egui::Ui,
        ([one, two, three], header): ([f32; 3], [f32; 6]),
    ) {
        let (lights, header) = match self.session.ctrl.quitting() {
            true => ([0.0; 4], [0.0; 6]),
            false => ([one, two, three, 1.0], header),
        };
        let (held, latched) = (&mut self.held, self.latched);
        self.picture.show(ui, lights, header, |i, button| {
            held[i] |= button.is_pointer_button_down_on();
            held[i] || (i == 0 && latched)
        });
    }
}
