#!/usr/bin/env python3
"""Write a C header with the identifiers, lengths and signal positions of a DBC file.

usage: dbc_header.py FILE.dbc

Only what the examples need is read: standard identifiers, and signals in Intel byte order that lie in
one 32-bit word. A signed signal is marked, because Signal_get does not extend its sign. Anything else
is an error, not a wrong header.
"""

import re
import sys
from decimal import Decimal
from pathlib import Path

LENGTHS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64]
MESSAGE = re.compile(r"BO_ (\d+) (\w+) ?: (\d+) \w+")
SIGNAL = re.compile(r'SG_ (\w+) (\w* ?): (\d+)\|(\d+)@([01])([+-]) \(([^,]+),([^)]+)\) \[[^]]*\] "([^"]*)"')
VALUES = re.compile(r"VAL_ (\d+) (\w+) (.*);")
CYCLE = re.compile(r'BA_ "GenMsgCycleTime" BO_ (\d+) (\d+) ?;')
FORMAT = re.compile(r'BA_ "VFrameFormat" BO_ (\d+) (\d+) ?;')


class Unsupported(Exception):
    pass


def macro(*names):
    """LED2_REQUEST from Led2Request."""
    words = (re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "_", n) for n in names)
    return re.sub(r"\W", "_", "_".join(words)).upper()


def signal_lines(message, line):
    found = SIGNAL.match(line)
    if not found:
        raise Unsupported(line)
    name, multiplex, start, length, order, sign, factor, offset, unit = found.groups()
    start, length = int(start), int(length)
    if multiplex or order != "1" or Decimal(offset) != 0:
        raise Unsupported(f"{message}.{name}: only plain Intel signals without offset")
    if start // 32 != (start + length - 1) // 32:
        raise Unsupported(f"{message}.{name}: crosses a 32-bit word")
    note = " /* signed */" if sign == "-" else ""
    yield f"#define {macro(message, name)} {start // 32}, {start % 32}, {length}{note}"
    per_unit = 1 / Decimal(factor)
    if per_unit != per_unit.to_integral_value():
        raise Unsupported(f"{message}.{name}: 1 / {factor} is not a whole number")
    if per_unit != 1:
        yield f"#define {macro(message, name)}_PER_UNIT {per_unit:f} /* {unit} */"


def header(text, source):
    """The header as a list of lines."""
    cycles = dict(CYCLE.findall(text))
    formats = dict(FORMAT.findall(text))
    values = {(i, s): re.findall(r'(\d+) "([^"]*)"', v) for i, s, v in VALUES.findall(text)}
    guard = macro(Path(source).stem, "dbc_h")
    yield f"/* Made from {Path(source).name} by dbc_header.py. Do not edit."
    yield " * A signal is its word, the bit in this word and its number of bits. */"
    yield f"#ifndef {guard}"
    yield f"#define {guard}"
    number = name = None
    for line in map(str.strip, text.splitlines()):
        if found := MESSAGE.match(line):
            number, name, length = found.group(1), found.group(2), int(found.group(3))
            if int(number) > 0x7FF:
                raise Unsupported(f"{name}: extended identifier")
            fd = formats.get(number) == "14"
            if length not in LENGTHS or (length > 8 and not fd):
                raise Unsupported(f"{name}: length {length}")
            yield ""
            yield f"#define {macro(name)}_ID 0x{int(number):X}"
            yield f"#define {macro(name)}_DLC {LENGTHS.index(length)}"
            yield f"#define {macro(name)}_WORDS {(length + 3) // 4}"
            if number in cycles:
                yield f"#define {macro(name)}_CYCLE_MS {cycles[number]}"
        elif line.startswith("SG_ "):
            yield from signal_lines(name, line)
            signal = line.split()[1]
            for value, label in values.get((number, signal), []):
                yield f"#define {macro(name, signal, label)} {value}"
    if number is None:
        raise Unsupported("no message")
    yield ""
    yield "#endif"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.split("\n\n")[1])
    path = sys.argv[1]
    try:
        print("\n".join(header(Path(path).read_text(encoding="cp1252"), path)))
    except (Unsupported, OSError) as error:
        sys.exit(f"dbc_header.py: {path}: {error}")


if __name__ == "__main__":
    main()
