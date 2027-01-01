"""Reads the variant tables of the data sheet addendum."""

import re
from dataclasses import dataclass

from sources import SourceError, is_furniture


@dataclass(frozen=True)
class Variant:
    name: str
    """Product name without temperature range and speed, such as TC375TP."""
    package: str
    """Such as LQFP176. The TC39x types with the ADAS pinout have `-ADAS` at the end."""
    chip_id: int
    cores: int
    checker_cores: int
    max_frequency_mhz: int
    program_flash: int


_ROWS = {
    "Package Type": r"PG-(\S+)",
    "Pinout": r"(ADAS|\w+)(?: [\d.]+ mm)?(?=\s|$)",
    "Chip ID": r"0x([0-9A-F]+)",
    "Cores / Checker Cores": r"(\d/\d)",
    "Max. Freq. (MHz)": r"(\d+)",
    "Program Flash (MB)": r"([\d.]+)",
}


def _variant(name: str, row: dict[str, str]) -> Variant:
    kind, pins = re.fullmatch(r"(\w+)-(\d+)", row["Package Type"]).groups()
    if kind == "FBGA":  # the TC389 tables of the addendum drop the L
        kind = "LFBGA"
    if kind == "QFP":
        kind = row["Pinout"]
    suffix = "-ADAS" if row["Pinout"] == "ADAS" else ""
    cores, checkers = row["Cores / Checker Cores"].split("/")
    return Variant(
        name,
        f"{kind}{pins}{suffix}",
        int(row["Chip ID"], 16),
        int(cores),
        int(checkers),
        int(row["Max. Freq. (MHz)"]),
        int(float(row["Program Flash (MB)"]) * 0x100000),
    )


def variants(lines: list[str]) -> list[Variant]:
    found: set[Variant] = set()
    names: list[str] = []
    columns: dict[str, list[str]] = {}
    row = ""
    for line in lines:
        header = re.findall(r"(TC3\d\d[A-Z]+)-\d+", line)
        if header and not re.search(r"[a-z]{3}", line):
            names = header
        elif line in _ROWS:
            row = line
        elif row and line.strip() and not line.startswith("Attention") and not is_furniture(line):
            cells = re.findall(_ROWS[row], line)
            if len(cells) != len(names):
                raise SourceError(f"{row}: {len(names)} variants, but {cells}")
            columns[row] = cells
            row = ""
            if len(columns) == len(_ROWS):
                for i, name in enumerate(names):
                    found.add(_variant(name, {k: v[i] for k, v in columns.items()}))
                columns = {}
    if not found or columns:
        raise SourceError("the variant tables are incomplete")
    return sorted(found, key=lambda v: (v.name, v.package, v.chip_id, v.max_frequency_mhz))
