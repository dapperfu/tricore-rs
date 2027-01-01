#!/usr/bin/env python3
"""Write an A2L file with the addresses of a program, and with the files that it includes.

usage: nm -S PROGRAM.elf | a2l_addresses.py FILE.a2l

Every measurement and characteristic needs a SYMBOL_LINK and the address 0x00000000. A symbol that is
missing, or that has another size than the A2L file says, is an error.

Requirements: None
Plans: 55@plans/20270101_134256_tc375-lite-kit-examples.md
"""

import re
import sys
from pathlib import Path

SIZES = {"UBYTE": 1, "SBYTE": 1, "UWORD": 2, "SWORD": 2, "ULONG": 4, "SLONG": 4, "FLOAT32_IEEE": 4}
INCLUDE = re.compile(r'[ \t]*/include "([^"]+)"[ \t]*\n')
VALUE = re.compile(r"/begin (MEASUREMENT|CHARACTERISTIC) (\w+) .*?/end \1", re.S)
LINK = re.compile(r'SYMBOL_LINK "(\w+)" 0\b')
TYPE = re.compile(r"\b(?:RL_)?(" + "|".join(SIZES) + r")\b")
SYMBOL = re.compile(r"([0-9a-f]{8}) ([0-9a-f]{8}) [bBdD] (\w+)")
EMPTY = "0x00000000"


class Mismatch(Exception):
    pass


def expand(path):
    """The text of a file, with the included files in place of the include lines."""
    path = Path(path)
    return INCLUDE.sub(lambda found: expand(path.parent / found.group(1)), path.read_text(encoding="utf-8"))


def symbols(listing):
    """Address and size of each variable, from the output of nm -S."""
    found = {}
    for address, size, name in SYMBOL.findall(listing):
        if name in found:
            # Two static variables with one name. None of them can be meant for sure.
            found[name] = None
        else:
            found[name] = int(address, 16), int(size, 16)
    return found


def with_addresses(text, variables):
    def fill(block):
        name = block.group(2)
        link, kind = LINK.search(block.group()), TYPE.search(re.sub(r'"[^"]*"', "", block.group()))
        if not link or not kind or block.group().count(EMPTY) != 1:
            raise Mismatch(f"{name} needs one SYMBOL_LINK, a known type and one address {EMPTY}")
        variable = variables.get(link.group(1))
        if variable is None:
            raise Mismatch(f"{name}: the program has no single variable {link.group(1)}")
        address, size = variable
        if size != SIZES[kind.group(1)]:
            raise Mismatch(f"{name}: {kind.group(1)} is not the type of a variable with {size} bytes")
        return block.group().replace(EMPTY, f"0x{address:08X}")

    return VALUE.sub(fill, text)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__.split("\n\n")[1])
    try:
        sys.stdout.write(with_addresses(expand(sys.argv[1]), symbols(sys.stdin.read())))
    except (Mismatch, OSError) as error:
        sys.exit(f"a2l_addresses.py: {sys.argv[1]}: {error}")


if __name__ == "__main__":
    main()
