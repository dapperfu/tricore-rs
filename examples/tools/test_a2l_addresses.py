"""Tests of the A2L file with addresses: what it must fill in, and what it must refuse."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import a2l_addresses  # noqa: E402

NM = "70000010 00000004 B speed\n70000014 00000001 D gain\n80000000 00000020 T main\n70000020 00000004 b twice\n70000024 00000004 b twice\n"


def measurement(name="speed", kind="ULONG", address="0x00000000", link='SYMBOL_LINK "speed" 0'):
    return f'/begin MEASUREMENT {name} "a ULONG" {kind} NO_COMPU_METHOD 0 0 0 9\n ECU_ADDRESS {address}\n {link}\n/end MEASUREMENT\n'


def parameter(kind):
    return f'/begin CHARACTERISTIC k "" VALUE 0x00000000 RL_{kind} 0 N 0 1\n SYMBOL_LINK "gain" 0\n/end CHARACTERISTIC\n'


def filled(text):
    return a2l_addresses.with_addresses(text, a2l_addresses.symbols(NM))


class Addresses(unittest.TestCase):
    def test_addresses_of_both_kinds(self):
        self.assertEqual(
            filled(measurement() + parameter("UBYTE")),
            measurement(address="0x70000010") + parameter("UBYTE").replace("0x00000000", "0x70000014"),
        )

    def test_everything_else_stays(self):
        text = "/* 0x00000000 */ /begin MODULE m /end MODULE\n"
        self.assertEqual(filled(text), text)

    def test_refused(self):
        for text, reason in [
            (measurement(link='SYMBOL_LINK "gone" 0'), "no single variable gone"),
            (measurement(link='SYMBOL_LINK "twice" 0'), "no single variable twice"),
            (measurement(link='SYMBOL_LINK "main" 0'), "no single variable main"),
            (measurement(kind="UBYTE"), "4 bytes"),
            (parameter("FLOAT32_IEEE"), "1 bytes"),
            (measurement(link=""), "SYMBOL_LINK"),
            (measurement(address="0x70000010"), "one address"),
            (measurement(kind="A_INT64"), "known type"),
        ]:
            with self.subTest(reason=reason), self.assertRaisesRegex(a2l_addresses.Mismatch, reason):
                filled(text)

    def test_include_is_relative_to_its_file(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "a").mkdir()
            (root / "a" / "x.a2l").write_text('1\n  /include "../b.aml"\n4\n')
            (root / "b.aml").write_text('2\n/include "c.aml"\n')
            (root / "c.aml").write_text("3\n")
            self.assertEqual(a2l_addresses.expand(root / "a" / "x.a2l"), "1\n2\n3\n4\n")


if __name__ == "__main__":
    unittest.main()
