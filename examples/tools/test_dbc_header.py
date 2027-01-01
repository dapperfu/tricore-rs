"""Tests of the header made from a DBC file, and of the C code that uses it.

The frames below were made with cantools 46.0.0 from the DBC files of the examples. A C program sets
the same signals through the header and Signal.h. This compares the two ways to read a DBC file.
"""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dbc_header  # noqa: E402

SHARED = Path(__file__).resolve().parent.parent / "shared"
CAN = SHARED / "can"

STATUS = {"COUNTER": 0xA5, "LED1": 1, "LED2": 0, "BUTTON1": 1, "COMMAND_COUNTER": 0x3C, "UPTIME": 0x12345678}
STATUS_FD = STATUS | {
    "TOKEN_ECHO_A": 0xDEADBEEF, "TOKEN_ECHO_B": 0x01020304, "TRANSMIT_ERRORS": 0x88, "RECEIVE_ERRORS": 0x55,
}  # fmt: skip
COMMAND_FD = {"LED2_REQUEST": 2, "TOKEN_A": 0xCAFEF00D, "TOKEN_B": 0x10203040}
FRAMES = [
    ("heartbeat", "STATUS", STATUS, "a5053c0078563412"),
    ("heartbeat", "COMMAND", {"LED2_REQUEST": 2}, "02"),
    ("heartbeat_fd", "STATUS", STATUS_FD, "a5053c0078563412efbeadde0403020188550000"),
    ("heartbeat_fd", "COMMAND", COMMAND_FD, "020000000df0feca40302010"),
]

TYPES = "typedef unsigned int uint32;\n#define IFX_INLINE static inline\n"
PROGRAM = """
#include <stdio.h>
#include "Signal.h"
#include "{name}_dbc.h"
int main(void)
{{
    uint32 data[{message}_WORDS] = {{0}};
    {sets}
    for (int i = 0; i < {length}; ++i) printf("%02x", (data[i / 4] >> (i % 4 * 8)) & 0xFF);
    return !({gets});
}}
"""


def make(text):
    return "\n".join(dbc_header.header(text, "x.dbc"))


def message(signal, length=8, more=""):
    return f"BO_ 256 M: {length} A\n SG_ {signal} B\n{more}"


class Header(unittest.TestCase):
    @unittest.skipUnless(shutil.which("cc"), "no C compiler for this computer")
    def test_same_bytes_as_cantools(self):
        for name, kind, signals, expected in FRAMES:
            with self.subTest(name=name, kind=kind), tempfile.TemporaryDirectory() as folder:
                folder = Path(folder)
                text = (CAN / name / f"{name}.dbc").read_text()
                header = "\n".join(dbc_header.header(text, f"{name}.dbc"))
                (folder / f"{name}_dbc.h").write_text(header + "\n")
                (folder / "Ifx_Types.h").write_text(TYPES)
                program = PROGRAM.format(
                    name=name, message=kind, length=len(expected) // 2,
                    sets="".join(f"Signal_set(data, {kind}_{s}, {v:#x}u);" for s, v in signals.items()),
                    gets=" && ".join(f"Signal_get(data, {kind}_{s}) == {v:#x}u" for s, v in signals.items()),
                )  # fmt: skip
                (folder / "main.c").write_text(program)
                subprocess.run(
                    ["cc", "-std=c99", "-Wall", "-Werror", "-I", folder, "-I", SHARED / "common/signal",
                     folder / "main.c", "-o", folder / "main"], check=True,
                )  # fmt: skip
                done = subprocess.run([folder / "main"], capture_output=True, text=True)
                self.assertEqual((done.stdout, done.returncode), (expected, 0))

    def test_identifier_length_cycle_and_values(self):
        text = message('State : 0|2@1+ (1,0) [0|0] ""', 8, 'BA_ "GenMsgCycleTime" BO_ 256 20;\n'
                       'VAL_ 256 State 0 "Off" 1 "Not ready" ;')  # fmt: skip
        lines = make(text).splitlines()
        for line in ("M_ID 0x100", "M_DLC 8", "M_WORDS 2", "M_CYCLE_MS 20", "M_STATE 0, 0, 2", "M_STATE_NOT_READY 1"):
            self.assertIn(f"#define {line}", lines)

    def test_length_code_of_fd(self):
        fd = 'BA_ "VFrameFormat" BO_ 256 14;'
        self.assertIn("#define M_DLC 15", make(message('S : 0|8@1+ (1,0) [0|0] ""', 64, fd)))

    def test_signed_signal_is_marked(self):
        self.assertIn("#define M_S 0, 16, 16 /* signed */", make(message('S : 16|16@1- (1,0) [0|0] ""')))
        self.assertNotIn("signed", make(message('S : 16|16@1+ (1,0) [0|0] ""')))

    def test_rejects_what_it_cannot_describe(self):
        for bad in (
            message('S : 7|8@0+ (1,0) [0|0] ""'),
            message('S : 0|8@1+ (1,5) [0|0] ""'),
            message('S : 0|8@1+ (0.3,0) [0|0] ""'),
            message('S : 28|8@1+ (1,0) [0|0] ""'),
            message('S m0 : 0|8@1+ (1,0) [0|0] ""'),
            message('S : 0|8@1+ (1,0) [0|0] ""', 12),
            message('S : 0|8@1+ (1,0) [0|0] ""').replace("256", "2147483904"),
            "",
        ):
            with self.subTest(bad=bad), self.assertRaises(dbc_header.Unsupported):
                make(bad)


if __name__ == "__main__":
    unittest.main()
