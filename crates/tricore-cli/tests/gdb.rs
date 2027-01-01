//! A debugging session over TCP with a small client of the GDB remote protocol.

use sim_board::parse_frame;
use sim_native::{CanPort, HostCan, HostEvent, SocketCan};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tricore_debug::Firmware;

struct Client {
    server: Child,
    stream: TcpStream,
    firmware: Firmware,
}

/// A test that fails must not leave a server behind.
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Vec<u8> {
    let byte = |n| u8::from_str_radix(&text[n..n + 2], 16).unwrap();
    (0..text.len()).step_by(2).map(byte).collect()
}

impl Client {
    fn new(name: &str) -> Self {
        Self::with(name, &[])
    }
    fn with(name: &str, options: &[&str]) -> Self {
        let elf = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../tricore-firmware/elf/{name}.elf"));
        let firmware = Firmware::parse(&std::fs::read(&elf).unwrap()).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_tricore-sim"))
            .arg("gdb")
            .arg(&elf)
            .args(["--port", "0"])
            .args(options)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut errors = BufReader::new(server.stderr.take().unwrap());
        errors.read_line(&mut line).unwrap();
        let address = line.trim().strip_prefix("gdb: target remote ").unwrap();
        assert!(address.starts_with("127.0.0.1:"));
        let stream = TcpStream::connect(address).unwrap();
        let timeout = Some(Duration::from_secs(60));
        stream.set_read_timeout(timeout).unwrap();
        Client {
            server,
            stream,
            firmware,
        }
    }

    fn symbol(&self, name: &str) -> u32 {
        self.firmware.symbols.by_name(name).unwrap().address
    }
    fn send(&mut self, body: &str) {
        let sum = body.bytes().fold(0u8, |a, b| a.wrapping_add(b));
        let packet = format!("${body}#{sum:02x}");
        self.stream.write_all(packet.as_bytes()).unwrap();
    }
    fn byte(&mut self) -> u8 {
        let mut byte = [0];
        self.stream.read_exact(&mut byte).unwrap();
        byte[0]
    }
    /// The next packet, which is acknowledged.
    fn receive(&mut self) -> String {
        while self.byte() != b'$' {}
        let mut body = Vec::new();
        loop {
            match self.byte() {
                b'#' => break,
                byte => body.push(byte),
            }
        }
        let sum = [self.byte(), self.byte()];
        let wanted = body.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(sum, format!("{wanted:02x}").as_bytes());
        self.stream.write_all(b"+").unwrap();
        String::from_utf8(body).unwrap()
    }
    fn ask(&mut self, body: &str) -> String {
        self.send(body);
        self.receive()
    }
    /// A monitor command. Its text comes in console packets before the result.
    fn monitor(&mut self, command: &str) -> String {
        self.send(&format!("qRcmd,{}", hex(command.as_bytes())));
        let mut text = String::new();
        loop {
            let reply = self.receive();
            match reply.strip_prefix('O') {
                Some(part) if reply != "OK" => {
                    text += &String::from_utf8(unhex(part)).unwrap();
                }
                _ if reply == "OK" => return text,
                _ => return text + &String::from_utf8(unhex(&reply)).unwrap(),
            }
        }
    }
    fn pc(&mut self) -> u32 {
        // Register 36 in hexadecimal.
        let value = unhex(&self.ask("p24"));
        u32::from_le_bytes(value.try_into().unwrap())
    }
}

#[test]
fn a_session_sees_code_registers_and_pads() {
    let mut c = Client::new("button");
    assert!(c.ask("?").starts_with("T05"));
    assert_eq!(c.pc(), 0xA000_0000);

    let main = c.symbol("main");
    assert_eq!(c.ask(&format!("Z0,{main:x},2")), "OK");
    assert!(c.ask("c").starts_with("T05"));
    assert_eq!(c.pc(), main);
    let code = c.ask(&format!("m{main:x},8"));
    let expected = hex(c.firmware.image.bytes(main, 8).unwrap());
    assert_eq!(code, expected);
    assert!(c.ask("s").starts_with("T05"));
    let length = tricore_isa::length(u32::from_le_bytes(unhex(&code)[..4].try_into().unwrap()));
    assert_eq!(c.pc(), main + u32::from(length));
    assert_eq!(c.ask(&format!("z0,{main:x},2")), "OK");

    // D15 is number 15.
    assert_eq!(c.ask("Pf=78563412"), "OK");
    assert_eq!(c.ask("pf"), "78563412");

    let level = c.symbol("button_level");
    assert_eq!(c.ask(&format!("Z2,{level:x},4")), "OK");
    let stop = c.ask("c");
    assert!(stop.contains(&format!("watch:{level:x}")), "{stop}");
    assert_eq!(c.ask(&format!("m{level:x},4")), "01000000");
    assert_eq!(c.ask(&format!("z2,{level:x},4")), "OK");

    assert_eq!(c.monitor("press BUTTON1"), "");
    c.send("c");
    std::thread::sleep(Duration::from_millis(200));
    c.stream.write_all(&[3]).unwrap();
    assert!(c.receive().starts_with("T02"));
    assert!(c.monitor("leds").contains("LED2 on (P00.6)"));
    assert!(c.monitor("pads P00.7").contains("BUTTON1"));
    assert_eq!(c.ask(&format!("m{level:x},4")), "00000000");

    c.send("k");
    assert!(c.server.wait().unwrap().success());
}

#[test]
fn a_lost_connection_ends_the_server() {
    let mut c = Client::new("blinky");
    assert!(c.ask("?").starts_with("T05"));
    c.send("c");
    c.stream.shutdown(std::net::Shutdown::Both).unwrap();
    assert!(c.server.wait().unwrap().success());
}

/// Says that a test did not run. The test harness would hide `eprintln!`.
fn skip(e: &std::io::Error) {
    let _ = writeln!(std::io::stderr(), "NOT RUN: {e}");
}

/// The frame leaves while GDB lets the program run, and not before.
#[test]
fn a_debugged_program_reaches_the_host_bus() {
    let port = SocketCan::open("vcan1", HostCan::VirtualOnly);
    let mut port = match port {
        Ok(port) => port,
        Err(e) => return skip(&e),
    };
    let wanted = parse_frame("777#1AC0CAC011BA5EBA").unwrap();
    let mut seen = || {
        let mut count = 0;
        while let Some(event) = port.receive().unwrap() {
            count += usize::from(event == HostEvent::Frame(wanted));
        }
        count
    };
    let options = [
        "--can=CAN=vcan1",
        "--unplug=USB_UART",
        "--transceiver=P14.0,P14.1",
    ];
    let mut c = Client::with("can_pads", &options);
    assert!(c.ask("?").starts_with("T05"));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(seen(), 0);
    c.send("c");
    std::thread::sleep(Duration::from_millis(300));
    c.stream.write_all(&[3]).unwrap();
    assert!(c.receive().starts_with("T02"));
    assert_eq!(seen(), 1);
    c.send("k");
    assert!(c.server.wait().unwrap().success());
}
