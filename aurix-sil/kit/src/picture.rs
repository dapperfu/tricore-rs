//! The picture of a board, with its LEDs and buttons.

use crate::{Kit, chip};
use egui::{Color32, Response, Stroke, Vec2, vec2};

const GREEN: Color32 = Color32::from_rgb(40, 255, 90);
const RED: Color32 = Color32::from_rgb(255, 60, 40);

/// What the LEDs, the buttons and the potentiometer are. It is the same on every kit, which a test
/// compares with the board definitions.
const LEDS: [(&str, Color32); 4] = [
    ("LED1, P00.5", GREEN),
    ("LED2, P00.6", GREEN),
    ("LED3, ESR0", RED),
    ("LED4, +3.3 V", GREEN),
];
/// The LEDs at X2, with the colors of those at J1 in `devkit-mpc5744p-sil` and one more.
const HEADER_LEDS: [(&str, Color32); chip::HEADER_LEDS.len()] = [
    ("LED at X2.28, P33.0", Color32::from_rgb(40, 90, 230)),
    ("LED at X2.30, P33.2", Color32::from_rgb(30, 200, 50)),
    ("LED at X2.32, P33.4", Color32::from_rgb(240, 210, 0)),
    ("LED at X2.34, P33.6", Color32::from_rgb(255, 140, 0)),
    ("LED at X2.36, P33.8", Color32::from_rgb(220, 30, 30)),
    ("LED at X2.38, P33.10", Color32::from_rgb(200, 60, 230)),
];
const BUTTONS: [&str; chip::BUTTONS.len()] = ["BUTTON1, P00.7", "RESET, /PORST"];
const POT: &str = "POT, AN0";

/// Radius of a drawn LED. It is larger than the part, to be easy to see, and smaller than half
/// the way from LED1 to LED2.
const LED_RADIUS: f32 = 15.0;
/// The same for an LED at X2. It is smaller than half the way to the next pin of the row.
const HEADER_RADIUS: f32 = 11.0;

/// Where the picture is in the window.
#[derive(Clone, Copy)]
struct Place {
    rect: egui::Rect,
    size: Vec2,
    /// Quarter turns clockwise.
    turns: u8,
}

impl Place {
    /// A pixel of the picture to a point on the screen.
    fn at(&self, pixel: Vec2) -> egui::Pos2 {
        let (mut x, mut y) = (pixel.x / self.size.x, pixel.y / self.size.y);
        for _ in 0..self.turns {
            (x, y) = (1.0 - y, x);
        }
        self.rect.min + self.rect.size() * vec2(x, y)
    }

    fn scale(&self) -> f32 {
        self.rect.width() / turned(self.size, self.turns).x
    }

    /// A square part of the board.
    fn square(&self, center: Vec2, side: f32) -> egui::Rect {
        egui::Rect::from_center_size(self.at(center), Vec2::splat(side * self.scale()))
    }
}

/// Size of the turned picture, in its pixels.
fn turned(size: Vec2, turns: u8) -> Vec2 {
    match turns % 2 {
        1 => vec2(size.y, size.x),
        _ => size,
    }
}

/// The picture of a kit, ready to be drawn.
pub struct Picture {
    kit: &'static Kit,
    texture: egui::TextureHandle,
    /// Quarter turns clockwise, 0..4.
    turns: u8,
}

impl Picture {
    pub fn new(ctx: &egui::Context, kit: &'static Kit) -> Self {
        let image = image::load_from_memory(kit.picture).expect("the picture is a PNG file");
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        // It is drawn smaller than it is.
        let mipmap = Some(egui::TextureFilter::Linear);
        let options = egui::TextureOptions::LINEAR.with_mipmap_mode(mipmap);
        Self {
            kit,
            texture: ctx.load_texture(kit.id, color, options),
            turns: kit.start_rotation,
        }
    }

    pub fn texture(&self) -> egui::TextureId {
        self.texture.id()
    }

    /// Turns the board by 90 degrees clockwise.
    pub fn rotate(&mut self) {
        self.turns = (self.turns + 1) % 4;
    }

    /// Purpose: Draw the board with its LEDs, each as bright as its part of `lights`, 0 to 1, with
    /// those at X2 in the same way from `header`, and let the mouse press its buttons.
    /// Rationale: The window and the web page keep the state of the buttons in different ways. So
    /// `pressed` gets the number of a button of `chip::BUTTONS` with what the mouse does there, and
    /// returns whether the button is down.
    /// Requirements: None
    /// Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md
    /// Plans: 38@plans/20270101_183709_blink6-header-leds-xcp.md
    pub fn show(
        &self,
        ui: &mut egui::Ui,
        lights: [f32; 4],
        header: [f32; 6],
        mut pressed: impl FnMut(usize, &Response) -> bool,
    ) {
        let kit = self.kit;
        let size = turned(kit.size, self.turns);
        let room = ui.available_size() / size;
        let size = size * room.min_elem().max(0.0);
        // In the middle of a column that is wider than the board.
        let left = ((ui.available_width() - size.x) / 2.0).max(0.0);
        let (row, _) = ui.allocate_exact_size(vec2(left + size.x, size.y), egui::Sense::hover());
        let place = Place {
            rect: egui::Rect::from_min_size(row.min + vec2(left, 0.0), size),
            size: kit.size,
            turns: self.turns,
        };
        let mut mesh = egui::Mesh::with_texture(self.texture.id());
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: place.at(kit.size * vec2(x, y)),
                uv: egui::pos2(x, y),
                color: Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));

        for ((led, center), level) in LEDS.into_iter().zip(kit.leds).zip(lights) {
            paint_led(ui, &place, led, center, LED_RADIUS, level);
        }
        for ((led, center), level) in HEADER_LEDS.into_iter().zip(kit.header).zip(header) {
            paint_led(ui, &place, led, center, HEADER_RADIUS, level);
        }
        let pot = place.square(kit.pot, kit.pot_side);
        ui.interact(pot, ui.scope_id().with("pot"), egui::Sense::hover())
            .on_hover_text(format!("{POT}. Its slider is above the board"));

        for (i, (center, about)) in kit.buttons.into_iter().zip(BUTTONS).enumerate() {
            let area = place.square(center, kit.button_side);
            let id = ui.scope_id().with(("button", i));
            let button = ui.interact(area, id, egui::Sense::click_and_drag());
            if pressed(i, &button) {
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
fn paint_led(
    ui: &mut egui::Ui,
    place: &Place,
    (about, color): (&str, Color32),
    center: Vec2,
    radius: f32,
    level: f32,
) {
    let center = place.at(center);
    let radius = radius * place.scale();
    // The eye sees a tenth of the light as much more than a tenth.
    let seen = level.clamp(0.0, 1.0).sqrt();
    let tint = |alpha: f32| {
        let [r, g, b, _] = color.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, alpha as u8)
    };
    let painter = ui.painter();
    painter.circle_filled(center, radius * 1.7, tint(90.0 * seen));
    painter.circle_filled(center, radius, tint(40.0 + 215.0 * seen));
    painter.circle_stroke(center, radius, Stroke::new(1.0, Color32::WHITE));
    let area = egui::Rect::from_center_size(center, Vec2::splat(2.0 * radius));
    let hover = ui.interact(area, ui.scope_id().with(about), egui::Sense::hover());
    hover.on_hover_text(format!("{about}: lit {:.0} %", level * 100.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KITS;

    fn upright(kit: &Kit) -> Place {
        let size = turned(kit.size, kit.start_rotation);
        Place {
            rect: egui::Rect::from_min_size(egui::pos2(10.0, 20.0), size),
            size: kit.size,
            turns: kit.start_rotation,
        }
    }

    /// At the start, everything that the user handles is at the top, with BUTTON1 in the upper left
    /// corner, and no two LEDs overlap.
    #[test]
    fn inputs_and_leds_are_at_the_top() {
        for kit in KITS {
            let place = upright(kit);
            let rect = place.rect;
            assert!(rect.height() > rect.width(), "{}", kit.id);
            for part in kit.buttons.into_iter().chain([kit.pot]).chain(kit.leds) {
                let at = place.at(part);
                let top = rect.top() + rect.height() * 0.25;
                assert!(rect.contains(at) && at.y < top, "{} {at}", kit.id);
            }
            let corner = place.at(kit.buttons[0]) - rect.min;
            assert!(corner.max_elem() < 100.0, "{} {corner}", kit.id);
            for (i, a) in kit.leds.iter().enumerate() {
                let near = |b: &Vec2| (*a - *b).length() < 2.0 * LED_RADIUS;
                assert!(!kit.leds[..i].iter().any(near), "{} LED{}", kit.id, i + 1);
            }
            let flat = Place {
                rect: egui::Rect::from_min_size(egui::Pos2::ZERO, kit.size),
                turns: 0,
                ..place
            };
            assert!((flat.at(kit.pot) - kit.pot.to_pos2()).length() < 0.1);
        }
    }

    /// The LEDs at X2 are in one row with one distance, and none covers the next one.
    #[test]
    fn the_leds_at_x2_are_in_a_row() {
        for kit in KITS {
            let step = (kit.header[5] - kit.header[0]) / 5.0;
            assert!(step.length() > 2.0 * HEADER_RADIUS, "{}", kit.id);
            for (i, at) in kit.header.into_iter().enumerate() {
                let off = at - kit.header[0] - step * i as f32;
                assert!(off.length() < 0.2, "{} {i}", kit.id);
            }
        }
    }

    #[test]
    fn the_picture_has_the_size() {
        for kit in KITS {
            let image = image::load_from_memory(kit.picture).unwrap();
            let size = vec2(image.width() as f32, image.height() as f32);
            assert_eq!(size, kit.size, "{}", kit.id);
        }
    }

    /// The texts on the picture say the same as the board definition.
    #[test]
    fn the_parts_are_those_of_the_board() {
        for kit in KITS {
            let board = kit.definition();
            let leds = board.led.iter().map(|l| format!("{}, {}", l.name, l.pad));
            let here = LEDS.iter().map(|l| l.0).take(chip::LEDS.len());
            assert!(leds.eq(here), "{}", kit.id);
            let buttons = board
                .button
                .iter()
                .map(|b| format!("{}, {}", b.name, b.pad));
            let here = BUTTONS.map(|b| b.replace('/', ""));
            assert!(buttons.eq(here), "{}", kit.id);
            let pots = board.potentiometer.iter();
            let pots = pots.map(|p| format!("{}, {}", p.name, p.pad));
            assert!(pots.eq([POT]), "{}", kit.id);

            let x2 = board.connector.iter().find(|c| c.name == "X2").unwrap();
            for (i, (text, _)) in HEADER_LEDS.into_iter().enumerate() {
                let number = 28 + 2 * i;
                let pad = chip::HEADER_LEDS[i];
                assert_eq!(text, format!("LED at X2.{number}, {pad}"));
                let nets = &x2.pin[number - 1].net;
                assert!(nets.iter().any(|n| n.to_string() == pad), "{}", kit.id);
            }
        }
    }
}
