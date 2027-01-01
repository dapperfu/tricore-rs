"""Reads the pin tables of a data sheet: pads, pins, functions, and supply pins."""

import re
from dataclasses import dataclass, field

from sources import SourceError, is_furniture

_CTRL = r"(?:I/O|I|O[0-7]?|AI|AO|IO)"


@dataclass
class Row:
    """One function of a pad: the control column and the symbol as printed."""

    ctrl: str
    symbol: str
    text: str


@dataclass
class Entry:
    pin: str
    name: str
    buffer: str = ""
    rows: list[Row] = field(default_factory=list)


@dataclass
class Package:
    name: str
    entries: list[Entry] = field(default_factory=list)
    supply: dict[str, str] = field(default_factory=dict)
    """Pin to net, such as "B2" to "VSS"."""


def _columns(line: str) -> tuple[int, int, int] | None:
    """Start of the control, buffer and function columns from a table header."""
    m = re.match(r"^(?:Ball|Pin)\s+Symbol\s+(Ctrl\.)\s+(Buffer)\s+(Function)", line)
    return (m.start(1), m.start(2), m.start(3)) if m else None


def packages(lines: list[str]) -> list[Package]:
    """Every package section of chapter 2, up to the pad list."""
    found: list[Package] = []
    table = ""
    columns = None
    entry: Entry | None = None
    for line in lines:
        section = re.match(r"^2\.(\d)\s{2,}(\S.*)$", line)
        if section and ". . ." not in line:
            m = re.match(r"(L?FBGA|BGA|[LT]QFP)-?(\d+)", section[2])
            if not m:
                if found:
                    break
                continue
            found.append(Package(m[1] + m[2]))
            table = ""
            continue
        if not found:
            continue
        if m := re.match(r"^Table 2-\d+\s+(.*?)(?: \(cont.d\))?$", line):
            table = m[1]
            columns = None
            if "cont" not in line:
                entry = None
            continue
        if line.startswith("Note:"):
            table = ""
        if not table or is_furniture(line) or not line.strip():
            continue
        if (found_columns := _columns(line)) is not None:
            columns = found_columns
            continue
        if columns is None or re.match(r"^\s*Type$", line):
            continue
        if re.match(r"^\s+TC3\S+ Pin Definition|^\s+TC3\S+ [A-Z]{2}-Step", line) or re.match(r"^\d\) ", line):
            continue
        if table == "Supply":
            entry = _supply_row(found[-1], line, columns, entry)
        else:
            entry = _pin_row(found[-1], line, columns, entry)
    for package in found:
        for e in package.entries:
            e.buffer = re.sub(r"\s+", " ", e.buffer).strip()
    return found


def _pin_row(package: Package, line: str, columns: tuple[int, int, int], entry: Entry | None) -> Entry | None:
    ctrl_at, buffer_at, _ = columns
    m = re.match(rf"^(\S+)?\s+(\S+)(?:\s+({_CTRL})(?=\s|$))?(.*)$", line)
    if line[0] != " " and m and m[2] and m[3] and m.start(3) >= ctrl_at - 4:
        entry = Entry(m[1], m[2])
        package.entries.append(entry)
        buffer, text = _split_buffer(line, m.end(3), columns)
        entry.buffer = buffer
        entry.rows.append(Row(m[3], m[2], text))
        return entry
    if entry is None:
        return None
    m = re.match(rf"^\s+(\S+)(?:\s+({_CTRL})(?=\s|$))?", line)
    if m and m.start(1) < ctrl_at - 4:
        has_ctrl = m[2] and m.start(2) < buffer_at - 2
        ctrl = m[2] if has_ctrl else entry.rows[-1].ctrl
        buffer, text = _split_buffer(line, m.end(2) if has_ctrl else m.end(1), columns)
        entry.buffer += " " + buffer
        if not has_ctrl and not text and m[1] != "—":
            # The symbol did not fit into its column and goes on here.
            entry.rows[-1].symbol += m[1]
        else:
            entry.rows.append(Row(ctrl, m[1], text))
    elif line[0] == " ":
        buffer, text = _split_buffer(line, 0, columns)
        entry.buffer += " " + buffer
        entry.rows[-1].text += " " + text
    else:
        raise SourceError(f"{package.name}: cannot read the pin row {line!r}")
    return entry


_BUFFER_WORD = re.compile(
    r"(?:LVDS_[RT]X?|X|RGMII_In|put|R?FAST|SLOW|PU\d?|PD\d?|OD|ES\d?|VEXT|VFLEX\d?|VEVRSB|VDDM|VDDP3|VEBU|VDD|HighZ|PORST|XTAL|S|D|—|-|/|\d\)|NMI)+$"
)


def _split_buffer(line: str, begin: int, columns: tuple[int, int, int]) -> tuple[str, str]:
    """Takes the buffer type words that stand left of the function column."""
    words = []
    at = begin
    for m in re.finditer(r"\S+", line[begin:]):
        start = begin + m.start()
        if start > columns[2] - 3 or not _BUFFER_WORD.match(m[0]):
            break
        words.append(m[0])
        at = begin + m.end()
    return " ".join(words), line[at:].strip()


def _supply_row(package: Package, line: str, columns: tuple[int, int, int], entry: Entry | None) -> Entry | None:
    m = re.match(r"^(\S.*?)\s+([A-Z][A-Z0-9_]*)\s+(I|O|I/O)\s+(?:—|-|Vx)(?:\s|$)", line)
    if m:
        entry = Entry("", m[2])
        pins = m[1]
    elif entry is not None and re.match(r"^[A-Z]{1,2}\d{1,2}(,|$| )", line):
        pins = re.match(r"^((?:[A-Z]{1,2}\d{1,2},?\s?)+)", line)[1]
    else:
        return entry
    for pin in re.split(r"[,\s]+", pins.strip().rstrip(",")):
        if pin in package.supply:
            raise SourceError(f"{package.name}: supply pin {pin} is listed twice")
        package.supply[pin] = entry.name
    return entry
