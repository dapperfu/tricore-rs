//! Measures one of `benchmarks/firmware/elf` and prints a line of JSON:
//! `cargo run --release -p sim-mcu --example benchmark -- FILE [steps]`.
//!
//! Without `steps` it runs the program to its end, and gives its instructions, time and result.
//! With `steps` it measures a single step and a read of a pad, as a debugger or a test does them.
//!
//! Requirements: None
//! Plans: 35@plans/20270101_173157_benchmarks-and-style.md
use sim_kernel::SimTime;
use sim_mcu::{Boot, Mcu, McuOptions, Observer, Silent, Stop};
use sim_periph::ResetKind;
use std::error::Error;
use std::hint::black_box;
use std::time::Instant;
use tricore_debug::Firmware;

const STEPS: u32 = 1_000_000;
/// More than any of the programs needs at the reset clock.
const LIMIT: SimTime = SimTime::from_ps(20_000_000_000_000);

/// Waits for the end of the program: a write to 0xF0000000, where the TC375 has nothing. That
/// gives a trap of class 4 with TIN 3.
#[derive(Default)]
struct End {
    trap: Option<(u8, u8)>,
}

impl Observer for End {
    fn trap(&mut self, _: SimTime, _: usize, _: u32, class: u8, tin: u8) {
        self.trap.get_or_insert((class, tin));
    }
    fn stop_requested(&mut self) -> bool {
        self.trap.is_some()
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("name an ELF file")?;
    let fw = Firmware::parse(&std::fs::read(file)?)?;
    let options = McuOptions {
        boot: Boot::Entry(fw.image.entry.ok_or("no entry")?),
        ..McuOptions::default()
    };
    let mut mcu = Mcu::new(sim_definition::device("TC37x")?, options)?;
    for block in fw.image.blocks() {
        mcu.load(block.address, &block.data)?;
    }
    mcu.reset(ResetKind::PowerOn)?;
    if args.next().as_deref() == Some("steps") {
        return steps(&mut mcu);
    }

    let start = Instant::now();
    let mut end = End::default();
    let stop = mcu.run_until(LIMIT, &mut end);
    let seconds = start.elapsed().as_secs_f64();
    if end.trap != Some((4, 3)) {
        return Err(format!("stopped early: {stop:?}, trap {:?}", end.trap).into());
    }
    let result = mcu.core(0).ok_or("no CPU0")?.regs().d[2];
    let instructions = mcu.instructions(0);
    println!(r#"{{"instructions":{instructions},"seconds":{seconds:.6},"result":{result}}}"#);
    Ok(())
}

fn steps(mcu: &mut Mcu) -> Result<(), Box<dyn Error>> {
    // Past the start of the program, into its loop.
    for _ in 0..1000 {
        mcu.step(0, &mut Silent);
    }
    let start = Instant::now();
    for _ in 0..STEPS {
        let stop = mcu.step(0, &mut Silent);
        if stop != Stop::Stepped {
            return Err(format!("stopped early: {stop:?}").into());
        }
    }
    let step = start.elapsed() / STEPS;

    let start = Instant::now();
    for _ in 0..STEPS {
        black_box(mcu.pad(black_box("P00.7"))).ok_or("no pad")?;
    }
    let pad = start.elapsed() / STEPS;
    println!(
        r#"{{"step_ns":{},"pad_ns":{}}}"#,
        step.as_nanos(),
        pad.as_nanos()
    );
    Ok(())
}
