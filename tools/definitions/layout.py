"""Turns the address map of the manual into CPUs, memories and peripherals."""

import re
from dataclasses import dataclass, field

from merge import Device
from sources import SourceError

CACHED = 0x2000_0000
"""Segments 8 and 9 show through the cache what segments A and B show without it."""


@dataclass
class Memory:
    name: str
    kind: str
    base: int
    size: int
    cached: int | None = None
    mirror: int | None = None
    owner: str | None = None


@dataclass
class Peripheral:
    name: str
    kind: str
    base: int
    size: int
    instance: dict[str, int] = field(default_factory=dict)


_CPU_MEMORY = {
    "Data ScratchPad RAM": "dspr",
    "Data Cache RAM": "dcache",
    "Data Cache Tag RAM": "dtag",
    "Program ScratchPad RAM": "pspr",
    "Program Cache RAM": "pcache",
    "Program Cache TAG RAM": "ptag",
    "DLMU RAM": "dlmu",
}

_MEMORY = [
    (r"Program Flash \(PFI(\d)", "PF{}", "pflash"),
    (r"Erase Counter \(PFI(\d)", "PF{}_ERASE", "erase-counter"),
    (r"Data Flash (\d) EEPROM", "DF{}", "dflash"),
    (r"UCB_\w+ \(UCB\)", "UCB", "ucb"),
    (r"Configuration Sector Layout", "CFS", "config-sector"),
    (r"Boot ROM", "BROM", "brom"),
    (r"Online Data Acquisition", "OLDA", "olda"),
    (r"LMU RAM \(LMU(\d)", "LMU{}_RAM", "lmu"),
    (r"Access to DAM RAM .*\(DAM(\d)", "DAM{}_RAM", "dam"),
    (r"access to EMEM module RAM.*\(EMEMRAM(\d)", "EMEM{}_RAM", "emem"),
    (r"TRAM .*cached access", "TRAM", "trace"),
    (r"External Memory Access Port", "EBU_MEMORY", "external"),
    (r"Standby Controller XRAM", "XRAM", "standby"),
    (r"SPU Configuration Memory \(SPU(\d)", "SPU{}_CONFIG", "spu-config"),
]


def _memory(text: str) -> tuple[str, str, str | None] | None:
    if m := re.match(r"(.*?) \(CPU(\d)", text):
        if kind := _CPU_MEMORY.get(m[1]):
            return f"CPU{m[2]}_{kind.upper()}", kind, f"CPU{m[2]}"
    for pattern, name, kind in _MEMORY:
        if m := re.search(pattern, text):
            return name.format(*m.groups()), kind, None
    return None


def memories(device: Device) -> list[Memory]:
    found: dict[str, Memory] = {}
    for r in sorted(device.ranges, key=lambda r: r.start):
        named = _memory(r.text)
        if not named:
            continue
        name, kind, owner = named
        have = found.get(name)
        size = device.flash.get(name, r.size)
        if size != r.size and have is None:
            device.conflicts.append(
                f"{name}: the address map has {r.size // 1024} KiB, iLLD {size // 1024}; iLLD is used"
            )
        if have is None:
            found[name] = Memory(name, kind, r.start, size, owner=owner)
        elif have.base == r.start and have.size == size or have.cached == r.start:
            continue
        elif have.base + CACHED == r.start and have.size == size and r.start >> 28 in (0xA, 0xB):
            have.cached, have.base = have.base, r.start
        elif name == "DF1" and have.size == size:
            have.mirror = r.start
        else:
            raise SourceError(f"{name} is at {have.base:08X} and at {r.start:08X}")
    return sorted(found.values(), key=lambda m: m.base)


_COUNTS = {
    "ASCLIN": {},
    "CAN": {"nodes": "CAN_NUM_NODES"},
    "CCU6": {"service_requests": "CCU6_NUM_SERVICE_REQUESTS"},
    "DMA": {"channels": "DMA_NUM_CHANNELS"},
    "EDSADC": {"channels": "EDSADC_NUM_CHANNELS"},
    "EVADC": {
        "primary_groups": "EVADC_NUM_ADC_PRIMARY_GROUPS",
        "secondary_groups": "EVADC_NUM_ADC_SECONDARY_GROUPS",
        "fast_compare": "EVADC_NUM_FAST_COMPARE_CHANNELS",
    },
    "FCE": {"kernels": "FCE_NUM_KERNEL"},
    "GETH": {"tx_queues": "GETH_NUM_TX_QUEUES", "rx_queues": "GETH_NUM_RX_QUEUES"},
    "GTM": {
        "tim": "GTM_NUM_TIM_OBJECTS",
        "tom": "GTM_NUM_TOM_OBJECTS",
        "atom": "GTM_NUM_ATOM_OBJECTS",
        "mcs": "GTM_NUM_MCS_OBJECTS",
        "cdtm": "GTM_NUM_CDTM_OBJECTS",
        "ccm": "GTM_NUM_CCM_OBJECTS",
        "spe": "GTM_NUM_SPE_OBJECTS",
        "psm": "GTM_NUM_PSM_OBJECTS",
        "tbu_channels": "GTM_NUM_TBU_CHANNELS",
    },
    "HSSL": {"channels": "HSSL_NUM_CHANNELS"},
    "PSI5": {"channels": "PSI5_NUM_CHANNELS"},
    "PSI5S": {"channels": "PSI5S_NUM_CHANNELS"},
    "SENT": {"channels": "SENT_NUM_CHANNELS"},
    "STM": {"comparators": "STM_NUM_COMPARATORS"},
}


def _kind(name: str) -> str:
    """Type of an instance: GPT120 is a GPT12, CCU60 a CCU6, P33 a PORT, ASCLIN11 an ASCLIN."""
    if re.fullmatch(r"P\d\d", name):
        return "PORT"
    for fixed in ("GPT12", "CCU6", "PSI5", "I2C"):
        if re.fullmatch(rf"{fixed}\d?", name):
            return fixed
    return re.sub(r"\d+$", "", name)


def _port(device: Device, name: str) -> dict[str, int]:
    """Bit masks of the pins: implemented, input only, and shared with an analog input."""
    masks = {"pins": 0, "input_only": 0, "analog": 0}
    for pad in device.pads.values():
        port, _, pin = pad.name.partition(".")
        if port == name:
            bit = 1 << int(pin)
            masks["pins"] |= bit
            masks["input_only"] |= bit if pad.kind == "input" else 0
            masks["analog"] |= bit if pad.analog_name else 0
    return masks


def peripherals(device: Device) -> list[Peripheral]:
    found: list[Peripheral] = []
    for r in sorted(device.ranges, key=lambda r: r.start):
        if _memory(r.text) or "SFIBRIDGE" in r.text:
            continue
        inside = [n for n, base in device.modules.items() if r.start <= base < r.start + r.size]
        names = re.findall(r"\(([A-Z][A-Z0-9_]*)\)", r.text)
        if len(inside) > 1 or not (inside or names):
            raise SourceError(f"{r.start:08X}: modules {inside}, text {r.text}")
        name = inside[0] if inside else names[-1]
        last = found[-1] if found else None
        if last and r.start < last.base + last.size:
            # Another bus master sees the same range.
            continue
        if last and last.name == name and last.base + last.size == r.start:
            last.size += r.size
        else:
            found.append(Peripheral(name, _kind(name), r.start, r.size))
    for p in found:
        if p.kind == "PORT":
            p.instance = _port(device, p.name)
        for key, constant in _COUNTS.get(p.kind, {}).items():
            p.instance[key] = device.counts.get(constant, 0)
    names = [p.name for p in found]
    missing = set(device.modules) - set(names)
    if missing or len(names) != len(set(names)):
        raise SourceError(f"modules without a range: {missing}; names {sorted(names)}")
    return found
