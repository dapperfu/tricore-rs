#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SymbolKind {
    /// A symbol without a type, such as an assembler label.
    Label,
    Object,
    Function,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub address: u32,
    /// Zero when the file gives no size.
    pub size: u32,
    pub kind: SymbolKind,
    pub global: bool,
    /// A number defined by the linker, not a place in memory.
    pub absolute: bool,
    /// How far an address may be from a symbol without a size: to the end of its section.
    pub(crate) reach: u32,
}

impl Symbol {
    fn contains(&self, address: u32) -> bool {
        !self.absolute && address.wrapping_sub(self.address) < self.size
    }
}

/// The symbols of a program, with lookup by address and by name.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    /// Sorted by address, with the absolute symbols after all others. The preferred name of an
    /// address comes last.
    all: Vec<Symbol>,
    /// For each symbol, the closest earlier sized symbol that was still open at its address.
    parents: Vec<Option<u32>>,
    /// Positions in `all`, sorted by name with global symbols first.
    by_name: Vec<u32>,
}

impl Symbols {
    pub(crate) fn new(mut all: Vec<Symbol>) -> Self {
        all.sort_by(|a, b| {
            let key = |s: &Symbol| (s.absolute, s.address, s.kind, s.global);
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        });
        let mut by_name: Vec<u32> = (0..all.len() as u32).collect();
        by_name.sort_by_key(|i| all.get(*i as usize).map(|s| (s.name.as_str(), !s.global)));
        Symbols {
            parents: parents(&all),
            by_name,
            all,
        }
    }

    /// Sorted by address, then the absolute symbols sorted by value.
    pub fn all(&self) -> &[Symbol] {
        &self.all
    }

    /// Finds a symbol by its exact name. A global symbol wins over local ones.
    pub fn by_name(&self, name: &str) -> Option<&Symbol> {
        let symbol = |i: &u32| self.all.get(*i as usize);
        let at = self
            .by_name
            .partition_point(|i| symbol(i).is_some_and(|s| s.name.as_str() < name));
        self.by_name
            .get(at)
            .and_then(symbol)
            .filter(|s| s.name == name)
    }

    /// The symbol an address belongs to, and the offset from its start.
    ///
    /// Constraints: The innermost symbol with a size wins. Otherwise a symbol without a size
    /// reaches to the next symbol or to the end of its section.
    pub fn at(&self, address: u32) -> Option<(&Symbol, u32)> {
        let last = self
            .all
            .partition_point(|s| !s.absolute && s.address <= address)
            .checked_sub(1)?;
        let mut next = Some(last as u32);
        while let Some(i) = next {
            let s = self.all.get(i as usize)?;
            if s.contains(address) {
                return Some((s, address - s.address));
            }
            next = *self.parents.get(i as usize)?;
        }
        let s = self.all.get(last)?;
        let offset = address - s.address;
        (s.size == 0 && offset < s.reach).then_some((s, offset))
    }

    /// `name`, `name+0x10`, or nothing for an address without a symbol.
    pub fn describe(&self, address: u32) -> Option<String> {
        self.at(address).map(|(s, offset)| match offset {
            0 => s.name.clone(),
            _ => format!("{}+0x{offset:x}", s.name),
        })
    }
}

fn parents(all: &[Symbol]) -> Vec<Option<u32>> {
    let mut open: Vec<(u32, &Symbol)> = vec![];
    let mut out = vec![];
    for (i, s) in all.iter().enumerate() {
        while open.pop_if(|(_, top)| !top.contains(s.address)).is_some() {}
        out.push(open.last().map(|(i, _)| *i));
        if s.size > 0 && !s.absolute {
            open.push((i as u32, s));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use SymbolKind::*;

    fn symbol(name: &str, address: u32, size: u32, kind: SymbolKind) -> Symbol {
        Symbol {
            name: name.into(),
            address,
            size,
            kind,
            global: false,
            absolute: false,
            reach: 0x100,
        }
    }

    #[test]
    fn addresses_resolve_to_the_innermost_symbol() {
        let s = Symbols::new(vec![
            symbol("outer", 0x100, 0x40, Function),
            symbol("inner", 0x110, 0x10, Object),
            symbol(".L1", 0x124, 0, Label),
            symbol("tail", 0x180, 0, Label),
            symbol("alias", 0x100, 0x40, Object),
            Symbol {
                absolute: true,
                ..symbol("__SIZE", 0x114, 0, Label)
            },
        ]);
        let at = |a| s.describe(a);
        assert_eq!(at(0xFF), None);
        assert_eq!(at(0x100).unwrap(), "outer");
        assert_eq!(at(0x114).unwrap(), "inner+0x4");
        // Past `inner` and after a label inside `outer`.
        assert_eq!(at(0x122).unwrap(), "outer+0x22");
        assert_eq!(at(0x128).unwrap(), "outer+0x28");
        assert_eq!(at(0x181).unwrap(), "tail+0x1");
        assert_eq!(at(0x280), None);
        assert_eq!(s.by_name("__SIZE").unwrap().address, 0x114);
        assert_eq!(s.by_name("nothing"), None);
    }

    #[test]
    fn global_names_win() {
        let s = Symbols::new(vec![
            symbol("init", 0x10, 2, Function),
            Symbol {
                global: true,
                ..symbol("init", 0x20, 2, Function)
            },
            symbol("init", 0x30, 2, Function),
        ]);
        assert_eq!(s.by_name("init").unwrap().address, 0x20);
    }
}
