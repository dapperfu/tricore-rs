//! What differs between the devices of the family.

/// Facts of one device that the system models need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// CPUs, and as many CPU watchdogs and system timers.
    pub cpus: u8,
    /// Crystal or external clock at XTAL1 in hertz. Zero when the board has none.
    pub crystal_hz: u64,
    pub chip_id: u32,
    /// STSTAT after start-up: HWCFG pins, boot mode and debug configuration.
    pub start_status: u32,
    /// LBISTCTRL3: the signature that the start-up software leaves after a passed self test.
    pub lbist_signature: u32,
    /// EVRSTAT: which internal regulators are in use, and that their outputs are good.
    pub evr_status: u32,
    /// The MSC, I2C and Ethernet clocks.
    pub has_msc_i2c_geth: bool,
    /// EVRSDCTRL11 and EVRSDCOEFF4 to 9. Without them, ACCEN0 and ACCEN1 change places too.
    pub has_full_evrc: bool,
}

/// The family manual, which defines CHIPID and STSTAT, is not available locally. CHIPID holds only
/// the digit of the device name, and STSTAT only HWCFG with all pins high. A program that
/// depends on more needs values from a device.
const HWCFG_HIGH: u32 = 0xFF;
/// EVR33VOK. Both EVR33 and EVRC are out of use, so the supplies come from the board.
const EVR_EXTERNAL: u32 = 1 << 9;

impl Device {
    fn new(cpus: u8, digit: u32, lbist_signature: u32) -> Self {
        Device {
            cpus,
            crystal_hz: 20_000_000,
            chip_id: digit << 12,
            start_status: HWCFG_HIGH,
            lbist_signature,
            evr_status: EVR_EXTERNAL,
            has_msc_i2c_geth: cpus > 1,
            has_full_evrc: cpus > 1,
        }
    }
    // The signatures are those of the iLLD device configuration, without LBIST of the body.
    pub fn tc33x() -> Self {
        Self::new(1, 3, 0x740E_F25A)
    }
    pub fn tc36x() -> Self {
        Self::new(2, 6, 0xCB19_5811)
    }
    pub fn tc37x() -> Self {
        Self::new(3, 7, 0x0F13_2FFA)
    }
    pub fn tc38x() -> Self {
        Self::new(4, 8, 0xF936_A7A8)
    }
    pub fn tc39x() -> Self {
        Self::new(6, 9, 0x0143_2DEB)
    }
}
