//! What differs between devices: groups, channels, synchronization and reference voltage.

/// Mid-scale of the 1.15 V to 1.35 V that the data sheet gives for VDDK.
const VDDK: i64 = 1_250_000;
/// Placeholder length of the startup calibration in cycles of fADCI, see
/// [`EvadcConfig::calibration_cycles`].
const CALIBRATION_CYCLES: u64 = 1024;

/// One converter group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupConfig {
    /// Number in the names and in the address map, 0 to 11. Primary groups are 0 to 7.
    pub number: u8,
    /// Inputs of the multiplexer, 8 or 16.
    pub channels: u8,
    /// Group at control input CI1, CI2 and CI3, which SYNCTR.STSEL selects as master.
    pub masters: [Option<u8>; 3],
    /// Channels marked FixRef, where CHCTR.REFSEL has no effect.
    pub fixed_reference: u16,
}

/// Parameters of an EVADC instance.
///
/// Purpose: Describe the converter of one device and its supplies.
/// Rationale: The family shares one register map. Only the number of groups, channels and fast
/// compare channels and the synchronization table differ.
/// Assumptions: VAGND is 0 V. All groups share one VAREF.
/// Requirements: None
/// Reference: TC33x, TC36x, TC37x, TC38x and TC39x User's Manual appendix, chapter EVADC, tables of the
/// converter configuration and of the synchronization groups
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvadcConfig {
    pub groups: Vec<GroupConfig>,
    /// Fast compare channels, 0 to 8.
    pub fast_compare: u8,
    /// VAREF in microvolts.
    pub reference: i64,
    /// VDDM in microvolts, for converter and multiplexer diagnostics.
    pub supply: i64,
    /// Voltage of the internal channel 29 in microvolts.
    pub vddk: i64,
    /// Length of the startup calibration in cycles of fADCI.
    ///
    /// No local source gives this length. Software polls ARBCFG.CAL and does not depend on it.
    pub calibration_cycles: u64,
}

fn group(number: u8, channels: u8, set: &[u8], fixed_reference: u16) -> GroupConfig {
    let mut others = set.iter().copied().filter(|&g| g != number);
    GroupConfig {
        number,
        channels,
        masters: std::array::from_fn(|_| others.next()),
        fixed_reference,
    }
}

impl EvadcConfig {
    /// `groups` in ascending order of their numbers. Groups with a number above 11 and fast
    /// compare channels above 8 are outside the address map and are dropped.
    pub fn new(groups: Vec<GroupConfig>, fast_compare: u8, reference: i64, supply: i64) -> Self {
        EvadcConfig {
            groups: groups
                .into_iter()
                .filter(|g| g.number < 12)
                .map(|g| GroupConfig {
                    channels: g.channels.min(16),
                    ..g
                })
                .collect(),
            fast_compare: fast_compare.min(8),
            reference,
            supply,
            vddk: VDDK,
            calibration_cycles: CALIBRATION_CYCLES,
        }
    }
    /// Groups 0 to 3 and 8 to 11, four fast compare channels.
    pub fn tc37x(reference: i64, supply: i64) -> Self {
        let primary = (0..4).map(|g| group(g, 8, &[0, 1, 2, 3], if g == 0 { 0xF0 } else { 0 }));
        let secondary = (8..12).map(|g| group(g, 16, &[8, 9, 10, 11], 0));
        Self::new(primary.chain(secondary).collect(), 4, reference, supply)
    }
    /// Groups 0 to 3, 8 and 9, two fast compare channels.
    pub fn tc36x(reference: i64, supply: i64) -> Self {
        let primary = (0..4).map(|g| group(g, 8, &[0, 1, 2, 3], if g == 0 { 0xF0 } else { 0 }));
        let secondary = (8..10).map(|g| group(g, 16, &[8, 9], 0));
        Self::new(primary.chain(secondary).collect(), 2, reference, supply)
    }
    /// Groups 0, 1, 8 and 9, which form one synchronization group. No fast compare channel.
    ///
    /// The order of CI1 to CI3 is the table of the manual: for the secondary groups the other
    /// secondary group comes first.
    pub fn tc33x(reference: i64, supply: i64) -> Self {
        let groups = vec![
            group(0, 8, &[1, 8, 9], 0xF0),
            group(1, 8, &[0, 8, 9], 0),
            group(8, 16, &[9, 0, 1], 0),
            group(9, 16, &[8, 0, 1], 0),
        ];
        Self::new(groups, 0, reference, supply)
    }
    /// Groups 0 to 11, four fast compare channels.
    pub fn tc38x(reference: i64, supply: i64) -> Self {
        Self::all_groups(4, reference, supply)
    }
    /// Groups 0 to 11, eight fast compare channels.
    pub fn tc39x(reference: i64, supply: i64) -> Self {
        Self::all_groups(8, reference, supply)
    }
    fn all_groups(fast_compare: u8, reference: i64, supply: i64) -> Self {
        let groups = (0..12).map(|g| match g {
            0..4 => group(g, 8, &[0, 1, 2, 3], if g == 0 { 0xF0 } else { 0 }),
            4..8 => group(g, 8, &[4, 5, 6, 7], if g == 4 { 0x08 } else { 0 }),
            _ => group(g, 16, &[8, 9, 10, 11], 0),
        });
        Self::new(groups.collect(), fast_compare, reference, supply)
    }
}
