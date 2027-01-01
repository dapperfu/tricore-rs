//! Signal recording. Every SYNC appends one sample of the board's
//! signals, and XCP calibration reads and changes are logged as they are
//! seen. A recording is saved as ASAM MDF 4.10 (`.mf4`), HDF5 (`.h5`), or both.
//!
//! HDF5 layout (MATLAB `h5read`, Python `h5py`):
//!   /signals/time                    f64 s, one row per 1 ms SYNC
//!   /signals/<LED1, LED2, LED3>      f32 %, share of the 1 ms in which the LED was lit
//!   /signals/BUTTON1                 u8, 1 = pressed
//!   /signals/POT                     u16, 4095 = 3.3 V
//!   /calibration/<name>/time         f64 s, each read or change
//!   /calibration/<name>/value        f64, physical value
//!   /calibration/<name>/write        u8, 0 = read from target, 1 = changed
//!   /calibration/events/{time,name,address,value,write}   all of them in order
//!
//! MDF: data group 1 holds the signals; each calibration has its own data
//! group named after it, with `time`, the value and `write`.

use std::path::{Path, PathBuf};

use crate::config::Format;
pub use crate::xcp::CalEvent;
use aurix_kit::chip::Seen;

/// One sample, taken at a SYNC.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Sample {
    /// Virtual time in ns.
    pub t: u64,
    pub seen: Seen,
}

/// Signal names, in record order after the master channel `time`.
pub const SIGNALS: [&str; 5] = ["LED1", "LED2", "LED3", "BUTTON1", "POT"];
pub const UNITS: [&str; 5] = ["%", "%", "%", "", "counts"];
/// How many of `SIGNALS` are LEDs.
const LAMPS: usize = 3;

impl Sample {
    /// Signal `i` of SIGNALS.
    pub fn get(&self, i: usize) -> f64 {
        match i {
            0..LAMPS => f64::from(self.percent(i)),
            3 => f64::from(u8::from(self.seen.button1)),
            _ => f64::from(self.seen.pot),
        }
    }

    fn percent(&self, led: usize) -> f32 {
        self.seen.leds[led] * 100.0
    }
}

#[derive(Default)]
pub struct Recording {
    pub samples: Vec<Sample>,
    /// Calibration reads and changes, in the order seen.
    pub cal: Vec<CalEvent>,
    /// ELF the samples came from, stored as file metadata.
    pub source: String,
    /// Name of the board in tricore-rs.
    pub board: &'static str,
}

impl Recording {
    pub fn new(board: &'static str, source: String) -> Self {
        Self {
            samples: Vec::new(),
            cal: Vec::new(),
            source,
            board,
        }
    }

    /// Writes `.mf4`/`.mdf` as MDF4 and `.h5`/`.hdf5` as HDF5.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("mf4" | "mdf") => std::fs::write(path, self.to_mf4()).map_err(|e| e.to_string()),
            Some("h5" | "hdf5") => self.write_hdf5(path),
            _ => Err(format!("{}: use a .mf4 or .h5 extension", path.display())),
        }
    }

    /// Writes `base` with each format's extension; returns the files written.
    pub fn save_all(&self, base: &Path, formats: &[Format]) -> Result<Vec<PathBuf>, String> {
        let mut out = Vec::new();
        for f in formats {
            let p = base.with_extension(f.ext());
            if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = std::fs::create_dir_all(d);
            }
            self.save(&p)?;
            out.push(p);
        }
        Ok(out)
    }

    /// Calibration names, in the order first seen, with their events.
    fn cal_groups(&self) -> Vec<(&str, Vec<&CalEvent>)> {
        let mut groups: Vec<(&str, Vec<&CalEvent>)> = Vec::new();
        for e in &self.cal {
            match groups.iter_mut().find(|g| g.0 == e.name) {
                Some(g) => g.1.push(e),
                None => groups.push((&e.name, vec![e])),
            }
        }
        groups
    }

    fn write_hdf5(&self, path: &Path) -> Result<(), String> {
        let e = |e: hdf5_metno::Error| e.to_string();
        let file = hdf5_metno::File::create(path).map_err(e)?;
        let attr = |obj: &hdf5_metno::Location, name: &str, value: &str| -> Result<(), String> {
            let v: hdf5_metno::types::VarLenUnicode = value.parse().map_err(|_| "attr")?;
            obj.new_attr::<hdf5_metno::types::VarLenUnicode>()
                .create(name)
                .and_then(|a| a.write_scalar(&v))
                .map_err(e)
        };
        attr(&file, "source", &self.source)?;
        attr(&file, "board", self.board)?;
        let group = file.create_group("signals").map_err(e)?;
        let time: Vec<f64> = self.samples.iter().map(|s| s.t as f64 / 1e9).collect();
        let ds = group
            .new_dataset_builder()
            .with_data(&time)
            .create("time")
            .map_err(e)?;
        attr(&ds, "unit", "s")?;
        for (i, name) in SIGNALS.iter().enumerate() {
            let new = group.new_dataset_builder();
            let samples = self.samples.iter();
            let ds = match i {
                0..LAMPS => {
                    let column: Vec<f32> = samples.map(|s| s.percent(i)).collect();
                    new.with_data(&column).create(*name)
                }
                3 => {
                    let column: Vec<u8> = samples.map(|s| u8::from(s.seen.button1)).collect();
                    new.with_data(&column).create(*name)
                }
                _ => {
                    let column: Vec<u16> = samples.map(|s| s.seen.pot).collect();
                    new.with_data(&column).create(*name)
                }
            }
            .map_err(e)?;
            attr(&ds, "unit", UNITS[i])?;
        }
        let cal = file.create_group("calibration").map_err(e)?;
        attr(
            &cal,
            "source",
            "XCP on CAN: UPLOAD = read (write 0), DOWNLOAD = change (write 1)",
        )?;
        for (name, evs) in self.cal_groups() {
            let g = cal.create_group(name).map_err(e)?;
            attr(&g, "address", &format!("0x{:08X}", evs[0].address))?;
            attr(&g, "unit", &evs[0].unit)?;
            let t: Vec<f64> = evs.iter().map(|x| x.t as f64 / 1e9).collect();
            let v: Vec<f64> = evs.iter().map(|x| x.value).collect();
            let w: Vec<u8> = evs.iter().map(|x| u8::from(x.write)).collect();
            g.new_dataset_builder()
                .with_data(&t)
                .create("time")
                .map_err(e)?;
            g.new_dataset_builder()
                .with_data(&v)
                .create("value")
                .map_err(e)?;
            g.new_dataset_builder()
                .with_data(&w)
                .create("write")
                .map_err(e)?;
        }
        let g = cal.create_group("events").map_err(e)?;
        let t: Vec<f64> = self.cal.iter().map(|x| x.t as f64 / 1e9).collect();
        let v: Vec<f64> = self.cal.iter().map(|x| x.value).collect();
        let w: Vec<u8> = self.cal.iter().map(|x| u8::from(x.write)).collect();
        let a: Vec<u32> = self.cal.iter().map(|x| x.address).collect();
        let n: Vec<hdf5_metno::types::VarLenUnicode> = self
            .cal
            .iter()
            .map(|x| x.name.parse().unwrap_or_default())
            .collect();
        g.new_dataset_builder()
            .with_data(&t)
            .create("time")
            .map_err(e)?;
        g.new_dataset_builder()
            .with_data(&n)
            .create("name")
            .map_err(e)?;
        g.new_dataset_builder()
            .with_data(&a)
            .create("address")
            .map_err(e)?;
        g.new_dataset_builder()
            .with_data(&v)
            .create("value")
            .map_err(e)?;
        g.new_dataset_builder()
            .with_data(&w)
            .create("write")
            .map_err(e)?;
        Ok(())
    }

    /// One data group, one channel group: f64 `time` master, then the
    /// LEDs as f32 and the inputs as integers. Record: 8 + 3×4 + 1 + 1 unused + 2 bytes.
    pub fn to_mf4(&self) -> Vec<u8> {
        const REC: u32 = 24;
        let mut w = Mf4::default();
        // ID block.
        w.buf.extend_from_slice(b"MDF     4.10    AURIXSIL");
        w.buf.extend_from_slice(&[0; 4]);
        w.buf.extend_from_slice(&410u16.to_le_bytes());
        w.buf.extend_from_slice(&[0; 34]);
        debug_assert_eq!(w.buf.len(), 64);

        let hd = w.block(b"##HD", 6, 32);
        let comment = w.text(
            b"##MD",
            &format!(
                "<HDcomment><TX>{} SIL: {}</TX></HDcomment>",
                self.board,
                xml_escape(&self.source)
            ),
        );
        w.link(hd, 5, comment);
        let dg = w.block(b"##DG", 4, 8);
        w.link(hd, 0, dg);
        let cg = w.block(b"##CG", 6, 32);
        w.link(dg, 1, cg);
        let cg_data = cg + 24 + 6 * 8;
        w.put_u64(cg_data + 8, self.samples.len() as u64);
        w.put_u32(cg_data + 24, REC);

        // (name, unit, cn_type, sync_type, data_type, byte_offset, bits)
        let mut chans = vec![("time", "s", 2u8, 1u8, 4u8, 0u32, 64u32)];
        for (i, name) in SIGNALS.iter().enumerate() {
            let (kind, at, bits) = match i {
                0..LAMPS => (4, 8 + 4 * i as u32, 32),
                3 => (0, 20, 1),
                _ => (0, 22, 16),
            };
            chans.push((name, UNITS[i], 0, 0, kind, at, bits));
        }
        let mut prev: Option<usize> = None;
        for (name, unit, cn_type, sync, dtype, off, bits) in chans {
            let cn = w.block(b"##CN", 8, 72);
            match prev {
                None => w.link(cg, 1, cn),
                Some(p) => w.link(p, 0, cn),
            }
            let tx = w.text(b"##TX", name);
            w.link(cn, 2, tx);
            if !unit.is_empty() {
                let u = w.text(b"##TX", unit);
                w.link(cn, 6, u);
            }
            let d = cn + 24 + 8 * 8;
            w.buf[d] = cn_type;
            w.buf[d + 1] = sync;
            w.buf[d + 2] = dtype;
            w.put_u32(d + 4, off);
            w.put_u32(d + 8, bits);
            prev = Some(cn);
        }

        let dt = w.block(b"##DT", 0, self.samples.len() * REC as usize);
        w.link(dg, 2, dt);
        let mut p = dt + 24;
        for s in &self.samples {
            w.buf[p..p + 8].copy_from_slice(&(s.t as f64 / 1e9).to_le_bytes());
            for i in 0..LAMPS {
                w.buf[p + 8 + 4 * i..p + 12 + 4 * i].copy_from_slice(&s.percent(i).to_le_bytes());
            }
            w.buf[p + 20] = u8::from(s.seen.button1);
            w.buf[p + 22..p + 24].copy_from_slice(&s.seen.pot.to_le_bytes());
            p += REC as usize;
        }
        // One data group per calibration: time, value, write (f64 each).
        let mut prev_dg = dg;
        for (name, evs) in self.cal_groups() {
            let dg = w.block(b"##DG", 4, 8);
            w.link(prev_dg, 0, dg);
            prev_dg = dg;
            let cg = w.block(b"##CG", 6, 32);
            w.link(dg, 1, cg);
            let acq = w.text(b"##TX", name);
            w.link(cg, 2, acq);
            let cg_data = cg + 24 + 6 * 8;
            w.put_u64(cg_data + 8, evs.len() as u64);
            w.put_u32(cg_data + 24, 24);
            let unit = evs[0].unit.as_str();
            let mut prev: Option<usize> = None;
            for (k, (cname, cunit)) in [("time", "s"), (name, unit), ("write", "")]
                .into_iter()
                .enumerate()
            {
                let cn = w.block(b"##CN", 8, 72);
                match prev {
                    None => w.link(cg, 1, cn),
                    Some(p) => w.link(p, 0, cn),
                }
                let tx = w.text(b"##TX", cname);
                w.link(cn, 2, tx);
                if !cunit.is_empty() {
                    let u = w.text(b"##TX", cunit);
                    w.link(cn, 6, u);
                }
                let d = cn + 24 + 8 * 8;
                w.buf[d] = if k == 0 { 2 } else { 0 };
                w.buf[d + 1] = u8::from(k == 0);
                w.buf[d + 2] = 4;
                w.put_u32(d + 4, 8 * k as u32);
                w.put_u32(d + 8, 64);
                prev = Some(cn);
            }
            let dt = w.block(b"##DT", 0, evs.len() * 24);
            w.link(dg, 2, dt);
            let mut p = dt + 24;
            for e in evs {
                for v in [e.t as f64 / 1e9, e.value, f64::from(u8::from(e.write))] {
                    w.buf[p..p + 8].copy_from_slice(&v.to_le_bytes());
                    p += 8;
                }
            }
        }
        w.buf
    }
}

#[derive(Default)]
struct Mf4 {
    buf: Vec<u8>,
}

impl Mf4 {
    /// Appends a zeroed block and returns its offset.
    fn block(&mut self, id: &[u8; 4], links: usize, data: usize) -> usize {
        let at = self.buf.len();
        let len = 24 + links * 8 + data;
        self.buf.extend_from_slice(id);
        self.buf.extend_from_slice(&[0; 4]);
        self.buf.extend_from_slice(&(len as u64).to_le_bytes());
        self.buf.extend_from_slice(&(links as u64).to_le_bytes());
        self.buf.resize(at + len, 0);
        self.buf.resize(self.buf.len().next_multiple_of(8), 0);
        at
    }

    /// A TX or MD block holding NUL-terminated UTF-8.
    fn text(&mut self, id: &[u8; 4], s: &str) -> usize {
        let at = self.block(id, 0, s.len() + 1);
        self.buf[at + 24..at + 24 + s.len()].copy_from_slice(s.as_bytes());
        at
    }

    fn link(&mut self, block: usize, n: usize, target: usize) {
        self.put_u64(block + 24 + n * 8, target as u64);
    }

    fn put_u64(&mut self, at: usize, v: u64) {
        self.buf[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn put_u32(&mut self, at: usize, v: u32) {
        self.buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_run() -> Recording {
        let mut r = Recording::new("KIT", "test.elf".into());
        for i in 0..10u64 {
            r.samples.push(Sample {
                t: i * 1_000_000,
                seen: Seen {
                    leds: [0.5, i as f32 / 10.0, 0.0],
                    header: [0.0; 6],
                    button1: i > 5,
                    pot: (i * 400) as u16,
                },
            });
        }
        for (k, v) in
            [(0u64, 1.0, false), (3, 0.0, true), (7, 1.0, true)].map(|(k, v, w)| (k, (v, w)))
        {
            r.cal.push(CalEvent {
                t: k * 1_000_000,
                name: "led1Enabled".into(),
                address: 0x4000_0014,
                value: v.0,
                unit: String::new(),
                write: v.1,
            });
        }
        r
    }

    #[test]
    fn mf4_layout() {
        let b = sample_run().to_mf4();
        assert_eq!(&b[..8], b"MDF     ");
        assert_eq!(&b[64..68], b"##HD");
        assert_eq!(b.len() % 8, 0);
    }

    /// Purpose: Read each signal back through the description in the file, as a viewer does.
    /// Requirements: None
    /// Plans: 37@plans/20270101_142045_aurix-aurix-sil-gui.md
    #[test]
    fn mf4_signals() {
        let (run, b) = (sample_run(), sample_run().to_mf4());
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize;
        let link = |block: usize, n: usize| word(block + 24 + 8 * n);
        // HD, DG, CG with its first channel, and the data.
        let dg = link(64, 0);
        let (cg, data) = (link(dg, 1), link(dg, 2) + 24);
        let size = u32::from_le_bytes(b[cg + 96..cg + 100].try_into().unwrap()) as usize;
        assert_eq!(word(cg + 80), run.samples.len());
        let mut names = Vec::new();
        let mut cn = link(cg, 1);
        while cn != 0 {
            let text = &b[link(cn, 2) + 24..];
            let end = text.iter().position(|c| *c == 0).unwrap();
            let name = String::from_utf8(text[..end].to_vec()).unwrap();
            let (kind, at) = (b[cn + 90], usize::from(b[cn + 92]));
            let bits = usize::from(b[cn + 96]);
            for (n, sample) in run.samples.iter().enumerate() {
                let raw = &b[data + n * size + at..][..bits.div_ceil(8)];
                let value = match (kind, bits) {
                    (4, 64) => f64::from_le_bytes(raw.try_into().unwrap()),
                    (4, 32) => f64::from(f32::from_le_bytes(raw.try_into().unwrap())),
                    (0, 1) => f64::from(raw[0] & 1),
                    (0, 16) => f64::from(u16::from_le_bytes(raw.try_into().unwrap())),
                    other => panic!("{name}: {other:?}"),
                };
                let expected = match SIGNALS.iter().position(|s| *s == name) {
                    Some(i) => sample.get(i),
                    None => sample.t as f64 / 1e9,
                };
                assert_eq!(value, expected, "{name} of sample {n}");
            }
            names.push(name);
            cn = link(cn, 0);
        }
        assert_eq!(names[0], "time");
        assert_eq!(names[1..], SIGNALS);
    }

    #[test]
    fn writes_both_formats() {
        let dir = std::env::temp_dir().join(format!("aurix-sil-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let r = sample_run();
        r.save(&dir.join("t.mf4")).unwrap();
        r.save(&dir.join("t.h5")).unwrap();
        let h5 = hdf5_metno::File::open(dir.join("t.h5")).unwrap();
        for (i, name) in SIGNALS.iter().enumerate() {
            let column = h5.dataset(&format!("signals/{name}")).unwrap();
            let column = column.read_raw::<f64>().unwrap();
            let expected: Vec<f64> = r.samples.iter().map(|s| s.get(i)).collect();
            assert_eq!(column, expected, "{name}");
        }
        assert!(r.save(&dir.join("t.csv")).is_err());
        let both = r
            .save_all(&dir.join("both"), &[Format::Mf4, Format::H5])
            .unwrap();
        assert_eq!(both.len(), 2);
        if std::env::var_os("KEEP_REC").is_none() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
