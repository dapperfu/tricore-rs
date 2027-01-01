//! The CAN interfaces of the host (SocketCAN), and which of them the board's bus is joined to.
//! `candump vcan0` then sees the frames, and an XCP master there can calibrate the program.

use sim_native::{HostCan, SocketCan};
use std::path::Path;

pub const KIND: &str = "socketcan";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CanBind {
    Off,
    Iface(String),
}

impl CanBind {
    pub fn parse(text: &str) -> Self {
        match text {
            "off" | "none" => CanBind::Off,
            name => CanBind::Iface(name.to_owned()),
        }
    }

    /// The interface to open, or why there is none.
    pub fn resolve(&self) -> Result<Option<String>, String> {
        match self {
            CanBind::Off => Ok(None),
            CanBind::Iface(name) => check(name).map(|()| Some(name.clone())),
        }
    }
}

/// The CAN interfaces on the host (ARPHRD_CAN is type 280), sorted.
pub fn ifaces() -> Vec<String> {
    let is_can = |e: &std::fs::DirEntry| {
        let kind = std::fs::read_to_string(e.path().join("type"));
        kind.is_ok_and(|t| t.trim() == "280")
    };
    let entries = std::fs::read_dir("/sys/class/net").into_iter();
    let found = entries.flatten().flatten().filter(is_can);
    let mut names: Vec<String> = found
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Whether the interface is there, or how to get it.
fn check(name: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    if name.is_empty() || name.starts_with(['-', '.']) || !name.chars().all(plain) {
        return Err(format!("`{name}` is no name of a CAN interface"));
    }
    if Path::new("/sys/class/net").join(name).exists() {
        return Ok(());
    }
    Err(format!(
        "CAN interface {name} does not exist; create it with: \
         sudo modprobe vcan && sudo ip link add dev {name} type vcan && sudo ip link set up {name}"
    ))
}

/// Opens an interface. A real bus is allowed here: only a user who names it gets it.
pub fn open(name: &str) -> Result<SocketCan, String> {
    SocketCan::open(name, HostCan::PhysicalAllowed).map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(CanBind::parse("off").resolve(), Ok(None));
        let missing = CanBind::parse("vcan987").resolve().unwrap_err();
        assert!(missing.contains("ip link add dev vcan987"), "{missing}");
        for odd in ["", "a b", "../x", "-x"] {
            assert!(
                CanBind::parse(odd)
                    .resolve()
                    .unwrap_err()
                    .contains("no name")
            );
        }
    }
}
