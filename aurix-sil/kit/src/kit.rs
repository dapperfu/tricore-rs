//! What differs from one kit to the other.

use egui::{Vec2, vec2};

/// Purpose: Describe a board to the window and the web page.
/// Rationale: The simulator has the electrical side in its board definition. Only the picture and
/// the places on it are missing there.
/// Assumptions: All kits have LED1 to LED4, BUTTON1, RESET and POT, as [`crate::chip`] names them.
/// Requirements: None
/// Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md
#[derive(Debug)]
pub struct Kit {
    /// The device, as links and lists name the kit.
    pub id: &'static str,
    /// Name of the kit for people.
    pub title: &'static str,
    /// Name of the board in tricore-rs.
    pub board: &'static str,
    /// A PNG file.
    pub(crate) picture: &'static [u8],
    /// Its size in pixels. The places below are in these pixels.
    pub(crate) size: Vec2,
    /// Quarter turns clockwise of the picture at the start: upright, with the potentiometer, the
    /// LEDs, the buttons and USB at the top.
    pub start_rotation: u8,
    /// LED1 to LED3 in the order of `chip::LEDS`, then the power LED.
    pub(crate) leds: [Vec2; 4],
    /// The even pins X2.28 to X2.38, in the order of `chip::HEADER_LEDS`. They are in the inner row,
    /// which ends with X2.40.
    pub(crate) header: [Vec2; 6],
    /// BUTTON1 and RESET.
    pub(crate) buttons: [Vec2; 2],
    pub(crate) button_side: f32,
    pub(crate) pot: Vec2,
    pub(crate) pot_side: f32,
}

/// Every kit, in the order of the lists. The first one is the default.
pub const KITS: [&Kit; 2] = [&TC375, &TC334];

pub static TC375: Kit = Kit {
    id: "TC375",
    title: "AURIX TC375 Lite Kit",
    board: "KIT_A2G_TC375_LITE",
    picture: include_bytes!("../assets/tc375.png"),
    size: vec2(1396.0, 725.0),
    start_rotation: 3,
    leds: [
        vec2(1217.0, 47.0),
        vec2(1183.0, 47.0),
        vec2(1165.0, 670.0),
        vec2(1110.5, 565.5),
    ],
    header: [
        vec2(799.4, 73.6),
        vec2(773.5, 73.6),
        vec2(747.6, 73.6),
        vec2(721.6, 73.6),
        vec2(695.7, 73.6),
        vec2(669.7, 73.6),
    ],
    buttons: [vec2(1298.5, 59.5), vec2(1298.5, 144.5)],
    button_side: 65.0,
    pot: vec2(1311.0, 369.0),
    pot_side: 60.0,
};

/// Requirements: None
/// Plans: 38@plans/20270101_180222_tc334-lite-kit-sil.md
pub static TC334: Kit = Kit {
    id: "TC334",
    title: "AURIX TC334 Lite Kit",
    board: "KIT_A2G_TC334_LITE",
    picture: include_bytes!("../assets/tc334.png"),
    size: vec2(752.0, 1509.0),
    start_rotation: 2,
    leds: [
        vec2(724.0, 1329.0),
        vec2(724.0, 1290.0),
        vec2(29.0, 1271.0),
        vec2(145.0, 1210.0),
    ],
    header: [
        vec2(694.0, 863.9),
        vec2(694.0, 835.0),
        vec2(694.0, 806.1),
        vec2(694.0, 777.2),
        vec2(694.0, 748.4),
        vec2(694.0, 719.5),
    ],
    buttons: [vec2(709.5, 1418.0), vec2(616.0, 1418.0)],
    button_side: 70.0,
    pot: vec2(366.0, 1435.0),
    pot_side: 60.0,
};

impl PartialEq for Kit {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Kit {}

impl Kit {
    /// A kit by its `id`. Upper and lower case are the same.
    pub fn by_id(id: &str) -> Option<&'static Kit> {
        KITS.into_iter().find(|k| k.id.eq_ignore_ascii_case(id))
    }

    /// The board definition of the simulator.
    pub fn definition(&self) -> &'static sim_definition::Board {
        sim_definition::board(self.board).expect("tricore-rs has the board")
    }
}
