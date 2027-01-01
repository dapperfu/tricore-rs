use crate::registers::{Common, Register, RegisterBlock, word};
use crate::support::{capability, load, save};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{BusError, Width};

const ECCS: u32 = 0x20;
/// Distance of two address records. TC37x User's Manual V2.0.0, table 34.
const RECORD: u32 = 0x20;
const TABLE: &[Register] = &[
    word(0x00, "ECCR"),
    word(ECCS, "ECCS"),
    word(0x2000, "SBAB").row(17, RECORD),
    word(0x4000, "DBAB").row(2, RECORD),
    word(0x8000, "MBAB"),
    word(0xC000, "ZBAB").row(4, RECORD),
];

/// Kind of an ECC error in a program flash read, with its address buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PfiError {
    Single,
    Double,
    Multiple,
}

impl PfiError {
    /// Flag in ECCS, and offset and length of the buffer.
    fn place(self) -> (u32, u32, u32) {
        match self {
            PfiError::Single => (1, 0x2000, 17),
            PfiError::Double => (1 << 1, 0x4000, 2),
            PfiError::Multiple => (1 << 3, 0x8000, 1),
        }
    }
}

const ANY: u32 = 1 << 7;
const VALID: u32 = 1 << 31;
const ADDRESS: u32 = 0x00FF_FFE0;

/// The register window of one program flash interface. The bus cannot write it: software
/// clears it through FLASHCON of a CPU, so the device calls `clear_status` and
/// `clear_records`.
#[derive(Clone, Debug)]
pub struct Pfi(RegisterBlock);

impl Default for Pfi {
    fn default() -> Self {
        Self::new()
    }
}

impl Pfi {
    pub fn new() -> Self {
        Pfi(RegisterBlock::new("PFI", TABLE, Common::default()))
    }

    /// Records an error that the device found in a read. An address is kept once.
    pub fn data_error(&mut self, error: PfiError, addr: u32) {
        let (flag, buffer, len) = error.place();
        let now = flag | ANY;
        self.0.assign(ECCS, 0xFF | now << 16, now | now << 16);
        let record = VALID | addr & ADDRESS;
        let slots = (0..len).map(|i| buffer + i * RECORD);
        for slot in slots {
            let old = self.0.get(slot);
            if old == record {
                return;
            }
            if old & VALID == 0 {
                return self.0.set(slot, record);
            }
        }
    }
    pub fn clear_status(&mut self) {
        self.0.set(ECCS, 0);
    }
    pub fn clear_records(&mut self, error: PfiError) {
        let (_, buffer, len) = error.place();
        for i in 0..len {
            self.0.set(buffer + i * RECORD, 0);
        }
    }
}

impl Peripheral for Pfi {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.0.reset(kind);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.0.read(offset, width, ctx.requester())
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        self.0
            .write(offset, width, data, ctx.requester())
            .map(|_| ())
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.0.peek(offset, width)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![capability(
            "PFI ECC status and error address buffers",
            CapabilityStatus::Partial,
            "errors come from the device. ECCR, ECMK and the all-0 and all-1 checks stay 0. The \
             family manual is not available locally",
        )]
    }
    fn save(&self) -> Vec<u8> {
        save(&self.0, &())
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        load(&mut self.0, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_fill_their_buffer_once_for_each_address() {
        let mut p = Pfi::new();
        for addr in [0xA000_0104, 0xA000_0118, 0xA000_0120, 0xA000_0140] {
            p.data_error(PfiError::Double, addr);
        }
        assert_eq!(
            (p.0.get(0x4000), p.0.get(0x4020)),
            (0x8000_0100, 0x8000_0120)
        );
        p.data_error(PfiError::Single, 0);
        assert_eq!(p.0.get(ECCS), 0x0083_0081);
        p.clear_records(PfiError::Double);
        p.clear_status();
        assert_eq!(
            (p.0.get(0x4000), p.0.get(0x2000), p.0.get(ECCS)),
            (0, 0x8000_0000, 0)
        );
    }
}
