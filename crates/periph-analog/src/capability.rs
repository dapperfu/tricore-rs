//! Capability manifest.
use crate::{Evadc, names};
use sim_periph::{Capability, CapabilityStatus};

const ENTRIES: &[(&str, CapabilityStatus, &str)] = {
    use CapabilityStatus::{Modeled, NotApplicable, Partial, Unsupported};
    &[
        (
            "registers",
            Partial,
            "IfxEvadc_regdef.h. Reset values are 0 except CLC, ALIAS and ACCEN0, without a local source. \
             EVADC_ID is unsupported, its value has no local source",
        ),
        (
            "access protection",
            Partial,
            "ACCEN0, ACCPROT0 to 2 and ENDINIT as the iLLD uses them. A blocked write, and a kernel \
             register access with the module disabled, is a bus error by assumption",
        ),
        (
            "request queues",
            Modeled,
            "Three queues of eight stages with refill, triggers, gates, source events, backup stage and \
             cancel-inject-repeat. Equal priorities are resolved by queue number by assumption",
        ),
        (
            "conversion time",
            Partial,
            "Checked against the 6793.75 ns of an iLLD example and the noise reduction steps of the data \
             sheet. Post-calibration adds only CALSTC, the rest has no local source. Precharge (AIPS, \
             RPE) and spread sampling (SESPS) take no extra time",
        ),
        (
            "startup calibration",
            Partial,
            "ARBCFG.CAL is set for a configurable time, whose real length has no local source. It always \
             succeeds and changes no result",
        ),
        (
            "analog accuracy",
            NotApplicable,
            "Ideal transfer curve, code k for inputs from k to k + 1 LSB. VAGND is 0 V",
        ),
        (
            "result handling",
            Modeled,
            "Accumulation, FIR and IIR filters, difference, FIFO, maximum, minimum, wait-for-read, left and \
             right alignment of the 12-bit result. TC3xx groups have no 8-bit or 10-bit mode",
        ),
        (
            "limit checking",
            Partial,
            "Inside and outside the band. Fast compare of group channels (BNDSELX) is unsupported",
        ),
        (
            "synchronized conversions",
            Partial,
            "Followers convert the channel of the master with their own settings, and their own queues \
             between such requests. This order is assumed. EVALR is stored, the master always waits \
             for its followers. SSE, ACSD and USC have no effect",
        ),
        (
            "external multiplexer",
            Partial,
            "Order of the steps in single-step and sequence mode has no local source",
        ),
        (
            "fast compare channels",
            Partial,
            "Comparison, hysteresis, boundary flag, ramp and gate. Conversion time, the trigger function and \
             the meaning of an equal value have no local source",
        ),
        (
            "diagnostics",
            Partial,
            "CDEN, PDD, MDPD and MDPU of queue entries. Pulls act only on inputs that nothing drives. \
             Broken wire detection reads 0 for VAGND and takes no extra time. GLOBTF is unsupported",
        ),
        (
            "queue timer and trigger counter",
            Unsupported,
            "QCTRL.TMEN, REQTM and TRCTR, whose function has no local source",
        ),
        (
            "service request outputs as triggers",
            Partial,
            "SR1 lines trigger queues inside the module. They are not sent to other modules",
        ),
        (
            "sleep mode",
            Unsupported,
            "CLC.EDIS is stored without effect",
        ),
    ]
};

pub(crate) fn manifest(evadc: &Evadc) -> Vec<Capability> {
    let fixed = ENTRIES.iter().map(|&(feature, status, note)| Capability {
        feature: format!("EVADC {feature}"),
        status,
        note: note.into(),
    });
    let floating: Vec<String> = evadc
        .floating_inputs()
        .iter()
        .filter_map(|&p| names::port_name(p))
        .collect();
    let note = if floating.is_empty() {
        "An input that nothing drives converts to 0. None so far".to_owned()
    } else {
        format!(
            "An input that nothing drives converts to 0. This happened at {}",
            floating.join(", ")
        )
    };
    fixed
        .chain([Capability {
            feature: "EVADC undriven inputs".into(),
            status: CapabilityStatus::Partial,
            note,
        }])
        .collect()
}
