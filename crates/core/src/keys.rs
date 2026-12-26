//! From text to key presses, on an ordinary US keyboard.

/// The typist can only press what this file makes, and it makes nothing but keys that
/// print. So no text can press Enter, or anything else that does something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    code: u32,
    shift: bool,
}

impl Key {
    /// As in `linux/input-event-codes.h`, which is what a real keyboard sends.
    pub fn code(self) -> u32 {
        self.code
    }

    pub fn shift(self) -> bool {
        self.shift
    }
}

/// The code of the first key in each row, and what the row types without and with shift.
const ROWS: [(u32, &str, &str); 6] = [
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (43, "\\", "|"),
    (44, "zxcvbnm,./", "ZXCVBNM<>?"),
    (57, " ", " "),
];

/// The keys that type `text`, or the first character that none of them types.
pub fn keys(text: &str) -> Result<Vec<Key>, char> {
    text.chars().map(|c| key(c).ok_or(c)).collect()
}

fn key(wanted: char) -> Option<Key> {
    ROWS.iter().find_map(|&(first, plain, shifted)| {
        (first..)
            .zip(plain.chars().zip(shifted.chars()))
            .find(|&(_, (plain, shifted))| wanted == plain || wanted == shifted)
            .map(|(code, (plain, _))| Key {
                code,
                shift: wanted != plain,
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn types_every_printable_character_with_its_own_key() {
        let printable: String = (' '..='~').collect();
        let keys = keys(&printable).unwrap();
        let different: HashSet<_> = keys.iter().map(|key| (key.code, key.shift)).collect();
        assert_eq!((keys.len(), different.len()), (95, 95));
    }

    #[test]
    fn uses_the_codes_of_a_real_keyboard() {
        // From linux/input-event-codes.h.
        for (c, code, shift) in [
            ('1', 2, false),
            ('+', 13, true),
            ('q', 16, false),
            ('}', 27, true),
            ('A', 30, true),
            ('\'', 40, false),
            ('~', 41, true),
            ('|', 43, true),
            ('z', 44, false),
            ('?', 53, true),
            (' ', 57, false),
        ] {
            assert_eq!(key(c), Some(Key { code, shift }), "{c}");
        }
    }

    #[test]
    fn presses_nothing_that_does_not_print() {
        // Escape, Backspace, Tab, Enter, Ctrl, both Shifts, Alt, Caps Lock.
        let others = [1, 14, 15, 28, 29, 42, 54, 56, 58];
        for c in '\0'..=char::MAX {
            match key(c) {
                Some(key) => assert!(!others.contains(&key.code) && (' '..='~').contains(&c)),
                None => assert!(!(' '..='~').contains(&c)),
            }
        }
    }

    #[test]
    fn names_the_character_that_it_cannot_type() {
        assert_eq!(keys("caf\u{e9}!"), Err('\u{e9}'));
        assert_eq!(keys("a\nb"), Err('\n'));
    }
}
