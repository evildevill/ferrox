//! Syntax highlighting for previews: which parts of a text are comments, strings, keywords...
//!
//! It names roles ([`Token`]) rather than colours, so the app paints them in the theme's colours
//! and a theme switch needs no second pass. Grammars are Sublime Text's, through `syntect`.

use std::ops::Range;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// The role of a piece of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    /// `true`, `None`, `self`, named constants.
    Constant,
    Keyword,
    Operator,
    Function,
    Type,
    /// HTML/XML tags, YAML keys.
    Tag,
    /// Attributes, object keys.
    Attribute,
    Punctuation,
    /// Markdown headings.
    Heading,
    Emphasis,
    Link,
    /// Added and removed lines of a diff.
    Inserted,
    Deleted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Highlighted {
    /// The grammar's name, such as "Rust" or "Markdown".
    pub language: String,
    /// Byte ranges of the text and their roles, in order; what is not covered is plain.
    pub spans: Vec<(Range<usize>, Token)>,
}

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Extensions the bundled grammars don't know, and the grammar that reads them well enough.
fn alias(ext: &str) -> &str {
    match ext {
        "ts" | "tsx" | "mts" | "cts" | "jsx" | "mjs" | "cjs" => "js",
        "vue" | "svelte" | "htm" | "xhtml" => "html",
        "jsonc" | "json5" | "geojson" | "ipynb" => "json",
        "zsh" | "fish" | "ksh" | "bashrc" | "zshrc" | "profile" => "sh",
        "hh" | "hxx" | "cc" | "cxx" | "ino" => "cpp",
        "kt" | "kts" | "gradle" => "java",
        "svg" | "plist" | "xaml" | "csproj" | "ui" | "glade" => "xml",
        "mdx" | "markdown" => "md",
        "patch" => "diff",
        other => other,
    }
}

/// The grammar for a file called `name` whose first line is `first_line`.
pub fn language_for(name: &str, first_line: &str) -> Option<&'static SyntaxReference> {
    let set = syntaxes();
    let lower = name.to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let by_name = match lower.as_str() {
        "makefile" | "gnumakefile" => set.find_syntax_by_extension("make"),
        _ => None,
    };
    by_name
        .or_else(|| (!ext.is_empty()).then(|| set.find_syntax_by_extension(alias(ext))).flatten())
        // Dotfiles named after their language: `.bashrc`.
        .or_else(|| lower.strip_prefix('.').and_then(|n| set.find_syntax_by_extension(alias(n))))
        // `#!/usr/bin/env python3`, `<?xml`, ...
        .or_else(|| set.find_syntax_by_first_line(first_line))
        .filter(|s| s.name != "Plain Text")
}

/// Highlights `text`, a file called `name`. Stops after `budget` (the rest stays plain), so a
/// huge or pathological file never holds up a preview. `None` when no grammar fits.
pub fn highlight(name: &str, text: &str, budget: Duration) -> Option<Highlighted> {
    let first_line = text.lines().next().unwrap_or("");
    let syntax = language_for(name, first_line)?;
    let set = syntaxes();
    let start = Instant::now();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut spans: Vec<(Range<usize>, Token)> = Vec::new();
    let mut offset = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n % 32 == 0 && start.elapsed() > budget {
            break;
        }
        let Ok(ops) = state.parse_line(line, set) else { break };
        let mut last = 0;
        let push = |range: Range<usize>, stack: &ScopeStack, spans: &mut Vec<(Range<usize>, Token)>| {
            if range.is_empty() {
                return;
            }
            let token = classify(stack.as_slice());
            match spans.last_mut() {
                Some((r, t)) if *t == token && r.end == range.start => r.end = range.end,
                _ if token == Token::Plain => {}
                _ => spans.push((range, token)),
            }
        };
        for (at, op) in &ops {
            push(offset + last..offset + *at, &stack, &mut spans);
            last = *at;
            if stack.apply(op).is_err() {
                // A grammar out of step with itself: forget the scopes rather than fail.
                stack = ScopeStack::new();
            }
        }
        push(offset + last..offset + line.len(), &stack, &mut spans);
        offset += line.len();
    }
    Some(Highlighted { language: syntax.name.clone(), spans })
}

/// Scope prefixes and their roles. More specific prefixes come before the general ones.
fn rules() -> &'static [(Scope, Token)] {
    static RULES: OnceLock<Vec<(Scope, Token)>> = OnceLock::new();
    RULES.get_or_init(|| {
        use Token::*;
        [
            ("comment", Comment),
            ("string", String),
            ("constant.character", String),
            ("constant.numeric", Number),
            ("constant", Constant),
            ("variable.language", Constant),
            ("support.constant", Constant),
            ("keyword.operator", Operator),
            ("keyword", Keyword),
            ("storage", Keyword),
            ("entity.name.function", Function),
            ("support.function", Function),
            ("variable.function", Function),
            ("meta.function-call.identifier", Function),
            ("entity.name.tag", Tag),
            ("entity.other.attribute-name", Attribute),
            ("support.type.property-name", Attribute),
            ("meta.mapping.key", Attribute),
            ("meta.structure.dictionary.key", Attribute),
            ("entity.name", Type),
            ("entity.other.inherited-class", Type),
            ("support.type", Type),
            ("support.class", Type),
            ("markup.heading", Heading),
            ("markup.bold", Emphasis),
            ("markup.italic", Emphasis),
            ("markup.underline.link", Link),
            ("markup.link", Link),
            ("markup.raw", String),
            ("markup.inserted", Inserted),
            ("markup.deleted", Deleted),
            ("punctuation", Punctuation),
        ]
        .into_iter()
        .filter_map(|(s, t)| Scope::new(s).ok().map(|s| (s, t)))
        .collect()
    })
}

fn role(scope: Scope) -> Option<Token> {
    rules().iter().find(|(prefix, _)| prefix.is_prefix_of(scope)).map(|(_, t)| *t)
}

/// The role of a token from its scopes, innermost last. The innermost scope with a role decides,
/// except that punctuation inside a string or comment (quotes, `//`) belongs to it, and a string
/// that is an object's key is a key.
fn classify(stack: &[Scope]) -> Token {
    let mut found = None;
    for (i, scope) in stack.iter().enumerate().rev() {
        let Some(t) = role(*scope) else { continue };
        match (found, t) {
            (None, Token::Punctuation) => found = Some(t),
            (None, Token::String) => {
                let is_key = stack[..i].iter().any(|s| role(*s) == Some(Token::Attribute));
                return if is_key { Token::Attribute } else { Token::String };
            }
            (None, t) => return t,
            (Some(_), Token::String | Token::Comment) => return t,
            (Some(_), _) => {}
        }
    }
    found.unwrap_or(Token::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(name: &str, text: &str) -> Vec<(String, Token)> {
        let h = highlight(name, text, Duration::from_secs(5)).unwrap();
        h.spans.into_iter().map(|(r, t)| (text[r].to_string(), t)).collect()
    }

    #[test]
    fn rust_has_its_roles() {
        let r = roles("main.rs", "// hi\nfn main() { let x = \"s\"; 42 }\n");
        assert!(r.contains(&("// hi\n".into(), Token::Comment)), "{r:?}");
        assert!(r.contains(&("fn".into(), Token::Keyword)), "{r:?}");
        assert!(r.contains(&("main".into(), Token::Function)), "{r:?}");
        assert!(r.contains(&("\"s\"".into(), Token::String)), "{r:?}");
        assert!(r.contains(&("42".into(), Token::Number)), "{r:?}");
    }

    #[test]
    fn languages_are_found_by_name_and_first_line() {
        let lang = |n: &str, f: &str| language_for(n, f).map(|s| s.name.as_str());
        assert_eq!(lang("app.py", ""), Some("Python"));
        assert_eq!(lang("index.tsx", ""), Some("JavaScript"));
        assert_eq!(lang("Makefile", ""), Some("Makefile"));
        assert_eq!(lang("run", "#!/bin/bash"), Some("Bourne Again Shell (bash)"));
        assert_eq!(lang("notes.txt", "hello"), None);
    }

    #[test]
    fn spans_cover_text_in_order() {
        let text = "{\"key\": [1, true, \"v\"]}\n".repeat(50);
        let h = highlight("a.json", &text, Duration::from_secs(5)).unwrap();
        assert!(h.spans.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        assert!(h.spans.iter().all(|(r, _)| r.end <= text.len() && text.is_char_boundary(r.start)));
        let r = roles("a.json", "{\"key\": \"v\"}\n");
        assert!(r.iter().any(|(s, t)| s.contains("key") && *t == Token::Attribute), "{r:?}");
        assert!(r.iter().any(|(s, t)| s.contains("\"v\"") && *t == Token::String), "{r:?}");
    }

    #[test]
    fn the_budget_is_kept() {
        let text = "fn f() { let a = 1 + 2; }\n".repeat(200_000);
        let start = Instant::now();
        let h = highlight("big.rs", &text, Duration::from_millis(50)).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert!(h.spans.last().unwrap().0.end < text.len());
    }
}
