"""Finds the reference documents and gives their text, page by page furniture removed."""

import re
import subprocess
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class DeviceSources:
    name: str
    sfr: str
    """Folder below `Infra/Sfr` and `_PinMap` of iLLD."""
    manual: str
    datasheet: str | None
    addendum: str


DEVICES = [
    DeviceSources(
        "TC33x",
        "TC33x",
        "infineon-tc33x-tc32x-aa-step-usermanual-en",
        "infineon-tc33x-tc32x-aa-step-datasheet-datasheet-en",
        "infineon-tc33x-tc32x-aa-step-addendum-datasheet-en",
    ),
    DeviceSources(
        "TC36x",
        "TC36x",
        "infineon-aurix-tc36x-usermanual-en",
        "infineon-sak-tc36xdp-datasheet-en",
        "infineon-aurix-tc36x-addendum-datasheet-en",
    ),
    DeviceSources(
        "TC37x",
        "TC37x",
        "infineon-aurix-tc37x-usermanual-en",
        "infineon-sak-tc37x-datasheet-en",
        "infineon-aurix-tc37x-addendum-datasheet-en",
    ),
    DeviceSources(
        "TC38x",
        "TC38x",
        "infineon-aurix-tc38x-usermanual-en",
        "infineon-tc38x-datasheet-en",
        "infineon-tc38x-addendum-datasheet-en",
    ),
    DeviceSources(
        "TC39x",
        "TC39xB",
        "infineon-aurix-tc39x-usermanual-en",
        None,
        "infineon-tc39x-bd-step-datasheet-addendum-datasheet-en",
    ),
]


class SourceError(Exception):
    """A document does not look as the parser expects."""


def text_lines(references: Path, cache: Path, stem: str) -> list[str]:
    """Text of a PDF from `pdftotext -layout`, kept in `cache` between runs."""
    out = cache / f"{stem}.txt"
    if not out.exists():
        cache.mkdir(parents=True, exist_ok=True)
        pdf = references / f"{stem}.pdf"
        subprocess.run(
            ["pdftotext", "-layout", str(pdf), str(out)], check=True, stderr=subprocess.DEVNULL
        )
    text = out.read_text(encoding="utf-8", errors="replace")
    return [line.rstrip() for line in text.replace("\f", "\n").split("\n")]


_TABLE = re.compile(r"^\s?Table\s+(\d+(?:-\d+)?)\s+(.*?)\s*$")


def tables(lines: list[str]) -> list[tuple[str, str, list[str]]]:
    """Splits a document into tables: number, title and lines.

    A table ends at the next table. Its repeated captions ("cont'd") are joined.
    """
    found: list[tuple[str, str, list[str]]] = []
    index: dict[str, int] = {}
    current = 0
    for line in lines:
        m = _TABLE.match(line)
        if m and not re.search(r"\. ?\. ?\.", line):
            number, title = m.groups()
            continued = re.search(r"\(cont.d\)$", title)
            if continued and number in index:
                current = index[number]
                found[current][2].append("")
                continue
            current = index[number] = len(found)
            found.append((number, title, []))
        elif found:
            found[current][2].append(line)
    return found


def is_furniture(line: str) -> bool:
    """Page headers and footers, which pdftotext leaves between table rows."""
    return bool(
        re.search(r"OPEN MARKET VERSION|^User.s Manual|^Data Sheet |^AURIX|AA-Step$", line)
    )
