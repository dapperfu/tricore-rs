use proptest::prelude::*;
use std::collections::BTreeMap;
use tricore_debug::gdb::*;

const RAM: u32 = 0x7000_0000;
const PC: Register = Register::Csfr(0xFE08);

/// Two cores that execute 2-byte instructions without effect, one in turn. Core 1 starts at
/// 0x80001000. Watchpoints are hit by `touch`.
#[derive(Default)]
struct Fake {
    registers: [BTreeMap<Register, u32>; 2],
    ram: Vec<u8>,
    breaks: Vec<(BreakKind, u32, u32)>,
    slices: u32,
    resets: u32,
    touch: Option<u32>,
    fault: bool,
}

impl Fake {
    fn new() -> Self {
        let mut t = Fake {
            ram: (0..=255).collect(),
            ..Fake::default()
        };
        for core in 0..2 {
            for i in 0..16 {
                let r = &mut t.registers[core];
                r.insert(Register::D(i), 0xD0 + u32::from(i));
                r.insert(Register::A(i), 0xA0 + u32::from(i));
            }
            t.registers[core].insert(PC, 0x8000_0000 + 0x1000 * core as u32);
        }
        t
    }
    fn pc(&mut self, core: usize) -> &mut u32 {
        self.registers[core].get_mut(&PC).unwrap()
    }
}

impl Target for Fake {
    fn cores(&self) -> usize {
        2
    }
    fn core_name(&self, core: usize) -> String {
        format!("CPU{core}")
    }
    fn read_register(&self, core: usize, register: Register) -> Option<u32> {
        self.registers[core].get(&register).copied()
    }
    fn write_register(&mut self, core: usize, r: Register, value: u32) -> Result<(), TargetError> {
        match self.registers[core].get_mut(&r) {
            Some(v) => *v = value,
            None => return Err(TargetError::unsupported("not modeled")),
        }
        Ok(())
    }
    fn read_memory(&self, _: usize, address: u32, out: &mut [u8]) -> usize {
        let from = address.wrapping_sub(RAM) as usize;
        let data = self.ram.get(from..).unwrap_or(&[]);
        let n = data.len().min(out.len());
        out[..n].copy_from_slice(&data[..n]);
        n
    }
    fn write_memory(&mut self, _: usize, address: u32, data: &[u8]) -> Result<(), TargetError> {
        let from = address.wrapping_sub(RAM) as usize;
        let to = from + data.len();
        let place = self.ram.get_mut(from..to);
        place
            .ok_or_else(|| TargetError::new(14, "no memory"))?
            .copy_from_slice(data);
        Ok(())
    }
    fn set_breakpoint(&mut self, k: BreakKind, address: u32, len: u32) -> Result<(), TargetError> {
        self.breaks.push((k, address, len));
        Ok(())
    }
    fn clear_breakpoint(&mut self, k: BreakKind, a: u32, len: u32) -> Result<(), TargetError> {
        self.breaks.retain(|b| *b != (k, a, len));
        Ok(())
    }
    fn run(&mut self, resume: Resume, first: bool) -> Result<Option<Stop>, TargetError> {
        self.slices += 1;
        if self.fault {
            return Err(TargetError::unsupported("SCU_X is not modeled"));
        }
        for i in 0..8 {
            for core in 0..2 {
                let at = (BreakKind::Execute, *self.pc(core));
                let hit = self.breaks.iter().any(|b| (b.0, b.1) == at);
                if hit && !(first && i == 0) {
                    return Ok(Some(Stop::Breakpoint { core }));
                }
                *self.pc(core) += 2;
                if let Some(address) = self.touch.take() {
                    let kind = BreakKind::Write;
                    return Ok(Some(Stop::Watchpoint {
                        core,
                        address,
                        kind,
                    }));
                }
                if resume == Resume::Step(core) {
                    return Ok(Some(Stop::Stepped { core }));
                }
            }
        }
        Ok(None)
    }
    fn reset(&mut self) -> Result<(), TargetError> {
        self.resets += 1;
        Ok(())
    }
    fn monitor(&mut self, core: usize, command: &str) -> Result<String, TargetError> {
        match command {
            "pads" => Ok(format!("core {core}: P00.5 high\n")),
            _ => Err(TargetError::invalid("unknown command")),
        }
    }
}

fn frame(body: &str) -> Vec<u8> {
    let sum = body.bytes().fold(0u8, |s, b| s.wrapping_add(b));
    format!("${body}#{sum:02x}").into_bytes()
}

struct Session {
    stub: GdbStub,
    target: Fake,
}

impl Session {
    fn new() -> Self {
        Session {
            stub: GdbStub::new(),
            target: Fake::new(),
        }
    }
    /// Sends a packet, runs until the next stop, and returns the packet bodies that came back.
    /// Each body is checked against its checksum and the packet must be acknowledged.
    fn ask(&mut self, body: &str) -> Vec<String> {
        let mut out = self.stub.receive(&mut self.target, &frame(body));
        assert_eq!(out.remove(0), b'+');
        for _ in 0..100 {
            out.extend(self.stub.poll(&mut self.target));
        }
        bodies(&out)
    }
    fn one(&mut self, body: &str) -> String {
        let all = self.ask(body);
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }
}

fn bodies(mut out: &[u8]) -> Vec<String> {
    let mut all = vec![];
    while let Some((b'$', rest)) = out.split_first() {
        let end = rest.iter().position(|b| *b == b'#').unwrap();
        let body = String::from_utf8(rest[..end].to_vec()).unwrap();
        assert_eq!(out[..end + 4], frame(&body));
        all.push(body);
        out = &out[end + 4..];
    }
    assert!(out.is_empty());
    all
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_session_starts() {
    let mut s = Session::new();
    let features = s.one("qSupported:multiprocess+;swbreak+;hwbreak+");
    for f in [
        "QStartNoAckMode+",
        "qXfer:features:read+",
        "vContSupported+",
        "swbreak+",
    ] {
        assert!(features.split(';').any(|x| x == f), "{f}");
    }
    assert_eq!(s.one("vMustReplyEmpty"), "");
    assert_eq!(s.one("qAttached"), "1");
    assert_eq!(s.one("qC"), "QC1");
    assert_eq!(s.one("qfThreadInfo"), "m1,2");
    assert_eq!(s.one("qsThreadInfo"), "l");
    assert_eq!(s.one("qThreadExtraInfo,2"), hex("CPU1"));
    assert_eq!(s.one("?"), "T0524:00000080;thread:1;");
    assert_eq!(s.one("vCont?"), "vCont;c;C;s;S");
    assert_eq!(s.one("T2"), "OK");
    // ESRCH.
    assert_eq!(s.one("T3"), "E03");
    assert!(
        s.one("qXfer:threads:read::0,1000")
            .contains("<thread id=\"2\" name=\"CPU1\"/>")
    );
}

#[test]
fn the_target_description_names_all_registers() {
    let mut s = Session::new();
    let mut xml = String::new();
    loop {
        let part = s.one(&format!(
            "qXfer:features:read:target.xml:{:x},200",
            xml.len()
        ));
        xml += &part[1..];
        match &part[..1] {
            "m" => assert_eq!(part.len(), 0x201),
            mark => {
                assert_eq!(mark, "l");
                break;
            }
        }
    }
    let numbered: Vec<&str> = xml
        .split("<reg name=\"")
        .skip(1)
        .map(|r| r.split('"').next().unwrap())
        .collect();
    assert_eq!(numbered[0], "d0");
    assert_eq!(numbered[16], "a0");
    assert_eq!(
        numbered[32..44],
        [
            "lcx", "fcx", "pcxi", "psw", "pc", "icr", "isp", "btv", "biv", "syscon", "pmucon0",
            "dmucon"
        ]
    );
    for (i, _) in numbered.iter().enumerate() {
        assert_eq!(xml.matches(&format!("regnum=\"{i}\"")).count(), 1);
    }
    assert!(xml.ends_with("</feature>\n</target>\n"));
    assert_eq!(s.one("qXfer:features:read:other.xml:0,10"), "E02");
}

#[test]
fn registers() {
    let mut s = Session::new();
    let g = s.one("g");
    assert_eq!(g.len(), 44 * 8);
    assert_eq!(g[..16], *"d0000000d1000000");
    assert_eq!(g[16 * 8..17 * 8], *"a0000000");
    assert_eq!(g[36 * 8..37 * 8], *"00000080");
    // Not modeled by the fake device.
    assert_eq!(g[32 * 8..33 * 8], *"xxxxxxxx");

    assert_eq!(s.one("P1=78563412"), "OK");
    assert_eq!(s.target.registers[0][&Register::D(1)], 0x1234_5678);
    assert_eq!(s.one("p1"), "78563412");
    assert_eq!(s.one("p2a"), "xxxxxxxx");
    assert_eq!(s.one("p100"), "E16");
    assert_eq!(s.one("P2a=00000000"), "E16");
    assert_eq!(s.one("P20=00000000"), "E5f");
    assert_eq!(s.one("P1=00"), "E16");

    // All registers of core 1. Registers without a value are skipped.
    assert_eq!(s.one("Hg2"), "OK");
    let g = s.one("g").replace('x', "0");
    let changed = format!("G01020304{}", &g[8..]);
    assert_eq!(s.one(&changed), "OK");
    assert_eq!(s.target.registers[1][&Register::D(0)], 0x0403_0201);
    assert_eq!(s.target.registers[0][&Register::D(0)], 0xD0);
    assert_eq!(s.one("G00"), "E16");
}

#[test]
fn memory() {
    let mut s = Session::new();
    assert_eq!(s.one("m70000010,4"), "10111213");
    // A read past the end returns what exists.
    assert_eq!(s.one("m700000fe,10"), "feff");
    assert_eq!(s.one("m0,4"), "E0e");
    assert_eq!(s.one("mffffffff,2"), "E0e");
    assert_eq!(s.one("M70000000,2:abcd"), "OK");
    assert_eq!(s.target.ram[..3], [0xAB, 0xCD, 2]);
    assert_eq!(s.one("M70000000,3:abcd"), "E16");
    assert_eq!(s.one("M0,1:00"), "E0e");
    assert_eq!(s.one("X70000000,0:"), "OK");
    // 0x7D 0x03 stands for '#'.
    assert_eq!(s.one("X70000001,2:}\x03*"), "OK");
    assert_eq!(s.target.ram[..3], [0xAB, b'#', b'*']);
}

#[test]
fn breakpoints_and_steps() {
    let mut s = Session::new();
    s.one("qSupported:swbreak+;hwbreak+");
    assert_eq!(s.one("Z0,80000006,2"), "OK");
    assert_eq!(s.one("Z0,80000006,2"), "OK");
    assert_eq!(s.target.breaks.len(), 1);
    assert_eq!(s.one("vCont;c"), "T05swbreak:;24:06000080;thread:1;");
    // It continues from the breakpoint and interrupts nothing by itself.
    assert_eq!(s.one("s"), "T0524:08000080;thread:1;");
    // Core 1 had executed three instructions when core 0 stopped.
    assert_eq!(s.one("vCont;s:2;c"), "T0524:08100080;thread:2;");
    // Another core at a hardware breakpoint.
    assert_eq!(s.one("Z1,80001020,4"), "OK");
    assert_eq!(s.one("c"), "T05hwbreak:;24:20100080;thread:2;");
    assert_eq!(s.one("?"), "T05hwbreak:;24:20100080;thread:2;");
    assert_eq!(s.one("qC"), "QC2");
    assert_eq!(s.one("z0,80000006,2"), "OK");
    assert_eq!(s.one("z1,80001020,4"), "OK");
    assert_eq!(s.one("z1,80001020,4"), "OK");
    assert!(s.target.breaks.is_empty());
    assert_eq!(s.one("Z0,80000000,3"), "E16");
    assert_eq!(s.one("Z5,80000000,2"), "");
    // `s` with an address.
    assert_eq!(s.one("s80000100"), "T0524:02010080;thread:2;");
}

#[test]
fn watchpoints() {
    let mut s = Session::new();
    for (packet, kind) in [
        ("2", BreakKind::Write),
        ("3", BreakKind::Read),
        ("4", BreakKind::Access),
    ] {
        assert_eq!(s.one(&format!("Z{packet},70000010,8")), "OK");
        assert_eq!(s.target.breaks.pop(), Some((kind, 0x7000_0010, 8)));
    }
    s.target.touch = Some(0x7000_0014);
    assert_eq!(s.one("c"), "T05watch:70000014;24:02000080;thread:1;");
}

#[test]
fn an_interrupt_stops_a_running_program() {
    let mut s = Session::new();
    assert!(s.ask("c").is_empty());
    assert_eq!(s.stub.status(), Status::Running);
    // A packet that arrives now is answered after the stop.
    let out = s.stub.receive(&mut s.target, &frame("qC"));
    assert_eq!(out, b"+");
    let out = s.stub.receive(&mut s.target, b"\x03");
    let all = bodies(&out);
    assert!(all[0].starts_with("T02"), "{all:?}");
    assert_eq!(all[1], "QC1");
    assert_eq!(s.stub.status(), Status::Stopped);
    // Too late.
    assert!(s.stub.receive(&mut s.target, b"\x03").is_empty());
    let slices = s.target.slices;
    assert!(s.stub.poll(&mut s.target).is_empty());
    assert_eq!(s.target.slices, slices);
}

#[test]
fn a_fault_is_explained() {
    let mut s = Session::new();
    s.target.fault = true;
    let all = s.ask("c");
    let message = hex("The simulation stopped: SCU_X is not modeled\n");
    assert_eq!(all[0], format!("O{message}"));
    assert_eq!(all[1], "T0624:00000080;thread:1;");
}

#[test]
fn a_held_core_is_announced_once() {
    let mut s = Session::new();
    let all = s.ask("vCont;s:1");
    assert!(all[0].starts_with('O'));
    assert_eq!(all[1], "T0524:02000080;thread:1;");
    assert_eq!(s.ask("vCont;s:1").len(), 1);
}

#[test]
fn monitor_commands() {
    let mut s = Session::new();
    let all = s.ask(&format!("qRcmd,{}", hex("pads")));
    assert_eq!(
        all,
        [format!("O{}", hex("core 0: P00.5 high\n")), "OK".into()]
    );
    assert_eq!(s.one(&format!("qRcmd,{}", hex("nonsense"))), "E16");
    s.one("qSupported:error-message+");
    assert_eq!(
        s.one(&format!("qRcmd,{}", hex("nonsense"))),
        "E.unknown command"
    );
    assert_eq!(s.ask(&format!("qRcmd,{}", hex("reset"))).len(), 2);
    assert!(s.ask("R00").is_empty());
    assert_eq!(s.target.resets, 2);
}

#[test]
fn acknowledgments() {
    let mut s = Session::new();
    let t = &mut s.target;
    assert_eq!(s.stub.receive(t, b"$qC#00"), b"-");
    let reply = s.stub.receive(t, &frame("qC"));
    assert_eq!(s.stub.receive(t, b"-"), reply[1..]);
    assert!(s.stub.receive(t, b"+").is_empty());
    assert_eq!(s.stub.receive(t, &frame("QStartNoAckMode")), b"+$OK#9a");
    assert_eq!(s.stub.receive(t, b"$qC#00"), frame("QC1"));
    assert!(s.stub.receive(t, b"-").is_empty());
}

#[test]
fn leaving_removes_breakpoints() {
    for (packet, status, reply) in [
        ("D", Status::Detached, Some("OK")),
        ("k", Status::Killed, None),
        ("vKill;1", Status::Killed, Some("OK")),
    ] {
        let mut s = Session::new();
        s.one("Z0,80000006,2");
        s.one("Z2,70000000,4");
        assert_eq!(s.ask(packet), reply.as_slice());
        assert_eq!(s.stub.status(), status);
        assert!(s.target.breaks.is_empty());
        assert!(s.stub.receive(&mut s.target, &frame("g")).is_empty());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn arbitrary_packets_do_not_panic(
        packets in prop::collection::vec(
            (
                prop::sample::select(vec![
                    "", "?", "g", "G", "p", "P", "m", "M", "X", "c", "s", "C", "S", "Z0,", "z1,",
                    "Z2,", "Hg", "Hc", "T", "R", "vCont", "vCont;", "q", "qRcmd,", "qXfer:",
                    "qXfer:features:read:target.xml:", "qThreadExtraInfo,", "qSupported:", "Q",
                ]),
                "[0-9a-f,;:=\\-+csCS*}]{0,20}",
            ),
            1..6,
        ),
        noise in prop::collection::vec(any::<u8>(), 0..40),
    ) {
        let mut s = Session::new();
        for (head, tail) in packets {
            s.stub.receive(&mut s.target, &frame(&format!("{head}{tail}")));
            s.stub.poll(&mut s.target);
            s.stub.receive(&mut s.target, b"\x03");
        }
        s.stub.receive(&mut s.target, &noise);
    }
}
