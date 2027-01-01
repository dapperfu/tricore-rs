//! Everything on a board that carries a signal: LEDs, buttons, the potentiometer, the parts with
//! their own pins, and each pin of each connector.
//!
//! Purpose: List all IO of a kit, with what the chip can do there, and what it does now.
//! Rationale: The list comes from the board and device definitions of tricore-rs, which the
//! simulation uses too. So the window, the web page and `docs/io.md` of a kit cannot differ.
//! Requirements: None
//! Plans: 39@plans/20270101_180222_tc334-lite-kit-sil.md

use crate::Kit;
use egui::{Color32, RichText};
use sim_board::{Board, Level, PadMode};
use sim_definition::{Component, Device, Net, Pad};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// LEDs that no pad of the AURIX drives, so that the board definition leaves them out.
const OTHER_LEDS: [(&str, &str, &str); 3] = [
    ("LED4", "3V3", "on with the supply of 3.3 V"),
    ("LED5", "NC", "of the on-board debugger"),
    ("LED6", "NC", "of the on-board debugger"),
];

/// Modules whose signals are on most pads. They would hide the rest of a list.
const EVERYWHERE: [&str; 2] = ["GTM", "CCU6"];

/// One signal of a part, or one pin of a connector.
#[derive(Clone, Debug)]
pub struct Line {
    pub part: String,
    /// Pads and other nets that it is joined to.
    pub nets: Vec<String>,
    /// The first pad in `nets`, as the device names it.
    pub pad: Option<String>,
    /// Pin of the package.
    pub pin: Option<String>,
    pub about: String,
    /// What the chip can connect to the pad.
    pub functions: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub about: String,
    pub lines: Vec<Line>,
}

/// What a pad does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub mode: String,
    pub level: Level,
}

/// The state of each pad in the list.
pub type States = BTreeMap<String, State>;

pub struct Io {
    pub groups: Vec<Group>,
    /// What a line must contain to be shown.
    filter: String,
}

/// Makes lines for one board.
struct Lines {
    device: &'static Device,
    package: Option<&'static sim_definition::Package>,
    board: &'static sim_definition::Board,
}

impl Lines {
    fn line(&self, part: String, nets: &[Net], about: String) -> Line {
        let pads = nets.iter().filter_map(|net| match net {
            Net::Pad(name) => self.device.pad(name),
            Net::Other(_) => None,
        });
        let pad = pads.into_iter().next();
        let strap = pad.and_then(|p| self.board.straps.get(&p.name));
        let strap = strap.map(|level| format!("pulled {level:?} on the board").to_lowercase());
        let about = [Some(about).filter(|a| !a.is_empty()), strap];
        // Reset pins are no pads in the device file, but the simulator has their state.
        let reset = nets.iter().find_map(|net| match net {
            Net::Other(name) if name == "RESET" => Some("PORST".to_owned()),
            Net::Other(name) if ["PORST", "ESR0", "ESR1"].contains(&name.as_str()) => {
                Some(name.clone())
            }
            _ => None,
        });
        let pin = pad.and_then(|p| self.package?.pin_of(&p.name));
        Line {
            part,
            nets: nets.iter().map(ToString::to_string).collect(),
            pad: pad.map(|p| p.name.clone()).or(reset),
            pin: pin.map(str::to_owned),
            about: about.into_iter().flatten().collect::<Vec<_>>().join("; "),
            functions: pad.map(functions).unwrap_or_default(),
        }
    }

    fn component(&self, c: &Component) -> Group {
        let pins = c.signals.iter().map(|p| (p, c.module.clone()));
        let pins = pins.chain(c.control.iter().map(|p| (p, None)));
        let line = |((signal, pad), module): ((&String, &String), Option<String>)| {
            let about = module.map_or("driven or read by software".into(), |m| {
                format!("signal {signal} of {m}")
            });
            let net = Net::try_from(pad.clone()).expect("the board is validated");
            self.line(format!("{}.{signal}", c.name), &[net], about)
        };
        let address = c.address.map(|a| format!("I2C address 0x{a:02X}"));
        let fitted = (!c.fitted).then(|| "Not fitted".to_owned());
        let about = [fitted, c.part.clone(), address, c.note.clone()];
        Group {
            name: format!("{} ({})", c.name, c.kind),
            about: about.into_iter().flatten().collect::<Vec<_>>().join(". "),
            lines: pins.map(line).collect(),
        }
    }
}

/// `ASCLIN0.TX out`, and so on. Each signal is named once, also if several channels of a timer or
/// a selection lead to it.
fn functions(pad: &Pad) -> Vec<String> {
    let outputs = pad.out.iter().map(|o| (&o.signal, " out"));
    let inputs = pad.inputs.iter().map(|s| (s, " in"));
    let analog = pad.analog.iter().map(|s| (s, ""));
    let all = analog.chain(outputs).chain(inputs);
    let mut seen = BTreeSet::new();
    let text = all.map(|(signal, way)| format!("{signal}{way}"));
    text.filter(|t| seen.insert(t.clone())).collect()
}

/// Whether a list shows it, and not only the details of a pad.
fn is_special(function: &str) -> bool {
    !EVERYWHERE.iter().any(|m| function.starts_with(m))
}

impl Io {
    pub fn new(kit: &Kit) -> Self {
        let board = kit.definition();
        let device = sim_definition::device(&board.device).expect("tricore-rs has the device");
        let lines = Lines {
            device,
            package: device.package(&board.package),
            board,
        };
        let one = |name: &str, net: &Net, about: String| {
            lines.line(name.to_owned(), std::slice::from_ref(net), about)
        };
        let leds = board.led.iter().map(|l| {
            let active = l.active.map(|a| format!("on while {a:?}").to_lowercase());
            let about = [l.color.clone(), active].into_iter().flatten();
            one(&l.name, &l.pad, about.collect::<Vec<_>>().join(", "))
        });
        let others = OTHER_LEDS.iter().map(|(name, net, about)| {
            let net = Net::try_from((*net).to_owned()).expect("a net of a board");
            one(name, &net, (*about).to_owned())
        });
        let buttons = board.button.iter().map(|b| {
            let active = format!("{:?} while pressed", b.active).to_lowercase();
            one(&b.name, &b.pad, active)
        });
        let pots = board.potentiometer.iter().map(|p| {
            let ohms = p.ohms.map(|o| format!("{o} ohm, "));
            let about = format!("{}from 0 V to the reference", ohms.unwrap_or_default());
            one(&p.name, &p.pad, about)
        });
        let group = |name: &str, lines: Vec<Line>| Group {
            name: name.to_owned(),
            about: String::new(),
            lines,
        };
        let mut groups = vec![
            group("LEDs", leds.chain(others).collect()),
            group("Buttons and potentiometer", buttons.chain(pots).collect()),
        ];
        groups.extend(board.component.iter().map(|c| lines.component(c)));
        groups.extend(board.connector.iter().map(|c| {
            Group {
                name: format!("Connector {}", c.name),
                about: c.note.clone().unwrap_or_default(),
                lines: (c.pin.iter())
                    .map(|p| {
                        let part = format!("{}.{}", c.name, p.number);
                        lines.line(part, &p.net, p.label.clone().unwrap_or_default())
                    })
                    .collect(),
            }
        }));
        Self {
            groups,
            filter: String::new(),
        }
    }

    /// Every pad in the list, once.
    pub fn pads(&self) -> BTreeSet<&str> {
        let lines = self.groups.iter().flat_map(|g| &g.lines);
        lines.filter_map(|l| l.pad.as_deref()).collect()
    }

    /// What these pads do now on `board`.
    pub fn states(&self, board: &Board) -> States {
        let state = |pad: &str| {
            let row = board.pad_row(pad)?;
            let mut mode = match row.function.as_str() {
                "" => row.mode.text().to_owned(),
                function if row.mode == PadMode::Analog => format!("analog {function}"),
                function => format!("{}, {function}", row.mode.text()),
            };
            if let Some(up) = row.pull {
                mode += if up { ", pull-up" } else { ", pull-down" };
            }
            let level = row.net;
            Some((pad.to_owned(), State { mode, level }))
        };
        self.pads().into_iter().filter_map(state).collect()
    }

    /// The list as a page for people.
    pub fn markdown(&self, kit: &Kit) -> String {
        let board = kit.definition();
        let variant = board.variant.as_deref().unwrap_or(&board.device);
        let mut text = format!(
            "# IO of the {}\n\nAll {} pads that the `{}` uses or leads to a connector. The chip is a \
             {variant} in {}.\n\nThis file is made from the \
             [board definition](../../definitions/boards/{}.toml) by `make io-lists` in the root \
             folder. **IO** in the window shows the same list with the state of each pad.\n\n\
             The last column has the signals of the chip at the pad. Those of {} are left out: they \
             are at most pads.\n",
            kit.title,
            self.pads().len(),
            kit.board,
            board.package,
            kit.board.to_lowercase().replace('_', "-"),
            EVERYWHERE.join(" and "),
        );
        for group in &self.groups {
            let _ = write!(text, "\n## {}\n\n", group.name);
            if !group.about.is_empty() {
                let end = if group.about.ends_with('.') { "" } else { "." };
                let _ = write!(text, "{}{end}\n\n", group.about);
            }
            text += "| Part | Net | Pin | About | Signals |\n|---|---|---|---|---|\n";
            for l in &group.lines {
                let special = l.functions.iter().filter(|f| is_special(f));
                let special: Vec<&str> = special.map(String::as_str).collect();
                let cells = [
                    &l.part,
                    &l.nets.join(", "),
                    l.pin.as_deref().unwrap_or_default(),
                    &l.about,
                    &special.join(", "),
                ];
                let _ = writeln!(text, "| {} |", cells.join(" | ").replace("  ", " "));
            }
        }
        text
    }

    /// Purpose: Show the list in a window of its own, with the state of each pad.
    /// Rationale: Nothing can be changed here: the inputs are above the board.
    /// Requirements: None
    /// Plans: 39@plans/20270101_180222_tc334-lite-kit-sil.md
    pub fn window(&mut self, ctx: &egui::Context, kit: &Kit, open: &mut bool, states: &States) {
        let room = ctx.content_rect().size();
        egui::Window::new(format!("IO of the {}", kit.title))
            .id(egui::Id::unique("io"))
            .open(open)
            .default_pos([40.0_f32.min(room.x / 20.0), 110.0])
            .default_size([760.0_f32.min(room.x - 40.0), 560.0_f32.min(room.y - 180.0)])
            .show(ctx, |ui| self.contents(ui, states));
    }

    fn contents(&mut self, ui: &mut egui::Ui, states: &States) {
        ui.horizontal(|ui| {
            ui.label("Find");
            ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(160.0))
                .on_hover_text("A part, pad or signal, such as X2, P00.5 or ASCLIN1");
            if ui.button("Clear").clicked() {
                self.filter.clear();
            }
        });
        ui.separator();
        let wanted = self.filter.trim().to_lowercase();
        let matches = |group: &Group, l: &Line| {
            let texts = [&group.name, &l.part, &l.about].into_iter();
            let mut texts = texts.chain(&l.nets).chain(&l.functions);
            texts.any(|t| t.to_lowercase().contains(&wanted))
        };
        let area = egui::ScrollArea::both().auto_shrink(false);
        area.show(ui, |ui| {
            for group in &self.groups {
                let lines = group.lines.iter().filter(|l| matches(group, l));
                let lines: Vec<&Line> = lines.collect();
                if lines.is_empty() {
                    continue;
                }
                let title = RichText::new(&group.name).strong();
                let header = egui::CollapsingHeader::new(title).id_salt(&group.name);
                header.default_open(true).show(ui, |ui| {
                    if !group.about.is_empty() {
                        ui.weak(&group.about);
                    }
                    table(ui, &group.name, &lines, states);
                });
            }
        });
    }
}

fn table(ui: &mut egui::Ui, id: &str, lines: &[&Line], states: &States) {
    let grid = egui::Grid::new(id).num_columns(6).striped(true);
    grid.spacing([18.0, 2.0]).show(ui, |ui| {
        for title in ["Part", "Net", "Pin", "Level", "State", "About"] {
            ui.weak(title);
        }
        ui.end_row();
        for l in lines {
            ui.monospace(&l.part);
            let net = ui.monospace(l.nets.join(", "));
            if !l.functions.is_empty() {
                net.on_hover_ui(|ui| {
                    ui.strong("Signals of the chip at this pad");
                    ui.label(l.functions.join(", "));
                });
            }
            ui.monospace(l.pin.as_deref().unwrap_or_default());
            match l.pad.as_ref().and_then(|pad| states.get(pad)) {
                Some(state) => {
                    let text = RichText::new(state.level.to_string()).monospace();
                    ui.label(match color(state.level) {
                        Some(color) => text.color(color),
                        None => text,
                    });
                    ui.label(&state.mode);
                }
                None => {
                    ui.label("");
                    ui.label("");
                }
            }
            ui.label(&l.about);
            ui.end_row();
        }
    });
}

fn color(level: Level) -> Option<Color32> {
    match level {
        Level::High => Some(Color32::from_rgb(230, 120, 20)),
        Level::Contention => Some(Color32::from_rgb(220, 40, 40)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KITS, chip::Chip, chip::Input, tests};

    /// Each part and each pin of the board definition has its line.
    #[test]
    fn nothing_is_left_out() {
        for kit in KITS {
            let (io, board) = (Io::new(kit), kit.definition());
            let lines = io.groups.iter().flat_map(|g| &g.lines);
            let lines: BTreeMap<&str, &Line> = lines.map(|l| (l.part.as_str(), l)).collect();
            let pins: usize = board.connector.iter().map(|c| c.pin.len()).sum();
            let signals = board.component.iter();
            let signals: usize = signals.map(|c| c.signals.len() + c.control.len()).sum();
            let parts = board.led.len() + board.button.len() + board.potentiometer.len();
            let all = pins + signals + parts + OTHER_LEDS.len();
            assert_eq!(lines.len(), all, "{}", kit.id);
            for led in &board.led {
                assert_eq!(lines[led.name.as_str()].nets, [led.pad.to_string()]);
            }
            // A port pad has a pin of the package, and the chip can do something with it.
            for l in lines.values() {
                let port = l
                    .pad
                    .as_ref()
                    .is_some_and(|p| p.starts_with('P') && p != "PORST");
                assert!(
                    !port || (l.pin.is_some() && !l.functions.is_empty()),
                    "{l:?}"
                );
            }
            let uart = &lines["USB_UART.TX"];
            assert!(
                uart.functions.iter().any(|f| f == "ASCLIN0.TX out"),
                "{uart:?}"
            );
        }
    }

    #[test]
    fn states_follow_the_board() {
        for kit in KITS {
            let elf = std::fs::read(tests::program(kit, "Buttons_Pot_CAN")).unwrap();
            let (mut chip, io) = (Chip::new(kit, &elf).unwrap(), Io::new(kit));
            chip.input(Input::Pot(4095)).unwrap();
            chip.run(30_000_000).unwrap();
            let states = io.states(&chip.board);
            assert_eq!(states.len(), io.pads().len(), "{}", kit.id);
            let button = &states["P00.7"];
            assert_eq!(
                (button.mode.as_str(), button.level),
                ("input, pull-up", Level::High)
            );
            assert!(
                states["P20.8"].mode.contains("CAN"),
                "{:?}",
                states["P20.8"]
            );
            assert_eq!(states["AN0"].level, Level::Analog(3_300_000));
            chip.input(Input::Button(0, true)).unwrap();
            chip.run(31_000_000).unwrap();
            assert_eq!(io.states(&chip.board)["P00.7"].level, Level::Low);
        }
    }

    /// Purpose: Keep `docs/io.md` of each kit as the definitions are. With AURIX_WRITE_IO_LISTS
    /// in the environment it writes the files, which `make io-lists` does.
    /// Requirements: None
    /// Plans: 39@plans/20270101_180222_tc334-lite-kit-sil.md
    #[test]
    fn the_pages_are_current() {
        for kit in KITS {
            let path = tests::home(kit).join("docs/io.md");
            let text = Io::new(kit).markdown(kit);
            if std::env::var_os("AURIX_WRITE_IO_LISTS").is_some() {
                std::fs::write(&path, &text).unwrap();
            }
            let file = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(file == text, "{} is old: make io-lists", path.display());
        }
    }
}
