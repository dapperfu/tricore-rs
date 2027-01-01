"""Tests of the check for description and build files: what it must accept, and what it must reject."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECK = Path(__file__).resolve().parent.parent / "check"

CAN = '#include "IfxCan_Can.h"\nvoid f(void) { IfxCan_Can_initModule(0, 0); }\n'
LIN = "void f(void) { IfxAsclin_Lin_initModule(0, 0); }\n"
XCP = '#include "Xcp.h"\nvoid f(void) { Xcp_Event(1); }\n'
MAIN = "void core0_main(void)\n{\n}\n"
DBC = 'VERSION ""\n\nBU_: A B\n\nBO_ 256 Status: 8 A\n'
LDF = 'LIN_description_file;\nLIN_protocol_version = "2.1";\n'
MAKE = "include example.mk\n"
CMAKE = "project(x C)\n"
LISTED = {"x/main.c": MAIN, "x/Makefile": MAKE, "x/CMakeLists.txt": CMAKE}
A2L = "ASAP2_VERSION 1 71\n/begin PROJECT P \"\"\n/end PROJECT\n"


class Check(unittest.TestCase):
    def run_check(self, files, *args):
        with tempfile.TemporaryDirectory() as root:
            for name, text in files.items():
                path = Path(root, name)
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            done = subprocess.run(
                [sys.executable, CHECK, *(args or ["x=x"])], cwd=root, capture_output=True, text=True
            )
        return done.returncode, done.stderr

    def accepts(self, files, *args):
        self.assertEqual(self.run_check(files, *args), (0, ""))

    def rejects(self, files, text, *args):
        status, message = self.run_check(files, *args)
        self.assertEqual(status, 1, message)
        self.assertIn(text, message)

    def test_description_next_to_the_source(self):
        self.accepts({"x/main.c": CAN, "x/net.dbc": DBC})
        self.accepts({"x/main.c": LIN, "x/net.ldf": LDF})
        self.accepts({"x/main.c": XCP, "x/ecu.a2l": A2L})
        self.accepts({"x/main.c": CAN + XCP, "x/net.dbc": DBC, "x/ecu.a2l": A2L})

    def test_missing_description(self):
        self.rejects({"x/main.c": CAN}, "no .dbc")
        self.rejects({"x/main.c": LIN}, "no .ldf")
        self.rejects({"x/main.c": XCP}, "no .a2l")
        self.rejects({"x/main.c": "void f(void) { CAN0_N_CCCR0.B.INIT = 1; }"}, "no .dbc")
        self.rejects({"x/main.c": CAN + XCP, "x/net.dbc": DBC}, "no .a2l")

    def test_description_of_another_bus_or_example(self):
        self.rejects({"x/main.c": CAN, "x/net.ldf": LDF}, "no .dbc")
        self.rejects({"x/main.c": CAN, "y/net.dbc": DBC}, "no .dbc")

    def test_description_without_content(self):
        self.rejects({"x/main.c": CAN, "x/net.dbc": ""}, "net.dbc has no content")
        self.rejects({"x/main.c": XCP, "x/ecu.a2l": "later\n"}, "ecu.a2l has no content")

    def test_no_bus(self):
        self.accepts({"x/main.c": MAIN})
        self.accepts({"x/main.c": "/* IfxCan_Can_initModule */\n// Xcp_Event(1)\n" + MAIN})
        self.accepts({"x/main.c": "int scan_CAN0, success_U; /* \" */ char *s = \"/*\";\n"})

    def test_comment_marks_in_strings_hide_nothing(self):
        self.rejects({"x/main.c": 'char *s = "/*";\n' + CAN}, "no .dbc")

    def test_shared_folder_counts_as_own_source(self):
        files = {"x/main.c": MAIN, "common/bus.c": CAN}
        self.rejects(files, "common/bus.c uses CAN", "x=x:common")
        self.accepts({**files, "x/net.dbc": DBC}, "x=x:common")

    def test_example_outside_the_list(self):
        new = {"new/main.c": MAIN, "new/Makefile": MAKE, "new/CMakeLists.txt": CMAKE}
        files = {**LISTED, **new}
        self.rejects(files, "new/main.c", "--root", ".", "x=x")
        self.accepts(files, "--root", ".", "x=x", "new=new")

    def test_skipped_folder(self):
        files = {**LISTED, "theirs/a/main.c": MAIN}
        self.accepts(files, "--root", ".", "--skip", "theirs", "x=x")
        self.accepts(LISTED, "--root", ".", "--skip", "theirs", "x=x")
        self.rejects({**files, "theirs2/main.c": MAIN}, "theirs2/main.c", "--root", ".", "--skip", "theirs", "x=x")
        self.rejects({"x/main.c": CAN}, "no .dbc", "--root", ".", "--skip", "x", "x=x")

    def test_missing_makefile(self):
        files = {"x/main.c": MAIN, "common/Makefile": MAKE, "common/bus.c": "int bus;\n"}
        self.rejects(files, "x: no Makefile in x", "--root", ".", "x=x:common")
        self.accepts({**files, "x/Makefile": MAKE, "x/CMakeLists.txt": CMAKE}, "--root", ".", "x=x:common")

    def test_missing_cmakelists(self):
        files = {"x/main.c": MAIN, "x/Makefile": MAKE}
        self.rejects(files, "x: no CMakeLists.txt in x", "--root", ".", "x=x")

    def test_build_folder_is_not_read(self):
        self.accepts({"x/main.c": MAIN, "x/build_tc334/CMakeFiles/bus.c": CAN})
        self.rejects({"x/main.c": CAN, "x/build_tc334/net.dbc": DBC}, "no .dbc")

    def test_makefile_of_a_vendor(self):
        files = {"theirs/x/main.c": MAIN}
        self.accepts(files, "--root", ".", "--vendor", "theirs", "x=theirs/x")
        self.rejects(files, "no Makefile", "--root", ".", "--vendor", "their", "x=theirs/x")

    def test_nothing_to_check(self):
        self.rejects({"y/main.c": MAIN}, "no folder x")
        self.rejects({"x/notes.txt": "CAN"}, "no sources")


if __name__ == "__main__":
    unittest.main()
