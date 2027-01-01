"""An XCP master on CAN for SIL tests with tricore-sim. It needs no CAN interface.

The simulator takes frames with their times on its command line. So a test first plans all commands,
then runs the simulation once, and then looks at the answers:

    master = Master.from_arguments()
    master.connect()
    before = master.read("gain")
    master.write("gain", 2.5)
    master.run()
    assert before.value == 1.0

Names, types and addresses come from the A2L file, so a test also proves that it fits the program.

Requirements: None
Plans: 55@plans/20270101_134256_tc375-lite-kit-examples.md
Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
"""

import re
import struct
import subprocess
import sys
from pathlib import Path

FORMATS = {"UBYTE": "B", "SBYTE": "b", "UWORD": "H", "SWORD": "h", "ULONG": "I", "SLONG": "i", "FLOAT32_IEEE": "f"}
OK, ERROR, SILENT = 0xFF, 0xFE, None
# Absolute numbers of the packets with measurements are below.
FIRST_RESPONSE = 0xFC

# A value in the A2L file, after its address is filled in.
MEASUREMENT = re.compile(r'/begin MEASUREMENT (\w+) "[^"]*" (\w+) .*?ECU_ADDRESS (0x[0-9A-F]+)', re.S)
PARAMETER = re.compile(r'/begin CHARACTERISTIC (\w+) "[^"]*" VALUE (0x[0-9A-F]+) RL_(\w+) ')
IDENTIFIER = re.compile(r"\bCAN_ID_(MASTER|SLAVE) (0x[0-9A-F]+)")
FRAME = re.compile(r"^ *([\d.]+)  can +received ([0-9A-F]+)#([0-9A-F]*)$", re.M)

# The program looks for commands every millisecond.
STEP_MS = 3


class Answer:
    """Response to one command, after the run. Without a session the program does not answer."""

    def __init__(self, time, command, decode):
        self.time, self.command, self.decode, self.data = time, command, decode, b""

    @property
    def status(self):
        return self.data[0] if self.data else SILENT

    @property
    def value(self):
        if self.status != OK:
            sys.exit(f"XCP command {self.command.hex()} at {self.time} ms: answer {self.data.hex() or 'missing'}")
        return self.decode(self.data[1:])


class Daq:
    """Measurements that the program sends by itself. `samples` has (time in ms, {name: value})."""

    def __init__(self, names, packets):
        self.names, self.packets, self.samples = names, packets, []


class Master:
    def __init__(self, simulator, program, a2l, board="KIT_A2G_TC375_LITE", rate="500k"):
        self.simulator, self.program, self.board, self.rate = simulator, program, board, rate
        text = Path(a2l).read_text(encoding="utf-8")
        self.types = {n: (int(a, 16), FORMATS[t]) for n, t, a in MEASUREMENT.findall(text)}
        self.types |= {n: (int(a, 16), FORMATS[t]) for n, a, t in PARAMETER.findall(text)}
        ids = {who: int(number, 16) for who, number in IDENTIFIER.findall(text)}
        self.command_id, self.response_id = ids["MASTER"], ids["SLAVE"]
        self.now = 20
        self.options, self.answers, self.daqs = [], [], []
        # Commands without which the rest of the test makes no sense.
        self.required = []
        # After the run: (time in ms, identifier, data) of all frames from the board.
        self.frames = []
        # After the run: all that tricore-sim wrote.
        self.output = ""

    @classmethod
    def from_arguments(cls, rate="500k"):
        """rate is that of the bus, such as 500k/2M for CAN FD. XCP itself uses classic frames."""
        if len(sys.argv) not in (4, 5):
            sys.exit(f"usage: {Path(sys.argv[0]).name} TRICORE_SIM PROGRAM.elf PROGRAM.a2l [BOARD]")
        return cls(*sys.argv[1:], rate=rate)

    def wait(self, milliseconds):
        self.now += milliseconds

    def option(self, name, value):
        """An option of tricore-sim run that acts now, such as ("--press", "BUTTON1")."""
        self.options += [name, f"{value}@{self.now}ms"]

    def press(self, button, milliseconds):
        """Presses a button now and releases it after that time."""
        self.options += ["--press", f"{button}@{self.now}ms..{self.now + milliseconds}ms"]
        self.wait(milliseconds)

    def command(self, *data, decode=None):
        answer = Answer(self.now, bytes(data), decode or (lambda data: data))
        self.option("--can-send", f"{self.command_id:03X}#{answer.command.hex()}")
        self.answers.append(answer)
        self.wait(STEP_MS)
        return answer

    def connect(self):
        return self.command(0xFF, 0)

    def disconnect(self):
        return self.command(0xFE)

    def read(self, name):
        address, kind = self.types[name]
        size = struct.calcsize(kind)
        return self.read_memory(address, size, lambda data: struct.unpack("<" + kind, data[:size])[0])

    def read_memory(self, address, size, decode=None):
        return self.command(0xF4, size, 0, 0, *struct.pack("<I", address), decode=decode)

    def write(self, name, value):
        address, kind = self.types[name]
        return self.write_memory(address, struct.pack("<" + kind, value))

    def write_memory(self, address, data):
        self.command(0xF6, 0, 0, 0, *struct.pack("<I", address))
        return self.command(0xF0, len(data), *data)

    def measure(self, names, event=0):
        """Starts one list with these values."""
        packets, free = [], []
        for name in names:
            size = struct.calcsize(self.types[name][1])
            number = next((n for n, left in enumerate(free) if left >= size), len(free))
            if number == len(free):
                packets.append([])
                free.append(7)
            packets[number].append(name)
            free[number] -= size
        first = len(self.answers)
        self.command(0xD6)
        self.command(0xD5, 0, *struct.pack("<H", 1))
        self.command(0xD4, 0, 0, 0, len(packets))
        for number, packet in enumerate(packets):
            self.command(0xD3, 0, 0, 0, number, len(packet))
        for number, packet in enumerate(packets):
            self.command(0xE2, 0, 0, 0, number, 0)
            for name in packet:
                address, kind = self.types[name]
                self.command(0xE1, 0xFF, struct.calcsize(kind), 0, *struct.pack("<I", address))
        self.command(0xE0, 0, 0, 0, *struct.pack("<H", event), 1, 0)
        self.command(0xDE, 2, 0, 0)
        self.command(0xDD, 1)
        self.required += self.answers[first:]
        self.daqs.append(Daq(names, packets))
        return self.daqs[-1]

    def stop_measuring(self):
        return self.command(0xDD, 0)

    def run(self):
        """Simulates until now, and gives each command its answer."""
        command = [self.simulator, "run", self.program, "--board", self.board, "--can-rate", self.rate]
        command += ["--time", f"{self.now}ms"]
        done = subprocess.run(command + self.options, capture_output=True, text=True, timeout=120)
        # An operating system uses class 6, the system call, all the time.
        if done.returncode or re.search(r"  trap class (?!6 )", done.stdout):
            sys.exit(f"{done.stdout}{done.stderr}tricore-sim: status {done.returncode}, or a trap")
        self.output = done.stdout
        self.frames = [(float(t) * 1000, int(i, 16), bytes.fromhex(d)) for t, i, d in FRAME.findall(done.stdout)]
        packets = [(t, data) for t, number, data in self.frames if number == self.response_id]
        # The answer to a command comes before the next command.
        for time, data in packets:
            if data[0] >= FIRST_RESPONSE:
                answer = [a for a in self.answers if a.time <= time][-1]
                if answer.data:
                    sys.exit(f"two answers to {answer.command.hex()}: {answer.data.hex()} and {data.hex()}")
                answer.data = data
        for answer in self.required:
            answer.value
        if self.daqs:
            self.sort_samples([(t, data) for t, data in packets if data[0] < FIRST_RESPONSE])

    def sort_samples(self, packets):
        """Only for one list in a run, whose packets have the numbers 0, 1 and so on."""
        (daq,) = self.daqs
        for start in range(0, len(packets), len(daq.packets)):
            group = packets[start : start + len(daq.packets)]
            if [data[0] for _, data in group] != list(range(len(daq.packets))):
                sys.exit(f"packets out of order: {[data.hex() for _, data in group]}")
            sample = {}
            for number, (_, data) in enumerate(group):
                offset = 1
                for name in daq.packets[number]:
                    kind = "<" + self.types[name][1]
                    (sample[name],) = struct.unpack_from(kind, data, offset)
                    offset += struct.calcsize(kind)
            daq.samples.append((group[0][0], sample))


class Checks:
    """Counts what holds, and reports what does not."""

    def __init__(self, name):
        self.name, self.total, self.failed = name, 0, 0

    def __call__(self, what, found, expected, tolerance=0):
        self.total += 1
        near = abs(found - expected) <= tolerance if tolerance else found == expected
        if not near:
            self.failed += 1
            print(f"failed  {self.name}: {what}: {found!r}, expected {expected!r}", file=sys.stderr)

    def finish(self):
        good = self.total - self.failed
        print(f"{'failed' if self.failed else 'ok    '}  {self.name} over XCP: {good} of {self.total} met")
        sys.exit(1 if self.failed else 0)
