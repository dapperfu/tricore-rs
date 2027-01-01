//! The picture of the board, with its LEDs and buttons.

use super::View;
use egui::{Color32, Stroke, Vec2, vec2};

const PICTURE: &[u8] = include_bytes!("../../assets/board.png");
/// Its size in pixels. The places below are in these pixels.
const SIZE: Vec2 = vec2(1396.0, 725.0);

/// Quarter turns clockwise of the picture when the window opens: upright, with the potentiometer,
/// the LEDs, the buttons and USB at the top.
pub const START_ROTATION: u8 = 3;

const GREEN: Color32 = Color32::from_rgb(40, 255, 90);
const RED: Color32 = Color32::from_rgb(255, 60, 40);

struct Led {
    about: &'static str,
    at: Vec2,
    color: Color32,
}

/// LED1 to LED3 in the order of `chip::LEDS`, then the power LED.
const LEDS: [Led; 4] = [
    Led {
        about: "LED1, P00.5",
        at: vec2(1217.0, 47.0),
        color: GREEN,
    },
    Led {
        about: "LED2, P00.6",
        at: vec2(1183.0, 47.0),
        color: GREEN,
    },
    Led {
        about: "LED3, ESR0",
        at: vec2(1165.0, 670.0),
        color: RED,
    },
    Led {
        about: "LED4, +3.3 V",
        at: vec2(1110.5, 565.5),
        color: GREEN,
    },
];
/// Radius of a drawn LED. It is larger than the part, to be easy to see, and smaller than half
/// the way from LED1 to LED2.
const LED_RADIUS: f32 = 15.0;

/// BUTTON1 and RESET.
const BUTTONS: [(Vec2, &str); 2] = [
    (vec2(1298.5, 59.5), "BUTTON1, P00.7"),
    (vec2(1298.5, 144.5), "RESET, /PORST"),
];
const BUTTON_SIDE: f32 = 65.0;

const POT: Vec2 = vec2(1311.0, 369.0);
const POT_SIDE: f32 = 60.0;

pub fn texture(ctx: &egui::Context) -> egui::TextureHandle {
    let image = image::load_from_memory(PICTURE).expect("the picture is a PNG file");
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    // It is drawn smaller than it is.
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("board", color, options)
}

/// Where the picture is in the window.
#[derive(Clone, Copy)]
struct Place {
    rect: egui::Rect,
    /// Quarter turns clockwise.
    turns: u8,
}

impl Place {
    /// Size of the turned picture, in its pixels.
    fn turned(turns: u8) -> Vec2 {
        match turns % 2 {
            1 => vec2(SIZE.y, SIZE.x),
            _ => SIZE,
        }
    }

    /// A pixel of the picture to a point on the screen.
    fn at(&self, pixel: Vec2) -> egui::Pos2 {
        let (mut x, mut y) = (pixel.x / SIZE.x, pixel.y / SIZE.y);
        for _ in 0..self.turns {
            (x, y) = (1.0 - y, x);
        }
        self.rect.min + self.rect.size() * vec2(x, y)
    }

    fn scale(&self) -> f32 {
        self.rect.width() / Self::turned(self.turns).x
    }

    /// A square part of the board.
    fn square(&self, center: Vec2, side: f32) -> egui::Rect {
        egui::Rect::from_center_size(self.at(center), Vec2::splat(side * self.scale()))
    }
}

impl View {
    /// The picture of the board with its lights. Its buttons can be pressed.
    pub(super) fn board_view(&mut self, ui: &mut egui::Ui, lights: [f32; 3]) {
        let size = Place::turned(self.rotation);
        let room = ui.available_size() / size;
        let size = size * room.min_elem().max(0.0);
        // In the middle of a column that is wider than the board.
        let left = ((ui.available_width() - size.x) / 2.0).max(0.0);
        let (row, _) = ui.allocate_exact_size(vec2(left + size.x, size.y), egui::Sense::hover());
        let place = Place {
            rect: egui::Rect::from_min_size(row.min + vec2(left, 0.0), size),
            turns: self.rotation,
        };
        let mut mesh = egui::Mesh::with_texture(self.texture.id());
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: place.at(SIZE * vec2(x, y)),
                uv: egui::pos2(x, y),
                color: Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));

        let alive = !self.session.ctrl.quitting();
        let [one, two, three] = lights.map(|l| if alive { l } else { 0.0 });
        let power = if alive { 1.0 } else { 0.0 };
        for (led, level) in LEDS.iter().zip([one, two, three, power]) {
            paint_led(ui, &place, led, level);
        }
        let pot = ui.interact(
            place.square(POT, POT_SIDE),
            ui.scope_id().with("pot"),
            egui::Sense::hover(),
        );
        pot.on_hover_text("POT, AN0. Its slider is above the board");
        self.buttons(ui, &place);
    }

    /// Purpose: Press the buttons of the board with the mouse, for as long as it is held.
    /// Rationale: The input bar has both buttons too. `send_buttons` gives the board one state of
    /// both places.
    /// Requirements: None
    /// Plans: 23@plans/20270101_142045_aurix-tc375-sil-gui.md
    fn buttons(&mut self, ui: &mut egui::Ui, place: &Place) {
        for (i, (center, about)) in BUTTONS.iter().enumerate() {
            let area = place.square(*center, BUTTON_SIDE);
            let id = ui.scope_id().with(("button", i));
            let button = ui.interact(area, id, egui::Sense::click_and_drag());
            self.held[i] |= button.is_pointer_button_down_on();
            if self.held[i] || (i == 0 && self.latched) {
                let blue = Color32::from_rgba_unmultiplied(90, 190, 255, 120);
                ui.painter().rect_filled(area, 2.0, blue);
            } else if button.hovered() {
                let line = Stroke::new(1.5, Color32::WHITE);
                let inside = egui::StrokeKind::Inside;
                ui.painter().rect_stroke(area, 2.0, line, inside);
            }
            let hand = button.on_hover_cursor(egui::CursorIcon::PointingHand);
            hand.on_hover_text(format!("{about}. Hold the mouse to press"));
        }
    }
}

/// An LED as a disc that is as bright as `level`, 0 to 1.
fn paint_led(ui: &mut egui::Ui, place: &Place, led: &Led, level: f32) {
    let center = place.at(led.at);
    let radius = LED_RADIUS * place.scale();
    // The eye sees a tenth of the light as much more than a tenth.
    let seen = level.clamp(0.0, 1.0).sqrt();
    let tint = |alpha: f32| {
        let [r, g, b, _] = led.color.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, alpha as u8)
    };
    let painter = ui.painter();
    painter.circle_filled(center, radius * 1.7, tint(90.0 * seen));
    painter.circle_filled(center, radius, tint(40.0 + 215.0 * seen));
    painter.circle_stroke(center, radius, Stroke::new(1.0, Color32::WHITE));
    let area = egui::Rect::from_center_size(center, Vec2::splat(2.0 * radius));
    let id = ui.scope_id().with(led.about);
    let hover = ui.interact(area, id, egui::Sense::hover());
    hover.on_hover_text(format!("{}: lit {:.0} %", led.about, level * 100.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At the start, everything that the user handles is in the upper half, and the text of a
    /// turn leads to the same place.
    #[test]
    fn inputs_and_leds_are_at_the_top() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), Place::turned(3));
        let upright = Place { rect, turns: 3 };
        let parts = BUTTONS.iter().map(|b| b.0).chain([POT]);
        for part in parts.chain(LEDS.iter().map(|l| l.at)) {
            let at = upright.at(part);
            assert!(
                rect.contains(at) && at.y < rect.top() + SIZE.x * 0.25,
                "{at}"
            );
        }
        // BUTTON1 is in the upper left corner.
        let at = upright.at(BUTTONS[0].0);
        assert!((at - egui::pos2(10.0 + 59.5, 20.0 + 1396.0 - 1298.5)).length() < 0.1);
        let flat = Place {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE),
            turns: 0,
        };
        assert!((flat.at(POT) - POT.to_pos2()).length() < 0.1);
    }

    #[test]
    fn the_picture_has_the_size() {
        let image = image::load_from_memory(PICTURE).unwrap();
        assert_eq!(
            (image.width(), image.height()),
            (SIZE.x as u32, SIZE.y as u32)
        );
    }
}
