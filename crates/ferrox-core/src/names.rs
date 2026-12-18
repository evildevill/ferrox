//! File names: splitting, validation and conflict-free alternatives.

/// Splits `name` into stem and extension. A leading dot is part of the stem (`.bashrc` has no
/// extension), and so is a trailing one (`file.` has none either).
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(0) | None => (name, ""),
        Some(i) if i + 1 == name.len() => (name, ""),
        Some(i) => (&name[..i], &name[i + 1..]),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    Reserved,
    Slash,
    Nul,
    TooLong,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NameError::Empty => "The name can't be empty",
            NameError::Reserved => "\".\" and \"..\" can't be used as names",
            NameError::Slash => "A name can't contain \"/\"",
            NameError::Nul => "A name can't contain a NUL character",
            NameError::TooLong => "The name is longer than 255 bytes",
        })
    }
}

/// Checks a single path component as Linux file systems accept it (NAME_MAX = 255 bytes).
pub fn validate(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        Err(NameError::Empty)
    } else if name == "." || name == ".." {
        Err(NameError::Reserved)
    } else if name.contains('/') {
        Err(NameError::Slash)
    } else if name.contains('\0') {
        Err(NameError::Nul)
    } else if name.len() > 255 {
        Err(NameError::TooLong)
    } else {
        Ok(())
    }
}

/// The first of `name`, `stem (2).ext`, `stem (3).ext`… for which `taken` is false.
/// Folders keep dots in their names (`v1.2 (2)`), so pass `is_dir`.
pub fn unique_name(name: &str, is_dir: bool, mut taken: impl FnMut(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = if is_dir { (name, "") } else { split_ext(name) };
    // "photo (2).jpg" copied again becomes "photo (3).jpg", not "photo (2) (2).jpg".
    let (base, start) = match stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
        Some((b, n)) if n.parse::<u32>().is_ok() => (b, n.parse::<u32>().unwrap() + 1),
        _ => (stem, 2),
    };
    (start..)
        .map(|n| if ext.is_empty() { format!("{base} ({n})") } else { format!("{base} ({n}).{ext}") })
        .find(|candidate| !taken(candidate))
        .expect("an unbounded range always finds a free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split() {
        assert_eq!(split_ext("a.txt"), ("a", "txt"));
        assert_eq!(split_ext(".bashrc"), (".bashrc", ""));
        assert_eq!(split_ext("noext"), ("noext", ""));
        assert_eq!(split_ext("file."), ("file.", ""));
        assert_eq!(split_ext("a.tar.gz"), ("a.tar", "gz"));
    }

    #[test]
    fn validation() {
        assert!(validate("ok.txt").is_ok());
        assert_eq!(validate(""), Err(NameError::Empty));
        assert_eq!(validate(".."), Err(NameError::Reserved));
        assert_eq!(validate("a/b"), Err(NameError::Slash));
        assert_eq!(validate(&"x".repeat(256)), Err(NameError::TooLong));
    }

    #[test]
    fn unique() {
        let taken = ["a.txt", "a (2).txt", "dir", "v1.2"];
        let is = |n: &str| taken.contains(&n);
        assert_eq!(unique_name("b.txt", false, is), "b.txt");
        assert_eq!(unique_name("a.txt", false, is), "a (3).txt");
        assert_eq!(unique_name("a (2).txt", false, is), "a (3).txt");
        assert_eq!(unique_name("dir", true, is), "dir (2)");
        assert_eq!(unique_name("v1.2", true, is), "v1.2 (2)");
    }
}
