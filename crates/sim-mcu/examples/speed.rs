//! Measures the speed of the emulator with the `bench` firmware:
//! `cargo run --release -p sim-mcu --example speed`.
use sim_kernel::SimTime;
use sim_mcu::{Boot, Mcu, McuOptions, Silent};
use sim_periph::ResetKind;
use std::error::Error;
use std::time::{Duration, Instant};
use tricore_debug::Firmware;

const RUNS: u32 = 20;
/// The program needs 36 ms of virtual time at the reset clock. Afterwards CPU0 idles.
const WORK: SimTime = SimTime::from_ps(36_000_000_000);

fn main() -> Result<(), Box<dyn Error>> {
    let fw = Firmware::parse(tricore_firmware::BENCH)?;
    let device = sim_definition::device("TC37x")?;
    let (mut count, mut time) = (0, Duration::ZERO);
    for _ in 0..RUNS {
        let options = McuOptions {
            boot: Boot::Entry(fw.image.entry.ok_or("no entry")?),
            ..McuOptions::default()
        };
        let mut mcu = Mcu::new(device, options)?;
        for block in fw.image.blocks() {
            mcu.load(block.address, &block.data)?;
        }
        mcu.reset(ResetKind::PowerOn)?;
        let start = Instant::now();
        mcu.run_until(WORK, &mut Silent);
        time += start.elapsed();
        count += mcu.instructions(0);
    }
    let millions = count as f64 / time.as_secs_f64() / 1e6;
    println!("{count} instructions in {time:.2?}: {millions:.1} million per second");
    Ok(())
}
