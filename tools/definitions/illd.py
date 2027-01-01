"""Reads module addresses, service requests and pin maps from the iLLD headers."""

import re
from dataclasses import dataclass
from pathlib import Path

from sources import SourceError

Signal = tuple[str, str]
"""Module instance and signal name, such as ("ASCLIN0", "RXA")."""


def modules(sfr: Path) -> dict[str, int]:
    """Base address of every `MODULE_<name>`."""
    found: dict[str, int] = {}
    for path in sorted(sfr.glob("Ifx*_reg.h")):
        for m in re.finditer(
            r"#define MODULE_(\w+) .*?\*\)0x([0-9A-F]+)u\)\)", path.read_text(encoding="latin-1")
        ):
            found[m[1]] = int(m[2], 16)
    return found


@dataclass(frozen=True)
class Request:
    register: str
    """Name in the user manual, such as SRC_ASCLIN0TX."""
    index: int
    module: str
    line: str
    text: str


# Module and line of the SRC symbols that do not follow SRC_<group>_<instance>_<line>.
_ODD_REQUESTS = {
    "SRC_SBCU": ("SBCU", "SR"),
    "SRC_EBCU": ("EBCU", "SR"),
    "SRC_XBAR0": ("DOM0", "SR"),
    "SRC_MTUDONE": ("MTU", "DONE"),
    "SRC_DMUHOST": ("DMU", "HOST"),
    "SRC_DMUFSI": ("DMU", "FSI"),
    "SRC_PMSDTS": ("PMS", "DTS"),
    "SRC_SCR": ("PMS", "SCR"),
}

_REQUEST_RULES = [
    (r"SRC_GTM_(\w+)", r"GTM", r"\1"),
    (r"SRC_XBAR_XBAR(\d)_SR", r"DOM\1", r"SR"),
    (r"SRC_CERBERUS_CERBERUS_(SR\d)", r"CBS", r"\1"),
    (r"SRC_AGBT_AGBT0_SR", r"AGBT", r"SR"),
    (r"SRC_CCU6_CCU(\d)_(\w+)", r"CCU6\1", r"\2"),
    (r"SRC_SENT_SENT(\d+)_SR", r"SENT", r"SR\1"),
    (r"SRC_VADC_(\w+)_(SR\d)", r"EVADC", r"\1\2"),
    (r"SRC_DSADC_DSADC(\d+)_(SR\w)", r"EDSADC", r"CH\1\2"),
    (r"SRC_(FCE|DMA|GETH|SMU|PSI5|PSI5S|HSM|HSPDM)_\1\d_(\w+)", r"\1", r"\2"),
    (r"SRC_SCU_SCU(ERU\d)", r"SCU", r"\1"),
    (r"SRC_PMS_PMS(\d)_SR", r"PMS", r"SR\1"),
    (r"SRC_GPSR_(GPSR\d)_(SR\d)", r"INT", r"\1\2"),
    (r"SRC_(ASCLIN\d+)_(\w+)", r"\1", r"\2"),
    (r"SRC_(QSPI\d)(HC)", r"\1", r"\2"),
    (r"SRC_(?:CPU|ASCLIN|QSPI|HSCT|HSSL|I2C|MSC|GPT12|STM|SDMMC|CAN|ERAY|DAM|RIF|SPU)_([A-Z0-9]+\d)_(\w+)", r"\1", r"\2"),
]


def request_name(symbol: str) -> Signal:
    if symbol in _ODD_REQUESTS:
        return _ODD_REQUESTS[symbol]
    for pattern, module, line in _REQUEST_RULES:
        if m := re.fullmatch(pattern, symbol):
            return m.expand(module), m.expand(line)
    raise SourceError(f"no rule names the service request {symbol}")


def requests(sfr: Path) -> list[Request]:
    text = (sfr / "IfxSrc_reg.h").read_text(encoding="latin-1")
    base = modules(sfr)["SRC"]
    alias = {
        m[2]: m[1] for m in re.finditer(r"#define (SRC_\w+) \((SRC_\w+)\)", text)
    }
    found = []
    for m in re.finditer(
        r"/\*\* \\brief [0-9A-F]+, (.*?) \*/\s*#define (SRC_\w+) /.*?\*\)0x([0-9A-F]+)u\)", text
    ):
        module, line = request_name(m[2])
        index = (int(m[3], 16) - base) // 4
        found.append(Request(alias.get(m[2], m[2]), index, module, line, m[1]))
    return sorted(found, key=lambda r: r.index)


@dataclass
class PinMap:
    """What the pin map headers say about the pads of one package."""

    pads: set[str]
    outputs: set[tuple[str, int, str, str]]
    """Pad, ALT number (0 for a direct hardware output), module, signal."""
    inputs: set[tuple[str, str, str]]
    tout: dict[str, int]
    tout_select: set[tuple[int, int, str]]
    """TOUT number, TOUTSEL value, source such as TOM0_8 or ATOM1_5N."""
    tim_select: set[tuple[int, int, int, str]]
    """TIM, channel, TIMINSEL value, pad."""


_PIN = re.compile(
    r"^(?:IFX_EXTERN\s+)?(\w+) (Ifx(\w+?)_(\w+)) = \{(.*)\};", re.MULTILINE
)


def _pad(body: str) -> str | None:
    if m := re.search(r"&MODULE_P(\d+), *(\d+)", body):
        return f"P{m[1]}.{m[2]}"
    if m := re.search(r"\{NULL_PTR, *(\d+)\}", body):
        return f"AN{m[1]}"
    return None


def pin_map(folder: Path, package: str) -> PinMap:
    pins = PinMap(set(), set(), set(), {}, set(), set())
    files = sorted(folder.glob(f"Ifx*_PinMap_{folder.name}_{package}.c"))
    if not files:
        raise SourceError(f"no pin map for {package} in {folder}")
    for path in files:
        for m in _PIN.finditer(path.read_text(encoding="latin-1")):
            kind, _, _, symbol, body = m.groups()
            pad = _pad(body)
            if pad is None:
                raise SourceError(f"{path.name}: no pad in {m[0]}")
            if kind == "IfxPort_Pin":
                pins.pads.add(pad)
            elif kind in ("IfxGtm_Atom_ToutMap", "IfxGtm_Tom_ToutMap"):
                timer, channel = re.match(r"(A?TOM\d+)_(\d+N?)_", symbol).groups()
                select = ord(re.search(r"ToutSel_([a-p])", body)[1]) - ord("a")
                number = int(re.search(r"ToutSel_\w, *(\d+)", body)[1])
                pins.tout_select.add((number, select, f"{timer}_{channel}"))
                pins.tout[pad] = number
                pins.outputs.add((pad, 1, "GTM", f"TOUT{number}"))
            elif kind == "IfxGtm_Tim_TinMap":
                tim, channel = re.match(r"TIM(\d+)_(\d+)_", symbol).groups()
                select = int(re.search(r"ChXSel\)(\d+)", body)[1])
                pins.tim_select.add((int(tim), int(channel), select, pad))
            else:
                module = re.search(r"&MODULE_(\w+)", body)[1]
                signal = symbol.split("_")[0]
                if (alt := re.search(r"OutputIdx_(alt(\d)|general)", body)) :
                    pins.outputs.add((pad, int(alt[2] or 0), module, signal))
                if "RxSel" in body or kind.endswith(("_In", "_InOut")):
                    select = re.search(r"RxSel_([a-p])", body)
                    if kind.endswith("_InOut") and select:
                        # Only these symbols name an input without its letter.
                        signal += select[1].upper()
                    pins.inputs.add((pad, module, signal))
    return pins
