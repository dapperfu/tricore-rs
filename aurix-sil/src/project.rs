//! The files that go with a program: the A2L and DBC in the folder of its ELF.

use std::path::{Path, PathBuf};

/// The files in `dir` with this extension, in order of their names.
fn with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    // The folder of a bare file name is "", which cannot be listed.
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) && p.is_file())
        .collect();
    files.sort();
    files
}

/// The A2L beside `elf`: the one of the same name, or the only one.
pub fn a2l(elf: &Path) -> Option<PathBuf> {
    let files = with_ext(elf.parent()?, "a2l");
    let same = files.iter().find(|f| f.file_stem() == elf.file_stem());
    same.or(if let [only] = &files[..] {
        Some(only)
    } else {
        None
    })
    .cloned()
}

/// Every DBC beside `elf`, but not those named like another ELF there. The one
/// of the same name is last, so that its messages count where two files have
/// the same one.
pub fn dbcs(elf: &Path) -> Vec<PathBuf> {
    let Some(dir) = elf.parent() else {
        return Vec::new();
    };
    let (mut files, elfs) = (with_ext(dir, "dbc"), with_ext(dir, "elf"));
    files.retain(|f| {
        f.file_stem() == elf.file_stem() || !elfs.iter().any(|e| e.file_stem() == f.file_stem())
    });
    files.sort_by_key(|f| f.file_stem() == elf.file_stem());
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_beside_the_elf() {
        let dir = std::env::temp_dir().join(format!("aurix-sil-project-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("below")).unwrap();
        let file = |name: &str| {
            std::fs::write(dir.join(name), "").unwrap();
            dir.join(name)
        };
        let elf = dir.join("App.elf");
        assert_eq!((a2l(&elf), dbcs(&elf)), (None, vec![]));
        file("below/App.a2l");
        let one = file("one.A2L");
        assert_eq!(a2l(&elf), Some(one));
        file("two.a2l");
        assert_eq!(a2l(&elf), None);
        let app = file("App.a2l");
        assert_eq!(a2l(&elf), Some(app));
        let (own, bus) = (file("App.dbc"), file("bus.DBC"));
        assert_eq!(dbcs(&elf), [bus.clone(), own.clone()]);
        // The DBC of another program in the folder is not for this one.
        file("App.elf");
        let (other, its) = (file("Other.elf"), file("Other.dbc"));
        assert_eq!(dbcs(&elf), [bus.clone(), own]);
        assert_eq!(dbcs(&other), [bus, its]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
