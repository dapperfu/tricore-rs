use std::fmt;

/// The largest accepted file.
pub const MAX_FILE: usize = 256 << 20;
/// The largest accepted sum of block sizes. No AURIX device has as much memory.
pub const MAX_MEMORY: u64 = 256 << 20;

/// Why a file was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadError(pub String);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LoadError {}

pub(crate) type Load<T> = Result<T, LoadError>;

pub(crate) fn err<T>(message: impl Into<String>) -> Load<T> {
    Err(LoadError(message.into()))
}

/// Bytes at a physical address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub address: u32,
    pub data: Vec<u8>,
}

impl Block {
    fn end(&self) -> u64 {
        u64::from(self.address) + self.data.len() as u64
    }
}

/// What a flash tool would program, and where the program starts.
///
/// Constraints: Addresses are as in the file. A cached (0x8) and an uncached (0xA) address of
/// the same flash are not recognized as the same place. That is the device's knowledge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// `None` when the file names no start address, as a HEX file may do.
    pub entry: Option<u32>,
    blocks: Vec<Block>,
}

impl Image {
    /// Sorts the blocks and joins adjacent ones. Blocks that overlap are an error.
    pub fn new(entry: Option<u32>, mut blocks: Vec<Block>) -> Result<Self, LoadError> {
        blocks.retain(|b| !b.data.is_empty());
        blocks.sort_by_key(|b| b.address);
        let mut joined: Vec<Block> = vec![];
        let mut total = 0;
        for b in blocks {
            if b.end() > 1 << 32 {
                return err(format!(
                    "{} bytes at 0x{:08X} pass the end of the address space",
                    b.data.len(),
                    b.address
                ));
            }
            total += b.data.len() as u64;
            if total > MAX_MEMORY {
                return err(format!("the file loads more than {MAX_MEMORY} bytes"));
            }
            match joined.last_mut() {
                Some(last) if last.end() > b.address.into() => {
                    return err(format!("two parts overlap at 0x{:08X}", b.address));
                }
                Some(last) if last.end() == b.address.into() => last.data.extend(b.data),
                _ => joined.push(b),
            }
        }
        Ok(Image {
            entry,
            blocks: joined,
        })
    }

    /// Sorted by address, without overlap, with a gap between any two.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The content at an address, when the file defines all of it.
    pub fn bytes(&self, address: u32, len: usize) -> Option<&[u8]> {
        let at = self.blocks.partition_point(|b| b.address <= address);
        let b = self.blocks.get(at.checked_sub(1)?)?;
        let from = (address - b.address) as usize;
        b.data.get(from..from.checked_add(len)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(address: u32, data: &[u8]) -> Block {
        Block {
            address,
            data: data.to_vec(),
        }
    }

    #[test]
    fn blocks_are_sorted_and_joined() {
        let image = Image::new(
            None,
            vec![
                block(0x12, &[3, 4]),
                block(0x20, &[9]),
                block(0x10, &[1, 2]),
            ],
        )
        .unwrap();
        assert_eq!(
            image.blocks(),
            [block(0x10, &[1, 2, 3, 4]), block(0x20, &[9])]
        );
        assert_eq!(image.bytes(0x11, 3), Some(&[2, 3, 4][..]));
        assert_eq!(image.bytes(0x11, 4), None);
        assert_eq!(image.bytes(0xF, 1), None);
        assert_eq!(image.bytes(0x21, 0xFFFF_FFFF), None);
    }

    #[test]
    fn overlap_and_wrap_are_errors() {
        assert!(Image::new(None, vec![block(0x10, &[0; 4]), block(0x13, &[0])]).is_err());
        assert!(Image::new(None, vec![block(u32::MAX, &[0; 2])]).is_err());
        assert!(Image::new(None, vec![block(u32::MAX, &[0])]).is_ok());
    }
}
