//! Bulk rename: one rule applied to many names, checked before anything is touched.
//!
//! The rule works on the stem; the extension stays unless the template uses `{ext}` differently.
//! Template fields: `{name}` (the stem after find/replace and case), `{n}` (counter), `{ext}`.

use std::collections::HashSet;

use crate::names::{split_ext, validate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseChange {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRule {
    pub find: String,
    pub replace: String,
    pub case_sensitive: bool,
    pub case: CaseChange,
    /// e.g. `{name}`, `Holiday {n}`, `{name}_{n}`.
    pub template: String,
    pub start: u32,
    /// Minimum digits of `{n}` (zero padded).
    pub pad: usize,
}

impl Default for RenameRule {
    fn default() -> Self {
        RenameRule {
            find: String::new(),
            replace: String::new(),
            case_sensitive: false,
            case: CaseChange::Keep,
            template: "{name}".into(),
            start: 1,
            pad: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub old: String,
    pub new: String,
    /// Why this rename can't be done; `None` when it's fine.
    pub problem: Option<String>,
}

impl RenameRule {
    pub fn apply(&self, name: &str, index: usize) -> String {
        let (stem, ext) = split_ext(name);
        let mut stem = if self.find.is_empty() {
            stem.to_string()
        } else if self.case_sensitive {
            stem.replace(&self.find, &self.replace)
        } else {
            replace_ci(stem, &self.find, &self.replace)
        };
        stem = match self.case {
            CaseChange::Keep => stem,
            CaseChange::Lower => stem.to_lowercase(),
            CaseChange::Upper => stem.to_uppercase(),
            CaseChange::Title => title_case(&stem),
        };
        let n = format!("{:0width$}", self.start as usize + index, width = self.pad.max(1));
        let body = self.template.replace("{name}", &stem).replace("{n}", &n).replace("{ext}", ext);
        if ext.is_empty() || self.template.contains("{ext}") { body } else { format!("{body}.{ext}") }
    }

    /// The new name of every item, with problems marked: invalid names, two items getting the same
    /// name, or a name already used by something that is not being renamed (`exists`).
    pub fn plan(&self, names: &[String], exists: impl Fn(&str) -> bool) -> Vec<Planned> {
        let new: Vec<String> = names.iter().enumerate().map(|(i, n)| self.apply(n, i)).collect();
        let renamed: HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut seen = HashSet::new();
        let mut dupes = HashSet::new();
        for n in &new {
            if !seen.insert(n.as_str()) {
                dupes.insert(n.clone());
            }
        }
        names
            .iter()
            .zip(new)
            .map(|(old, new)| {
                let problem = if let Err(e) = validate(&new) {
                    Some(e.to_string())
                } else if dupes.contains(&new) {
                    Some("Two items would get this name".into())
                } else if new != *old && !renamed.contains(new.as_str()) && exists(&new) {
                    Some("An item with this name already exists".into())
                } else {
                    None
                };
                Planned { old: old.clone(), new, problem }
            })
            .collect()
    }
}

fn replace_ci(haystack: &str, find: &str, replace: &str) -> String {
    let lower_h = haystack.to_lowercase();
    let lower_f = find.to_lowercase();
    // Lower-casing can change byte lengths for some scripts; fall back to exact matching then.
    if lower_h.len() != haystack.len() || lower_f.len() != find.len() {
        return haystack.replace(find, replace);
    }
    let mut out = String::new();
    let mut last = 0;
    for (i, _) in lower_h.match_indices(&lower_f) {
        out.push_str(&haystack[last..i]);
        out.push_str(replace);
        last = i + find.len();
    }
    out.push_str(&haystack[last..]);
    out
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = c.is_whitespace() || matches!(c, '_' | '-' | '.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_replace_case_and_numbers() {
        let rule = RenameRule { find: "IMG".into(), replace: "Trip".into(), ..Default::default() };
        assert_eq!(rule.apply("img_001.JPG", 0), "Trip_001.JPG");
        let rule = RenameRule { template: "Holiday {n}".into(), pad: 3, ..Default::default() };
        assert_eq!(rule.apply("x.jpg", 0), "Holiday 001.jpg");
        assert_eq!(rule.apply("noext", 9), "Holiday 010");
        let rule = RenameRule { case: CaseChange::Title, ..Default::default() };
        assert_eq!(rule.apply("my_holiday photo.png", 0), "My_Holiday Photo.png");
    }

    #[test]
    fn plan_flags_problems() {
        let names = vec!["a.txt".to_string(), "b.txt".to_string()];
        let same = RenameRule { template: "x".into(), ..Default::default() };
        assert!(same.plan(&names, |_| false).iter().all(|p| p.problem.is_some()));

        // Swapping names inside the batch is not a clash with an existing file.
        let rule = RenameRule { find: "a".into(), replace: "c".into(), ..Default::default() };
        let plan = rule.plan(&names, |n| n == "c.txt" || n == "a.txt" || n == "b.txt");
        assert!(plan[0].problem.is_some(), "c.txt exists outside the batch");
        assert!(plan[1].problem.is_none());

        let slash = RenameRule { replace: "/".into(), find: "a".into(), ..Default::default() };
        assert!(slash.plan(&names, |_| false)[0].problem.is_some());
    }
}
