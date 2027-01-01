#!/usr/bin/env python3
"""Generates definitions/devices and definitions/packages.

    generate.py --sources DIR --cache DIR [--out DIR] [--check] [DEVICE ...]

DIR of --sources has `illd_release_tc3x` and `reference` (the Infineon PDF files). The text of the
PDF files is made with pdftotext and kept in the cache. --check writes nothing and fails when a
file would change.
"""

import argparse
import sys
from pathlib import Path

import emit
import merge
from sources import DEVICES, SourceError


def files(device: merge.Device, sources) -> dict[str, str]:
    name = device.name.lower()
    # The memory layout adds conflicts, so it comes before the pad file that lists them.
    out = {f"devices/{name}.toml": emit.device(device, sources)}
    out[f"devices/{name}-requests.toml"] = emit.requests(device, sources)
    out[f"devices/{name}-pads.toml"] = emit.pads(device, sources)
    for package in device.packages:
        out[f"packages/{name}-{package.name.lower()}.toml"] = emit.package(device, sources, package)
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--sources", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument(
        "--out", type=Path, default=Path(__file__).resolve().parents[2] / "definitions"
    )
    parser.add_argument("--check", action="store_true")
    parser.add_argument("device", nargs="*", default=[d.name for d in DEVICES])
    args = parser.parse_args()

    stale = []
    for name in args.device:
        sources = next((d for d in DEVICES if d.name == name), None)
        if sources is None:
            parser.error(f"unknown device {name}; known: {', '.join(d.name for d in DEVICES)}")
        device = merge.load(args.sources, args.cache, sources)
        for path, text in files(device, sources).items():
            target = args.out / path
            if target.exists() and target.read_text(encoding="utf-8") == text:
                continue
            stale.append(path)
            if not args.check:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(text, encoding="utf-8")
    for path in stale:
        print(path)
    return 1 if args.check and stale else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except SourceError as error:
        sys.exit(f"generate.py: {error}")
