//! The as-you-type filter: a case-insensitive substring, or a glob when the text has `*` or `?`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameFilter {
    All,
    Contains(String),
    Glob(Vec<char>),
}

impl NameFilter {
    pub fn new(text: &str) -> Self {
        let t = text.trim().to_lowercase();
        if t.is_empty() {
            NameFilter::All
        } else if t.contains(['*', '?']) {
            NameFilter::Glob(t.chars().collect())
        } else {
            NameFilter::Contains(t)
        }
    }

    pub fn is_all(&self) -> bool {
        matches!(self, NameFilter::All)
    }

    pub fn matches(&self, name: &str) -> bool {
        match self {
            NameFilter::All => true,
            NameFilter::Contains(t) => name.to_lowercase().contains(t.as_str()),
            NameFilter::Glob(p) => glob(p, &name.to_lowercase().chars().collect::<Vec<_>>()),
        }
    }
}

/// Iterative glob with backtracking on the last `*`: linear in practice, no recursion blow-up.
fn glob(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, si));
            pi += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, ss + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_and_glob() {
        assert!(NameFilter::new("").matches("x"));
        assert!(NameFilter::new("REP").matches("my report.txt"));
        assert!(NameFilter::new("*.rs").matches("Main.RS"));
        assert!(!NameFilter::new("*.rs").matches("main.rsx"));
        assert!(NameFilter::new("a?c*").matches("abcdef"));
        assert!(NameFilter::new("*a*b*c*").matches("xaxxbxxcx"));
        assert!(!NameFilter::new("*a*b*c*").matches("xaxxcxxbx"));
    }
}
