"""Reads the device appendix of the user manual."""

import re
from dataclasses import dataclass

from sources import SourceError, is_furniture, tables

_RANGE = re.compile(
    r"^([0-9A-F]{8})H\s+([0-9A-F]{8,9})H\s+(-|[\d.]+ [KM]?[Bb]yte)\s+(.*?)\s+(\S+)\s+(\S+)$"
)
_UNITS = {"byte": 1, "Kbyte": 1024, "Mbyte": 1024 * 1024}


@dataclass
class Range:
    start: int
    size: int
    text: str
    read: str
    write: str


def address_map(lines: list[str]) -> list[Range]:
    """Every range of the address map tables that is not reserved.

    The sizes printed in the tables are checked against the addresses.
    """
    out: list[Range] = []
    for _, title, body in tables(lines):
        if not title.startswith("Address Map as seen by"):
            continue
        open_row = False
        for line in body:
            if re.match(r"^\d+(\.\d+)* +[A-Z]", line):
                break
            m = _RANGE.match(line)
            if m:
                start, end = int(m[1], 16), int(m[2], 16)
                open_row = m[4] != "Reserved"
                if not open_row:
                    continue
                size = end - start + 1
                value, unit = m[3].split()
                if abs(float(value) - size / _UNITS[unit]) >= 0.1:
                    raise SourceError(f"range {m[1]} has {size} bytes, table says {m[3]}")
                out.append(Range(start, size, m[4], m[5], m[6]))
            elif not line.strip() or is_furniture(line):
                continue
            elif open_row and (c := re.match(r"^\s{20,}(\S.*?)(?:\s{2,}(?:ok|BE|\d+)\s+(?:ok|BE|\d+))?$", line)):
                out[-1].text += " " + c[1]
            else:
                open_row = False
    return out


@dataclass(frozen=True)
class Connection:
    signal: str
    """As printed, such as `ASCLIN0:ATX` or `G0CH0`."""
    to: bool
    peer: str
    """As printed, such as `P14.0:ALT(2)` or `INT:asclin0.TX_INT`."""
    source: str
    """Title of the table."""


def connections(lines: list[str]) -> list[Connection]:
    """All rows of the "Connections of" and "Digital Connections" tables."""
    out: list[Connection] = []
    for number, title, body in tables(lines):
        if not re.match(r"(Connections of|Digital Connections for)", title):
            continue
        signal, to, peer_at = "", False, 0
        for line in body:
            if re.match(r"^\d+(\.\d+)+ +[A-Z]", line) or re.match(r"^Table ", line):
                break
            if not line.strip() or is_furniture(line):
                continue
            m = re.match(r"^(\S.*?)\s+(from|to)\s+(\S+(?: \([^)]*\))?)", line)
            if m:
                signal, to, peer_at = m[1].replace(" ", ""), m[2] == "to", m.start(3)
                out.append(Connection(signal, to, m[3], title))
                continue
            # A further peer of the same signal stands alone in the second column.
            m = re.match(r"^\s+(\S+)", line)
            if m and signal and abs(m.start(1) - peer_at) <= 6 and ":" in m[1]:
                out.append(Connection(signal, to, m[1], title))
    return out


_SELECT_FIELD = re.compile(r"^(SEL|CH)x(?:SEL)?\s*\(x=(\d+)\)")
_SELECT_VALUE = re.compile(r"^\s{20,}([0-9A-F])H\s+(\S.*)$")


def gtm_selects(lines: list[str]) -> tuple[dict, dict]:
    """The bit field descriptions of GTM_TOUTSELn and GTM_TIMnINSEL.

    The first result has TOUT number and value as its key, the second TIM, channel and value. The
    text is the line of the value up to its end, such as `TOM0_8, Output of TOM0, channel 8`.
    Values that are missing in a field act as the last one that is there.
    """
    tout: dict[tuple[int, int], str] = {}
    tim: dict[tuple[int, int, int], str] = {}
    register, number, field = "", -1, -1
    for line in lines:
        if m := re.match(r"^GTM_(TOUTSEL|TIM)n(?:INSEL)? \(n=(\d+)\)", line):
            register, number, field = m[1], int(m[2]), -1
        elif re.match(r"^(GTM|CAN|MSC)_\w+", line) or re.match(r"^\d+\.\d+(\.\d+)* +[A-Z]", line):
            register = ""
        elif register and (m := _SELECT_FIELD.match(line)):
            field = int(m[2])
        elif register and field >= 0 and (m := _SELECT_VALUE.match(line)):
            value = int(m[1], 16)
            if register == "TIM":
                tim[number, field, value] = m[2]
            else:
                tout[number * 8 + field, value] = m[2]
    return tout, tim


def tout_source(text: str) -> str | None:
    """`TOM0_0`, or `TOM0_0N` for the inverted output; None for a reserved value."""
    found = re.findall(r"\b(A?TOM\d+)_(\d+)(_?N)?\b", text)
    if not found:
        return None
    timer, channel, inverted = found[-1]
    return f"{timer}_{channel}{'N' if inverted else ''}"
