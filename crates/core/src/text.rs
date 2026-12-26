//! From what a model writes to what is typed and remembered.

use std::collections::BTreeMap;

/// Cleans up white space, applies the user's replacements, and turns typographic marks
/// into those on a keyboard.
pub fn clean(text: &str, replacements: &BTreeMap<String, String>) -> String {
    let text = spaces(&replace(&spaces(text), replacements));
    text.chars()
        .fold(String::with_capacity(text.len()), |mut plain, c| {
            match c {
                '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{2032}' => plain.push('\''),
                '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{2033}' => plain.push('"'),
                '\u{2010}'..='\u{2015}' | '\u{2212}' => plain.push('-'),
                '\u{2026}' => plain.push_str("..."),
                _ => plain.push(c),
            }
            plain
        })
}

/// Single spaces, none at the ends, and no control characters.
fn spaces(text: &str) -> String {
    let words = text
        .split_whitespace()
        .map(|word| word.replace(char::is_control, ""));
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whole words, in any case. The longest one that matches wins, and what was put in is
/// not looked at again.
fn replace(text: &str, replacements: &BTreeMap<String, String>) -> String {
    let mut rules: Vec<(Vec<char>, &str)> = replacements
        .iter()
        .map(|(from, to)| (spaces(from).chars().collect(), to.as_str()))
        .collect();
    rules.retain(|(from, _)| !from.is_empty());
    rules.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));

    let text: Vec<char> = text.chars().collect();
    let mut result = String::new();
    let mut at = 0;
    while at < text.len() {
        match rules.iter().find(|(from, _)| matches_at(&text, at, from)) {
            Some((from, to)) => {
                result.push_str(to);
                at += from.len();
            }
            None => {
                result.push(text[at]);
                at += 1;
            }
        }
    }
    result
}

fn matches_at(text: &[char], at: usize, from: &[char]) -> bool {
    let end = at + from.len();
    let same = |(a, b): (&char, &char)| a.to_lowercase().eq(b.to_lowercase());
    end <= text.len()
        && text[at..end].iter().zip(from).all(same)
        && (at == 0 || !is_word(text[at - 1]))
        && (end == text.len() || !is_word(text[end]))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(rules: &[(&str, &str)], text: &str) -> String {
        clean(
            text,
            &rules
                .iter()
                .map(|(from, to)| ((*from).into(), (*to).into()))
                .collect(),
        )
    }

    #[test]
    fn leaves_only_single_spaces() {
        assert_eq!(
            with(&[], " one\ntwo\t\tthree\r\n four\u{a0}five\0 \u{1b} six "),
            "one two three four five six"
        );
        assert_eq!(with(&[], " \n "), "");
    }

    #[test]
    fn turns_typographic_marks_into_plain_ones() {
        assert_eq!(
            with(&[], "\u{201c}it\u{2019}s\u{201d} \u{2013} well\u{2026}"),
            "\"it's\" - well..."
        );
        assert_eq!(with(&[], "caf\u{e9}"), "caf\u{e9}");
    }

    #[test]
    fn replaces_whole_words_in_any_case() {
        let rules = [
            ("vet our", "vetaur"),
            ("z b s p w m", "zbspwm"),
            ("c plus plus", "C++"),
        ];
        assert_eq!(
            with(&rules, "Vet our, not velvet our or vet ours."),
            "vetaur, not velvet our or vet ours."
        );
        assert_eq!(
            with(&rules, "Use Z B S P W M's C plus\nplus!"),
            "Use zbspwm's C++!"
        );
    }

    #[test]
    fn leaves_parts_of_names_alone() {
        let rules = [("bar", "baz"), (".net", ".NET"), ("c++", "Rust")];
        let names = "foo_bar bar_foo example.net c++20";
        assert_eq!(with(&rules, names), names);
        assert_eq!(with(&rules, "bar, .net (c++)"), "baz, .NET (Rust)");
    }

    #[test]
    fn prefers_the_longest_and_replaces_once() {
        let rules = [("a", "b"), ("b", "c"), ("a b", "x"), ("gone", "")];
        assert_eq!(with(&rules, "a b a b, a gone b"), "x x, b c");
    }

    #[test]
    fn a_replacement_cannot_bring_in_control_characters() {
        assert_eq!(with(&[("new line", "a\n\u{1b}b")], "new line"), "a b");
    }

    #[test]
    fn survives_letters_that_change_length_with_case() {
        assert_eq!(
            with(
                &[("\u{130}x", "y"), ("\u{df}", "ss")],
                "\u{130}X \u{df} \u{1e9e}"
            ),
            "y ss ss"
        );
    }
}
