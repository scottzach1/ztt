//! Earlier dictations. They only ever exist in the daemon's memory.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// The number stays the same for as long as the entry exists, so that it still means the
/// same one if another dictation ends while a menu is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub number: u64,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct History {
    limit: usize,
    last_number: u64,
    /// Newest first.
    entries: VecDeque<Entry>,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.entries.truncate(limit);
    }

    pub fn add(&mut self, text: String) {
        self.last_number += 1;
        self.entries.push_front(Entry {
            number: self.last_number,
            text,
        });
        self.entries.truncate(self.limit);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The text with this number, or the newest.
    pub fn text(&self, number: Option<u64>) -> Result<&str, String> {
        let entry = match number {
            Some(number) => self.entries.iter().find(|entry| entry.number == number),
            None => self.entries.front(),
        };
        entry
            .map(|entry| entry.text.as_str())
            .ok_or_else(|| match number {
                Some(number) => format!("there is no dictation {number}"),
                None => "there are no dictations yet".into(),
            })
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.entries.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_the_oldest_and_keeps_numbers() {
        let mut history = History::new(2);
        assert!(history.text(None).is_err());
        for text in ["a", "b", "c"] {
            history.add(text.into());
        }
        assert_eq!(history.text(None), Ok("c"));
        assert_eq!(history.text(Some(2)), Ok("b"));
        assert!(history.text(Some(1)).is_err());
        history.set_limit(1);
        assert_eq!(
            history.entries(),
            [Entry {
                number: 3,
                text: "c".into()
            }]
        );
        history.clear();
        history.add("d".into());
        assert_eq!(history.text(Some(4)), Ok("d"));
    }

    #[test]
    fn can_be_off() {
        let mut history = History::new(0);
        history.add("a".into());
        assert_eq!(history.entries(), []);
    }
}
