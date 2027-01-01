//! Test firmware in assembler for the KIT_A2G_TC375_LITE board, linked to ELF files.
//!
//! `README.md` says what each program must do on which pad. `mkfw` makes the ELF files anew.
#![forbid(unsafe_code)]

pub mod elf;
mod error;
mod layout;
mod link;
mod reloc;
mod write;

pub use error::LinkError;
pub use layout::{Layout, Region, Rule, TC37X};
pub use link::link;

/// LED1 toggles, timed by polling the STM.
pub const BLINKY: &[u8] = include_bytes!("../elf/blinky.elf");
/// LED1 toggles from the STM compare interrupt.
pub const BLINKY_IRQ: &[u8] = include_bytes!("../elf/blinky_irq.elf");
/// LED2 follows the button.
pub const BUTTON: &[u8] = include_bytes!("../elf/button.elf");
/// ASCLIN0 greeting and echo.
pub const UART_HELLO: &[u8] = include_bytes!("../elf/uart_hello.elf");
/// GTM TOM PWM on the LED1 pad.
pub const PWM: &[u8] = include_bytes!("../elf/pwm.elf");
/// EVADC result shown on the LEDs by threshold.
pub const ADC_LED: &[u8] = include_bytes!("../elf/adc_led.elf");
/// CAN frame over the bus inside the module.
pub const CAN_LOOP: &[u8] = include_bytes!("../elf/can_loop.elf");
/// The same CAN frame through pads.
pub const CAN_PADS: &[u8] = include_bytes!("../elf/can_pads.elf");
/// Three cores, each with a pin.
pub const MULTICORE: &[u8] = include_bytes!("../elf/multicore.elf");
/// Twelve traps, logged in RAM.
pub const TRAPS: &[u8] = include_bytes!("../elf/traps.elf");
/// CPU checks with a result word.
pub const SELFTEST: &[u8] = include_bytes!("../elf/selftest.elf");
/// Open-drain line with read-back.
pub const OPEN_DRAIN: &[u8] = include_bytes!("../elf/open_drain.elf");
/// Fixed work for speed measurements.
pub const BENCH: &[u8] = include_bytes!("../elf/bench.elf");

/// Every program with its name.
pub const ALL: &[(&str, &[u8])] = &[
    ("blinky", BLINKY),
    ("blinky_irq", BLINKY_IRQ),
    ("button", BUTTON),
    ("uart_hello", UART_HELLO),
    ("pwm", PWM),
    ("adc_led", ADC_LED),
    ("can_loop", CAN_LOOP),
    ("can_pads", CAN_PADS),
    ("multicore", MULTICORE),
    ("traps", TRAPS),
    ("selftest", SELFTEST),
    ("open_drain", OPEN_DRAIN),
    ("bench", BENCH),
];
