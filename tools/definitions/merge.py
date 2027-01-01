"""Joins what iLLD, the user manual and the data sheet say about one device."""

import re
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path

import addendum
import datasheet
import illd
import manual
import names
from sources import DeviceSources, SourceError, text_lines

TRICORE = Path("illd_release_tc3x/src/BaseSw/iLLD/TC3xx/Tricore")
SFR = Path("illd_release_tc3x/src/BaseSw/Infra/Sfr")

PACKAGES = {"BGA516": "LFBGA516", "FBGA516": "LFBGA516", "BGA292": "LFBGA292"}
"""The documents use several names for the same package."""

DRIVER_PINS = {"VGATE1N": "P32.0", "VGATE1P": "P32.1"}
"""The pin tables name these port pins after their use as gate drivers of the core supply."""

ANALOG = re.compile(r"(EVADC (G|FC)\d+CH\d+|EDSADC DS\d+[NP]\w)")

SIGNAL_FREE = re.compile(r"(P\d\d\.\d+.*|AN\d+.*|—|IOM_(MON\d|REF\d|GTM)_\d+)")
"""Rows without a peripheral signal. IOM_MON, IOM_REF and IOM_GTM only observe the pad."""


def natural(text: str) -> list:
    """Sort key that puts P2.10 after P2.9."""
    return [(0, int(p), "") if p.isdigit() else (1, 0, p) for p in re.split(r"(\d+)", text) if p]


@dataclass
class Pad:
    name: str
    analog_name: str | None = None
    buffer: str | None = None
    domain: str | None = None
    pull: str | None = None
    emergency_stop: str | None = None
    outputs: dict[tuple[int, str], set[str]] = field(default_factory=lambda: defaultdict(set))
    """ALT number and `MODULE.SIGNAL`, with the sources that know it."""
    inputs: dict[str, set[str]] = field(default_factory=lambda: defaultdict(set))

    @property
    def kind(self) -> str:
        if self.name.startswith("AN"):
            return "analog"
        if self.analog_name or not self.outputs:
            return "input"
        return "gpio"


@dataclass
class Package:
    name: str
    pins: dict[str, str]
    """Pin or ball to pad or supply; empty without a data sheet."""
    pads: list[str]


@dataclass
class Device:
    name: str
    modules: dict[str, int]
    ranges: list[manual.Range]
    requests: list[illd.Request]
    pads: dict[str, Pad]
    tout: dict[int, tuple[list[str], list[str]]]
    """TOUT number to its pads and the source for each select value."""
    tim: dict[tuple[int, int], list[str]]
    packages: list[Package]
    variants: list[addendum.Variant]
    counts: dict[str, int]
    flash: dict[str, int]
    """Size of each flash bank in iLLD; the address maps round some of them up."""
    lockstep: set[int]
    core_ids: list[int]
    conflicts: list[str]


def _buffer(pad: Pad, text: str, package: str, conflicts: list[str]) -> None:
    """Takes `SLOW / PU1 / VEXT / ES` apart."""
    # Two words are broken in the narrow column.
    text = re.sub(r"(LVDS_[RT]) +X", r"\1X", text).replace("RGMII_In put", "RGMII")
    words = re.sub(r"[/,]", " ", text).split()
    kind = [w for w in words if re.fullmatch(r"RFAST|FAST|SLOW|LVDS_[RT]X|RGMII|S|D", w)]
    pulls = [w for w in words if re.fullmatch(r"PU\d?|PD\d?|HighZ", w)]
    domains = [w for w in words if re.fullmatch(r"V[A-Z0-9]+", w)]
    stops = [w for w in words if re.fullmatch(r"ES\d?", w)]
    rest = set(words) - set(kind + pulls + domains + stops)
    if rest or not kind or len(set(domains)) > 1:
        conflicts.append(f"{pad.name}: the buffer type {text!r} of {package} is not clear")
    new = (
        "+".join(dict.fromkeys(kind)) or None,
        domains[0] if domains else None,
        "+".join(dict.fromkeys(pulls)) or None,
        stops[0] if stops else None,
    )
    old = (pad.buffer, pad.domain, pad.pull, pad.emergency_stop)
    if old == (None,) * 4:
        pad.buffer, pad.domain, pad.pull, pad.emergency_stop = new
    elif old != new:
        conflicts.append(f"{pad.name}: {package} has the buffer {new}, another package {old}")


def _pad_name(entry: str) -> tuple[str, str | None] | None:
    """Port name and analog name of a pin table entry; None for other pins."""
    if entry in DRIVER_PINS:
        return DRIVER_PINS[entry], None
    if m := re.fullmatch(r"(?:(AN\d+)/)?(P\d\d\.\d+)(?:/TD[IO])?", entry):
        return m[2], m[1]
    return (entry, None) if re.fullmatch(r"AN\d+", entry) else None


def _from_datasheet(pads: dict[str, Pad], tables: list[datasheet.Package], conflicts) -> list[Package]:
    packages = []
    for table in tables:
        name = PACKAGES.get(table.name, table.name)
        pins = dict(table.supply)
        for entry in table.entries:
            found = _pad_name(entry.name)
            pins[entry.pin] = found[0] if found else entry.name
            if not found:
                continue
            pad = pads.setdefault(found[0], Pad(found[0]))
            pad.analog_name = found[1] or pad.analog_name
            if entry.name in DRIVER_PINS:
                continue
            _buffer(pad, entry.buffer, name, conflicts)
            for row in entry.rows:
                if SIGNAL_FREE.fullmatch(row.symbol) or re.match(r"GTM_TIM\d_IN", row.symbol):
                    continue
                module, signal = names.from_document(row.symbol)
                signal = f"{module}.{signal}"
                if row.ctrl in ("I", "AI", "I/O"):
                    pad.inputs[signal].add("data sheet")
                if row.ctrl[0] == "O" or row.ctrl == "I/O":
                    alt = int(row.ctrl[1]) if re.fullmatch(r"O\d", row.ctrl) else 0
                    pad.outputs[alt, signal].add("data sheet")
        pads_here = sorted({p for p in pins.values() if _pad_name(p)}, key=natural)
        packages.append(Package(name, pins, pads_here))
    return packages


def _from_illd(pads: dict[str, Pad], folder: Path) -> tuple[list[Package], illd.PinMap]:
    """The packages, and the pin map with the GTM selections of all of them."""
    packages = []
    every = illd.PinMap(set(), set(), set(), {}, set(), set())
    for path in sorted(folder.glob("IfxPort_PinMap_*.h")):
        name = path.stem.split("_")[-1]
        if name == "adas":
            name = "LFBGA292_adas"
        if not re.match(r"[A-Z]+\d\d", name) or name == folder.name:
            # `516` is a second copy of the largest package.
            continue
        pins = illd.pin_map(folder, name)
        name = name.replace("_adas", "-ADAS")
        for pad in pins.pads:
            pads.setdefault(pad, Pad(pad))
        for pad, alt, module, signal in pins.outputs:
            pads.setdefault(pad, Pad(pad)).outputs[alt, f"{module}.{signal}"].add("iLLD")
        for pad, module, signal in pins.inputs:
            pads.setdefault(pad, Pad(pad)).inputs[f"{module}.{signal}"].add("iLLD")
        analog = {p for p, _, _ in pins.inputs if p.startswith("AN")}
        packages.append(Package(name, {}, sorted(pins.pads | analog, key=natural)))
        every.tout_select |= pins.tout_select
        every.tim_select |= pins.tim_select
    return packages, every


def _from_connections(pads: dict[str, Pad], lines: list[str], conflicts: list[str]) -> None:
    for c in manual.connections(lines):
        m = re.fullmatch(r"(P\d\d\.\d+):(IN|ALT\((\d)\)|HWOUT\(0\))", c.peer)
        if not m:
            continue
        module, signal = names.from_manual(c.signal)
        if m[1] not in pads:
            conflicts.append(f"{m[1]}: {module}.{signal} in the manual, but the device has no such pad")
            continue
        pad = pads[m[1]]
        if m[2] == "IN":
            pad.inputs[f"{module}.{signal}"].add("manual")
            continue
        alt = int(m[3] or 0)
        # The manual does not tell the two lines of a differential output apart.
        pair = [k for k in pad.outputs if k[0] == alt and re.fullmatch(rf"{module}\.{signal}[PN]", k[1])]
        for key in pair or [(alt, f"{module}.{signal}")]:
            pad.outputs[key].add("manual")


def _gtm(lines: list[str], pins: illd.PinMap, pads: dict[str, Pad], conflicts: list[str]):
    tout_text, tim_text = manual.gtm_selects(lines)
    pads_of: dict[int, list[str]] = {}
    for name, pad in pads.items():
        for _, signal in pad.outputs:
            if m := re.fullmatch(r"GTM\.TOUT(\d+)", signal):
                pads_of.setdefault(int(m[1]), []).append(name)
    tout: dict[int, tuple[list[str], list[str]]] = {}
    for number in sorted({n for n, _ in tout_text}):
        last = max(v for n, v in tout_text if n == number)
        sources = [manual.tout_source(tout_text.get((number, v), "")) or "-" for v in range(last + 1)]
        tout[number] = (sorted(pads_of.get(number, []), key=natural), sources)
    inverted = 0
    for number, value, source in sorted(pins.tout_select):
        have = tout.get(number, ([], []))[1]
        found = have[value] if value < len(have) else "-"
        if found == source + "N":
            inverted += 1
        elif found != source:
            conflicts.append(f"TOUT{number} value {value}: iLLD says {source}, the manual {found}")
    if inverted:
        conflicts.append(
            f"{inverted} inverted TOUT sources of the manual have no N in the iLLD symbol; "
            "the manual is used"
        )
    for number in sorted(set(pads_of) - set(tout)):
        conflicts.append(f"TOUT{number} on {pads_of[number][0]} has no select field in the manual")

    tim: dict[tuple[int, int], list[str]] = {}
    absent: set[str] = set()
    for key in sorted({k[:2] for k in tim_text}):
        last = max(k[2] for k in tim_text if k[:2] == key)
        line = []
        for value in range(last + 1):
            word = re.split(r"[,\s]", tim_text.get((*key, value), "Reserved").strip(", "))[0]
            if re.fullmatch(r"P\d\d\.\d+", word) and word not in pads:
                absent.add(word)
                word = "Reserved"
            line.append("-" if word == "Reserved" else word)
        tim[key] = line
    if absent:
        conflicts.append(
            "the manual connects TIM inputs to pads that the device does not have: "
            + ", ".join(sorted(absent, key=natural))
        )
    for number, channel, value, pad in sorted(pins.tim_select):
        have = tim.get((number, channel), [])
        found = have[value] if value < len(have) else "-"
        if found != pad:
            conflicts.append(
                f"TIM{number} channel {channel} value {value}: iLLD says {pad}, the manual {found}"
            )
    return tout, tim


def _compare(pads: dict[str, Pad], documented: bool, conflicts: list[str]) -> None:
    """Notes the signals that iLLD and the documents do not both have, for modules iLLD covers."""
    covered = {
        s.split(".")[0]
        for p in pads.values()
        for s, who in [*((k[1], w) for k, w in p.outputs.items()), *p.inputs.items()]
        if "iLLD" in who
    }
    for name in sorted(pads, key=natural):
        pad = pads[name]
        rows = [(f"ALT{alt} {s}", w) for (alt, s), w in sorted(pad.outputs.items())]
        rows += [(s, w) for s, w in sorted(pad.inputs.items())]
        for signal, who in rows:
            module = signal.split(" ")[-1].split(".")[0]
            if "iLLD" not in who and module in covered:
                conflicts.append(f"{name}: {signal} is in the {' and '.join(sorted(who))}, not in iLLD")
            elif who == {"iLLD"} and documented:
                conflicts.append(f"{name}: {signal} is only in iLLD")


def _config(folder: Path) -> dict[str, int]:
    """The IFX<module>_NUM_<what> constants."""
    counts = {}
    for path in sorted(folder.glob("Ifx*_cfg_*.h")):
        text = path.read_text(encoding="latin-1")
        for m in re.finditer(r"#define IFX(\w+?_NUM_\w+)\s+\(?(\d+)\)?\s*$", text, re.MULTILINE):
            counts[m[1]] = int(m[2])
    return counts


def _flash(folder: Path, counts: dict[str, int]) -> dict[str, int]:
    text = next(folder.glob("IfxFlash_cfg_*.h")).read_text(encoding="latin-1")
    banks = re.findall(r"#define IFXFLASH_PFLASH_P(\d)_SIZE\s+\(0x([0-9a-fA-F]+)\)", text)
    sizes = {f"PF{bank}": int(size, 16) for bank, size in banks}
    sizes["DF0"] = counts["FLASH_DFLASH_NUM_LOG_SECTORS"] * 0x1000
    return sizes


def load(root: Path, cache: Path, device: DeviceSources) -> Device:
    def read(stem):
        return text_lines(root / "reference", cache, stem)

    sfr, config = root / SFR / device.sfr, root / TRICORE / "_Impl" / device.sfr
    lines = read(device.manual)
    conflicts: list[str] = []
    pads: dict[str, Pad] = {}
    packages, pins = _from_illd(pads, root / TRICORE / "_PinMap" / device.sfr)
    if device.datasheet:
        documented = _from_datasheet(pads, datasheet.packages(read(device.datasheet)), conflicts)
        for package in packages:
            other = next((d for d in documented if d.name == package.name), None)
            if other is None:
                conflicts.append(f"{package.name} is in iLLD, not in the data sheet")
                continue
            if more := set(package.pads) - set(other.pads):
                conflicts.append(
                    f"{package.name}: {', '.join(sorted(more, key=natural))} in iLLD, "
                    "not in the data sheet"
                )
        packages = documented
    _from_connections(pads, lines, conflicts)
    tout, tim = _gtm(lines, pins, pads, conflicts)
    _compare(pads, device.datasheet is not None, conflicts)
    registers = (sfr / "IfxScu_regdef.h").read_text(encoding="latin-1")
    cpu = (config / f"IfxCpu_cfg_{device.sfr}.h").read_text(encoding="latin-1")
    variants = addendum.variants(read(device.addendum))
    counts = _config(config)
    return Device(
        name=device.name,
        modules=illd.modules(sfr),
        ranges=manual.address_map(lines),
        requests=illd.requests(sfr),
        pads=dict(sorted(pads.items(), key=lambda p: natural(p[0]))),
        tout=tout,
        tim=tim,
        packages=packages,
        variants=variants,
        counts=counts,
        flash=_flash(config, counts),
        lockstep={int(n) for n in re.findall(r"\bLSEN(\d)", registers)},
        core_ids=[int(n) for n in re.findall(r"IfxCpu_Id_\d = (\d)", cpu)],
        conflicts=conflicts,
    )
