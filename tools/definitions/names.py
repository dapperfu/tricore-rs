"""Translates the signal names of data sheet and manual into those of iLLD.

The module is the `MODULE_<name>` of the pin map entry, the signal the token after the first
underscore of its symbol: `IfxAsclin0_TX_P14_0_OUT` is ("ASCLIN0", "TX"), and
`IfxCan_TXD01_P14_0_OUT` with `MODULE_CAN0` is ("CAN0", "TXD01").
"""

import re

LETTERS = "ABCDEFGHIJKLMNOP"

_RULES: list[tuple[str, str, str]] = [
    (r"(ASCLIN\d+)_A(TX|RX\w)[PN]", r"\1", r"\2"),
    (r"(ASCLIN\d+)_A(CTS|RTS|RX|TX|SCLK|SLSO)(\w?)", r"\1", r"\2\3"),
    (r"(CAN\d)(\d)_RXD(\w)", r"\1", r"RXD#\2\3"),
    (r"(CAN\d)(\d)_TXD", r"\1", r"TXD#\2"),
    (r"CAN(\d)_ECTT(\d)", r"CAN\1", r"ECTT\2"),
    (r"EDSADC_EDS(\d+[NP]\w)", r"EDSADC", r"DS\1"),
    (r"EVADC_FC(\d)BFLOUT", r"EVADC", r"FC\1BFLOUT"),
    (r"SCU_EMGSTOP_PORT_(\w)", r"SCU", r"EMGSTOP\1"),
    (r"PMS_(HWCFG\d)IN", r"PMS", r"\1IN"),
    (r"PMS_PIN(\w)WKP", r"PMS", r"PIN\1WKP"),
    (r"PMS_DCDCSYNCO", r"PMS", r"DCDCSYNC"),
    (r"CCU_(\w+)", r"SCU", r"\1"),
    (r"GETH_TCTL", r"GETH", r"TXCTL"),
    (r"GETH_RCTLA", r"GETH", r"RXCTLA"),
    (r"GETH_COLA", r"GETH", r"COL"),
    (r"SDMMC0_(DAT\d|CMD)_IN", r"SDMMC0", r"\1A"),
]


def from_document(symbol: str) -> tuple[str, str]:
    """A symbol such as `ASCLIN0_ATX` as module and signal."""
    if m := re.fullmatch(r"SCU_E_REQ(\d)_(\d)", symbol):
        return "SCU", f"REQ{m[1]}{LETTERS[int(m[2])]}"
    for pattern, module, signal in _RULES:
        if m := re.fullmatch(pattern, symbol):
            found = m.expand(module)
            return found, m.expand(signal).replace("#", found[-1])
    if "_" not in symbol:
        # Debug and test pins belong to no module of iLLD.
        return "OCDS", symbol
    module, _, signal = symbol.partition("_")
    return module, signal


def from_manual(signal: str) -> tuple[str, str]:
    """A signal of a connection table, such as `ASCLIN0:ATX` or `SCU:E_REQ0(2)`."""
    module, _, name = signal.partition(":")
    name = re.sub(r"\((\d+)\)$", r"_\1" if name.startswith("E_REQ") else r"\1", name)
    return from_document(f"{module}_{name}")
