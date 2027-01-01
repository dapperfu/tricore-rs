//! A CAN interface of the host.

/// Which host interfaces may be opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostCan {
    /// Only `vcan` and `vxcan` interfaces.
    #[default]
    VirtualOnly,
    /// Also real buses. Frames then reach real hardware.
    PhysicalAllowed,
}

#[cfg(target_os = "linux")]
pub use linux::SocketCan;
#[cfg(not(target_os = "linux"))]
pub use other::SocketCan;

#[cfg(target_os = "linux")]
mod linux {
    use super::HostCan;
    use crate::bridge::{CanPort, HostEvent};
    use nix::errno::Errno;
    use nix::sys::socket::{ControlMessageOwned, MsgFlags, recvmsg, setsockopt, sockopt::RxqOvfl};
    use sim_board::{CanFormat, CanFrame, fd_len};
    use socketcan::{
        CanAnyFrame, CanDataFrame, CanFdFrame, CanFdSocket, CanRemoteFrame, EmbeddedFrame,
        ExtendedId, Id, Socket, SocketOptions, StandardId,
    };
    use std::io::{self, ErrorKind, IoSliceMut};
    use std::os::fd::AsRawFd;
    use std::path::Path;

    /// A raw socket on one host CAN interface.
    ///
    /// Reference: Linux kernel documentation, networking/can.rst, for the frame layout and the
    /// error frames
    pub struct SocketCan {
        pub(super) socket: CanFdSocket,
        /// Frames that the kernel dropped since the socket exists.
        lost: u32,
        /// The frame that came with the news of a loss.
        next: Option<HostEvent>,
    }

    fn attribute(interface: &str, name: &str) -> Option<String> {
        let path = Path::new("/sys/class/net").join(interface).join(name);
        let text = std::fs::read_to_string(path).ok()?;
        Some(text.trim().to_owned())
    }

    /// True for `vcan` and `vxcan`. Everything that is not clearly virtual counts as physical. A
    /// serial adapter can appear under `virtual` too, hence the name check.
    pub(super) fn is_virtual(interface: &str) -> bool {
        let link = Path::new("/sys/class/net").join(interface);
        let known = interface.starts_with("vcan") || interface.starts_with("vxcan");
        known
            && std::fs::canonicalize(&link).is_ok_and(|p| p.starts_with("/sys/devices/virtual/net"))
            && !link.join("device").exists()
    }

    fn is_up(interface: &str) -> bool {
        // IFF_UP, linux/if.h
        attribute(interface, "flags")
            .and_then(|t| u32::from_str_radix(t.trim_start_matches("0x"), 16).ok())
            .is_some_and(|flags| flags & 1 != 0)
    }

    fn is_can(interface: &str) -> bool {
        // ARPHRD_CAN, linux/if_arp.h
        attribute(interface, "type").is_some_and(|t| t == "280")
    }

    impl SocketCan {
        /// Opens an existing interface. Never creates or configures one.
        ///
        /// The kind of the error tells what is wrong: `NotFound` without the interface,
        /// `NetworkDown` when it is down, and `PermissionDenied` for a real bus without permission.
        pub fn open(interface: &str, allow: HostCan) -> io::Result<Self> {
            let refuse = |kind, text: &str| {
                let text = format!("CAN interface '{interface}' {text}");
                Err(io::Error::new(kind, text))
            };
            if interface.is_empty() || interface.contains(['/', '.']) || !is_can(interface) {
                return refuse(ErrorKind::NotFound, "does not exist");
            }
            if allow == HostCan::VirtualOnly && !is_virtual(interface) {
                return refuse(
                    ErrorKind::PermissionDenied,
                    "can reach real hardware, which needs an explicit option",
                );
            }
            if !is_up(interface) {
                return refuse(ErrorKind::NetworkDown, "is down");
            }
            let socket = CanFdSocket::open(interface)?;
            socket.set_nonblocking(true)?;
            // Bus-off and other states of a real controller arrive as error frames.
            socket.set_error_filter_accept_all()?;
            setsockopt(&socket, RxqOvfl, &1)?;
            Ok(SocketCan {
                socket,
                lost: 0,
                next: None,
            })
        }
    }

    const EXTENDED: u32 = 0x8000_0000;
    const REMOTE: u32 = 0x4000_0000;
    const ERROR: u32 = 0x2000_0000;
    const HEADER: usize = 8;
    /// Size of `struct can_frame`.
    const CLASSIC: usize = 16;
    /// Size of `struct canfd_frame`.
    const FLEXIBLE: usize = 72;

    /// Reads what the kernel delivers. `None` for something else than a frame.
    pub(super) fn from_host(bytes: &[u8]) -> Option<HostEvent> {
        let (id, rest) = bytes.split_first_chunk::<4>()?;
        let id = u32::from_ne_bytes(*id);
        let (len, flags) = (usize::from(*rest.first()?), *rest.get(1)?);
        let data = bytes.get(HEADER..)?.get(..len)?;
        if id & ERROR != 0 {
            return Some(HostEvent::Problem(problem(id)));
        }
        let format = match bytes.len() {
            CLASSIC => CanFormat::Classic,
            FLEXIBLE => CanFormat::Fd {
                iso: true,
                brs: flags & 1 != 0,
                esi: flags & 2 != 0,
            },
            _ => return None,
        };
        let extended = id & EXTENDED != 0;
        let id = id & if extended { 0x1FFF_FFFF } else { 0x7FF };
        // A virtual interface passes lengths that no length code has. A controller would send the
        // next longer frame.
        let full = (0..16).map(fd_len).find(|n| *n >= len)?;
        let mut padded = [0; 64];
        padded.get_mut(..len)?.copy_from_slice(data);
        let mut frame = CanFrame::new(id, extended, format, padded.get(..full)?)?;
        frame.remote = id_flag(bytes, REMOTE) && format == CanFormat::Classic;
        Some(HostEvent::Frame(frame))
    }

    fn id_flag(bytes: &[u8], flag: u32) -> bool {
        let id = bytes.first_chunk::<4>().map(|b| u32::from_ne_bytes(*b));
        id.is_some_and(|id| id & flag != 0)
    }

    /// Reference: linux/can/error.h
    fn problem(id: u32) -> String {
        let classes = [
            (1, "transmit timeout"),
            (2, "lost arbitration"),
            (4, "controller problem"),
            (8, "protocol violation"),
            (0x10, "transceiver problem"),
            (0x20, "no acknowledge"),
            (0x40, "bus-off"),
            (0x80, "bus error"),
            (0x100, "controller restarted"),
        ];
        let found = classes.iter().filter(|(bit, _)| id & bit != 0);
        let found: Vec<_> = found.map(|(_, text)| *text).collect();
        format!("the host interface reports: {}", found.join(", "))
    }

    /// A length code above 8 of a classic frame is sent as 8.
    fn to_host(f: &CanFrame) -> Option<CanAnyFrame> {
        let id: Id = match f.extended {
            true => ExtendedId::new(f.id)?.into(),
            false => StandardId::new(u16::try_from(f.id).ok()?)?.into(),
        };
        Some(match (f.format, f.remote) {
            (CanFormat::Fd { brs, esi, .. }, _) => {
                let mut frame = CanFdFrame::new(id, f.payload())?;
                frame.set_brs(brs);
                frame.set_esi(esi);
                frame.into()
            }
            (_, true) => CanRemoteFrame::new_remote(id, f.dlc.min(8).into())?.into(),
            _ => CanDataFrame::new(id, f.payload())?.into(),
        })
    }

    impl CanPort for SocketCan {
        fn receive(&mut self) -> io::Result<Option<HostEvent>> {
            if let Some(event) = self.next.take() {
                return Ok(Some(event));
            }
            loop {
                let mut frame = [0; FLEXIBLE];
                let mut control = nix::cmsg_space!(u32);
                let mut parts = [IoSliceMut::new(&mut frame)];
                let message = recvmsg::<()>(
                    self.socket.as_raw_fd(),
                    &mut parts,
                    Some(&mut control),
                    MsgFlags::MSG_DONTWAIT,
                );
                let (length, lost) = match message {
                    Ok(m) => {
                        let count = m.cmsgs()?.find_map(|c| match c {
                            ControlMessageOwned::RxqOvfl(n) => Some(n),
                            _ => None,
                        });
                        (m.bytes, count.unwrap_or(self.lost))
                    }
                    Err(Errno::EAGAIN) => return Ok(None),
                    Err(Errno::EINTR) => continue,
                    Err(e) => return Err(e.into()),
                };
                let event = frame.get(..length).and_then(from_host);
                let new = lost.wrapping_sub(self.lost);
                if new > 0 {
                    self.lost = lost;
                    self.next = event;
                    return Ok(Some(HostEvent::Lost(new.into())));
                }
                if event.is_some() {
                    return Ok(event);
                }
            }
        }

        fn send(&mut self, frame: &CanFrame) -> io::Result<()> {
            let invalid = || io::Error::new(ErrorKind::InvalidInput, "not a valid CAN frame");
            let sent = self
                .socket
                .write_frame(&to_host(frame).ok_or_else(invalid)?);
            sent.map_err(|e| match e.raw_os_error().map(Errno::from_raw) {
                // The send queue of the interface is full.
                Some(Errno::ENOBUFS) => ErrorKind::WouldBlock.into(),
                Some(Errno::EINVAL | Errno::EMSGSIZE) if frame.is_fd() => {
                    let text = "the host interface is not set up for CAN FD";
                    io::Error::new(ErrorKind::InvalidInput, text)
                }
                _ => e,
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use nix::sys::socket::sockopt::RcvBuf;
        use std::io::Write;

        fn raw(id: u32, len: u8, flags: u8, data: &[u8], size: usize) -> Vec<u8> {
            let mut out = id.to_ne_bytes().to_vec();
            out.extend([len, flags, 0, 0]);
            out.extend(data);
            out.resize(size, 0);
            out
        }
        fn frame(id: u32, extended: bool, format: CanFormat, data: &[u8]) -> CanFrame {
            CanFrame::new(id, extended, format, data).unwrap()
        }
        const FD: CanFormat = CanFormat::Fd {
            iso: true,
            brs: true,
            esi: false,
        };

        #[test]
        fn frames_of_the_kernel_are_read() {
            let classic = CanFormat::Classic;
            let read = |bytes: &[u8]| from_host(bytes);
            let is = |f| Some(HostEvent::Frame(f));
            assert_eq!(
                read(&raw(0x7FF, 2, 0, &[1, 2], CLASSIC)),
                is(frame(0x7FF, false, classic, &[1, 2]))
            );
            // 0x12 as an extended identifier must not turn into a standard one.
            assert_eq!(
                read(&raw(EXTENDED | 0x12, 0, 0, &[], CLASSIC)),
                is(frame(0x12, true, classic, &[]))
            );
            let mut remote = frame(1, false, classic, &[0; 5]);
            remote.remote = true;
            assert_eq!(read(&raw(REMOTE | 1, 5, 0, &[], CLASSIC)), is(remote));
            assert_eq!(
                read(&raw(3, 9, 1, &[7; 9], FLEXIBLE)),
                is(frame(3, false, FD, &[7, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, 0]))
            );
            let Some(HostEvent::Problem(text)) = read(&raw(ERROR | 0x40, 8, 0, &[], CLASSIC))
            else {
                panic!("no problem");
            };
            assert!(text.ends_with("bus-off"));
            assert_eq!(read(&raw(1, 9, 0, &[], CLASSIC)), None);
            assert_eq!(read(&[1, 2, 3]), None);
        }

        #[test]
        fn other_interfaces_are_refused() {
            let kind = |name| {
                SocketCan::open(name, HostCan::VirtualOnly)
                    .err()
                    .map(|e| e.kind())
            };
            for name in ["", "lo", "../net/lo", "nonexistent0"] {
                assert_eq!(kind(name), Some(ErrorKind::NotFound), "{name}");
            }
            assert!(!is_virtual("can0") && !is_virtual("lo"));
        }

        /// Other programs may use the interface, so only identifiers of this test count.
        fn pair() -> Option<(SocketCan, SocketCan)> {
            let open = || SocketCan::open("vcan1", HostCan::VirtualOnly);
            match (open(), open()) {
                (Ok(a), Ok(b)) => Some((a, b)),
                (Err(e), _) | (_, Err(e)) => {
                    // The test harness would hide `eprintln!`.
                    let _ = writeln!(io::stderr(), "NOT RUN: {e}");
                    None
                }
            }
        }

        #[test]
        fn every_kind_of_frame_passes_a_vcan_interface() {
            let Some((mut a, mut b)) = pair() else {
                return;
            };
            const ID: u32 = 0x1E37_5A00;
            let mut remote = frame(ID + 1, true, CanFormat::Classic, &[0; 5]);
            remote.remote = true;
            let mut all = vec![
                frame(ID, true, CanFormat::Classic, &[1, 2, 3, 4, 5, 6, 7, 8]),
                remote,
                frame(0x6A5, false, CanFormat::Classic, &[0x5A, 0xC3]),
            ];
            let fd = |brs, esi| CanFormat::Fd {
                iso: true,
                brs,
                esi,
            };
            all.extend([
                frame(ID + 2, true, fd(false, false), &[9; 64]),
                frame(ID + 3, true, fd(true, true), &[9; 12]),
            ]);
            for f in &all {
                a.send(f).unwrap();
            }
            let mut seen = Vec::new();
            while let Some(event) = b.receive().unwrap() {
                match event {
                    HostEvent::Frame(f) if all.contains(&f) => seen.push(f),
                    _ => {}
                }
            }
            assert_eq!(seen, all);
            // Nothing comes back to the sender.
            while let Some(event) = a.receive().unwrap() {
                assert!(!matches!(event, HostEvent::Frame(f) if f.id == ID));
            }
        }

        #[test]
        fn frames_that_the_kernel_drops_are_counted() {
            let Some((mut a, mut b)) = pair() else {
                return;
            };
            // The kernel raises this to its least size, which holds a few frames.
            setsockopt(&b.socket, RcvBuf, &1).unwrap();
            let sent = |n: u32| frame(0x1E37_5B00 + n, true, CanFormat::Classic, &[]);
            for n in 0..40 {
                a.send(&sent(n)).unwrap();
            }
            let (mut seen, mut lost) = (0, 0);
            let mut drain = |b: &mut SocketCan| {
                while let Some(event) = b.receive().unwrap() {
                    match event {
                        HostEvent::Frame(f) if f.id >> 8 == 0x1E_375B => seen += 1,
                        HostEvent::Lost(n) => lost += n,
                        _ => {}
                    }
                }
            };
            drain(&mut b);
            // The count comes with the first frame after the loss.
            a.send(&sent(40)).unwrap();
            drain(&mut b);
            assert!(seen < 41 && seen + lost >= 41, "{seen} seen, {lost} lost");
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use super::HostCan;
    use crate::bridge::{CanPort, HostEvent};
    use sim_board::CanFrame;
    use std::io;

    /// SocketCAN exists only on Linux.
    pub struct SocketCan(());

    impl SocketCan {
        pub fn open(_: &str, _: HostCan) -> io::Result<Self> {
            let text = "SocketCAN is available only on Linux";
            Err(io::Error::new(io::ErrorKind::Unsupported, text))
        }
    }

    impl CanPort for SocketCan {
        fn receive(&mut self) -> io::Result<Option<HostEvent>> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn send(&mut self, _: &CanFrame) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}
