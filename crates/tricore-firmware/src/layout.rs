//! Where the firmware's sections go in a TC37x. This is the only policy of the linker.

/// An address range that sections fill from the bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: &'static str,
    pub base: u32,
    pub size: u32,
}

/// Places `section`, and `section.*`, in a region.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub section: &'static str,
    /// Index into `Layout::regions` of the run address.
    pub run: usize,
    /// Region that holds the initial values, for RAM sections.
    pub load: Option<usize>,
    /// Prefix of the boundary symbols `<prefix>_start`, `_end` and `_load`.
    pub symbols: Option<&'static str>,
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub regions: &'static [Region],
    pub rules: &'static [Rule],
    /// Absolute symbols that the linker provides.
    pub symbols: &'static [(&'static str, u32)],
    pub entry: &'static str,
}

const fn region(name: &'static str, base: u32, size: u32) -> Region {
    Region { name, base, size }
}
const fn code(section: &'static str, run: usize) -> Rule {
    Rule {
        section,
        run,
        load: None,
        symbols: None,
    }
}
const fn ram(
    section: &'static str,
    run: usize,
    load: Option<usize>,
    symbols: &'static str,
) -> Rule {
    Rule {
        section,
        run,
        load,
        symbols: Some(symbols),
    }
}

/// Purpose: the addresses that the AURIX Development Studio projects for this board use.
/// Rationale: a loader meets the same picture as with the user's files: entry through the
/// uncached alias at 0xA0000000, code in the cached alias, initialized data stored in flash.
/// Requirements: None
/// Plans: 83@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Lcf_Gnuc_Tricore_Tc.lsl of GPIO_LED_Button_1_KIT_TC375_LK, AURIX_code_examples
pub const TC37X: Layout = Layout {
    regions: &[
        region("start_cpu0", 0xA000_0000, 0x100),
        region("traps_cpu0", 0x8000_0100, 0x100),
        region("flash0", 0x8000_0200, 0x2F_DE00),
        region("vectors_cpu0", 0x802F_E000, 0x2000),
        region("traps_cpu1", 0x8030_0000, 0x100),
        region("traps_cpu2", 0x8030_0100, 0x100),
        region("start_cpu1", 0xA030_0200, 0x20),
        region("start_cpu2", 0xA030_0220, 0x20),
        region("flash1", 0x8030_0240, 0x2F_BDC0),
        region("vectors_cpu1", 0x805F_C000, 0x2000),
        region("vectors_cpu2", 0x805F_E000, 0x2000),
        // The RAM regions end below the stacks.
        region("dspr0", 0x7000_0000, 0x3_8E00),
        region("dspr1", 0x6000_0000, 0x3_8E00),
        region("dspr2", 0x5000_0000, 0x1_4E00),
    ],
    rules: &[
        code(".start", 0),
        code(".traptab_cpu0", 1),
        code(".text", 2),
        code(".rodata", 2),
        code(".inttab_cpu0", 3),
        code(".traptab_cpu1", 4),
        code(".traptab_cpu2", 5),
        code(".start_cpu1", 6),
        code(".start_cpu2", 7),
        code(".text_cpu1", 8),
        code(".text_cpu2", 8),
        code(".inttab_cpu1", 9),
        code(".inttab_cpu2", 10),
        ram(".data", 11, Some(2), "__data"),
        ram(".bss", 11, None, "__bss"),
        ram(".data_cpu1", 12, Some(8), "__data_cpu1"),
        ram(".bss_cpu1", 12, None, "__bss_cpu1"),
        ram(".data_cpu2", 13, Some(8), "__data_cpu2"),
        ram(".bss_cpu2", 13, None, "__bss_cpu2"),
    ],
    symbols: &[
        ("__USTACK0", 0x7003_9600),
        ("__ISTACK0", 0x7003_9B00),
        ("__CSA0", 0x7003_9C00),
        ("__CSA0_END", 0x7003_BC00),
        ("__USTACK1", 0x6003_9600),
        ("__ISTACK1", 0x6003_9B00),
        ("__CSA1", 0x6003_9C00),
        ("__CSA1_END", 0x6003_BC00),
        ("__USTACK2", 0x5001_5600),
        ("__ISTACK2", 0x5001_5B00),
        ("__CSA2", 0x5001_5C00),
        ("__CSA2_END", 0x5001_7C00),
    ],
    entry: "_start",
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The uncached segment is the same flash as the cached one.
    fn physical(addr: u32) -> u32 {
        if addr >> 28 == 0xA {
            addr - 0x2000_0000
        } else {
            addr
        }
    }

    #[test]
    fn regions_do_not_overlap() {
        let mut ranges: Vec<_> = TC37X
            .regions
            .iter()
            .map(|r| (physical(r.base), physical(r.base) + r.size, r.name))
            .collect();
        ranges.sort_unstable();
        for pair in ranges.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "{} and {}", pair[0].2, pair[1].2);
        }
    }

    #[test]
    fn vector_tables_meet_the_alignment_of_biv_and_btv() {
        for r in TC37X.regions {
            let align = match r.name.split('_').next() {
                Some("vectors") => 0x2000,
                Some("traps") => 0x100,
                _ => 4,
            };
            assert_eq!(r.base % align, 0, "{}", r.name);
        }
    }

    #[test]
    fn rules_are_unique_and_name_existing_regions() {
        for (i, rule) in TC37X.rules.iter().enumerate() {
            assert!(rule.run < TC37X.regions.len());
            assert!(rule.load.is_none_or(|l| l < TC37X.regions.len()));
            assert!(TC37X.rules[..i].iter().all(|r| r.section != rule.section));
        }
    }
}
