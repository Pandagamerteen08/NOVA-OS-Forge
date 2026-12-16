//! Bounded, allocation-free command history.

use crate::{HISTORY_CAPACITY, MAX_COMMAND_LEN};

/// One stored history line.
#[derive(Clone, Copy)]
pub struct HistoryEntry {
    bytes: [u8; MAX_COMMAND_LEN],
    len: u16,
}

const EMPTY_ENTRY: HistoryEntry = HistoryEntry {
    bytes: [0; MAX_COMMAND_LEN],
    len: 0,
};

impl HistoryEntry {
    /// Returns the stored line as text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// A fixed-capacity ring of submitted command lines.
///
/// Every non-empty line is appended; consecutive duplicates are kept, as in a
/// conventional terminal history. When the ring is full the oldest entry is
/// overwritten. Entry numbering starts at one and keeps increasing across
/// overwrites.
#[derive(Clone, Copy)]
pub struct History {
    entries: [HistoryEntry; HISTORY_CAPACITY],
    start: usize,
    len: usize,
    total: u64,
}

impl History {
    /// Creates an empty history.
    pub const fn new() -> Self {
        Self {
            entries: [EMPTY_ENTRY; HISTORY_CAPACITY],
            start: 0,
            len: 0,
            total: 0,
        }
    }

    /// Returns the maximum number of stored entries.
    pub const fn capacity(&self) -> usize {
        HISTORY_CAPACITY
    }

    /// Returns the number of stored entries.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no command line is stored.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds one non-empty line.
    ///
    /// Returns false and stores nothing for an empty or whitespace-only line.
    /// Over-long input is safely truncated at a UTF-8 boundary.
    pub fn add(&mut self, line: &str) -> bool {
        if line.trim().is_empty() {
            return false;
        }

        let mut length = line.len().min(MAX_COMMAND_LEN);

        while length > 0 && !line.is_char_boundary(length) {
            length -= 1;
        }

        let mut entry = EMPTY_ENTRY;
        entry.bytes[..length].copy_from_slice(&line.as_bytes()[..length]);
        entry.len = length as u16;

        if self.len == HISTORY_CAPACITY {
            self.start = (self.start + 1) % HISTORY_CAPACITY;
            self.len -= 1;
        }

        let index = (self.start + self.len) % HISTORY_CAPACITY;
        self.entries[index] = entry;
        self.len += 1;
        self.total += 1;

        true
    }

    /// Returns the entry at chronological index zero (the oldest stored line).
    pub fn get(&self, index: usize) -> Option<&str> {
        if index >= self.len {
            return None;
        }

        let slot = (self.start + index) % HISTORY_CAPACITY;
        Some(self.entries[slot].as_str())
    }

    /// Returns the one-based display number of the entry at `index`.
    pub fn number(&self, index: usize) -> Option<u64> {
        if index >= self.len {
            return None;
        }

        let oldest = self.total - self.len as u64;
        Some(oldest + index as u64 + 1)
    }

    /// Returns an iterator from the oldest stored entry to the newest.
    pub fn iter(&self) -> HistoryIter<'_> {
        HistoryIter {
            history: self,
            index: 0,
        }
    }

    /// Removes every stored entry.
    pub fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
        self.total = 0;
    }
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

/// Iterator over history entries in chronological order.
pub struct HistoryIter<'a> {
    history: &'a History,
    index: usize,
}

impl<'a> Iterator for HistoryIter<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let entry = self.history.get(self.index)?;
        self.index += 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.history.len.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for HistoryIter<'_> {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::vec;
    use std::vec::Vec;

    #[test]
    fn new_history_is_empty() {
        let history = History::new();

        assert!(history.is_empty());
        assert_eq!(history.len(), 0);
        assert_eq!(history.capacity(), HISTORY_CAPACITY);
        assert_eq!(history.get(0), None);
        assert_eq!(history.number(0), None);
        assert_eq!(history.iter().count(), 0);
    }

    #[test]
    fn non_empty_lines_are_numbered_from_one() {
        let mut history = History::new();

        assert!(history.add("help"));
        assert!(history.add("echo hi"));
        assert_eq!(history.len(), 2);
        assert_eq!(history.get(0), Some("help"));
        assert_eq!(history.get(1), Some("echo hi"));
        assert_eq!(history.number(0), Some(1));
        assert_eq!(history.number(1), Some(2));
        assert_eq!(history.iter().collect::<Vec<_>>(), vec!["help", "echo hi"]);
    }

    #[test]
    fn empty_and_whitespace_lines_are_ignored() {
        let mut history = History::new();

        assert!(!history.add(""));
        assert!(!history.add("   \t"));
        assert!(history.is_empty());
    }

    #[test]
    fn duplicates_are_kept() {
        let mut history = History::new();

        assert!(history.add("help"));
        assert!(history.add("help"));
        assert_eq!(history.len(), 2);
        assert_eq!(history.get(0), Some("help"));
        assert_eq!(history.get(1), Some("help"));
    }

    #[test]
    fn ring_drops_oldest_and_keeps_numbering() {
        let mut history = History::new();

        for index in 0..HISTORY_CAPACITY {
            assert!(history.add(&format!("line {index}")));
        }

        assert_eq!(history.len(), HISTORY_CAPACITY);
        assert_eq!(history.get(0), Some("line 0"));
        assert_eq!(history.number(0), Some(1));

        assert!(history.add("line 32"));

        assert_eq!(history.len(), HISTORY_CAPACITY);
        assert_eq!(history.get(0), Some("line 1"));
        assert_eq!(history.get(31), Some("line 32"));
        assert_eq!(history.number(0), Some(2));
        assert_eq!(history.number(31), Some(33));
        assert_eq!(history.iter().count(), HISTORY_CAPACITY);
    }

    #[test]
    fn many_rotations_preserve_order() {
        let mut history = History::new();

        for index in 0..100 {
            history.add(&format!("cmd {index}"));
        }

        let entries: Vec<_> = history.iter().collect();

        assert_eq!(entries.len(), HISTORY_CAPACITY);
        assert_eq!(entries[0], "cmd 68");
        assert_eq!(entries[31], "cmd 99");
        assert_eq!(history.number(0), Some(69));
    }

    #[test]
    fn over_long_lines_are_truncated_safely() {
        let mut history = History::new();
        let line = "a".repeat(MAX_COMMAND_LEN + 50);

        assert!(history.add(&line));
        assert_eq!(history.get(0).unwrap().len(), MAX_COMMAND_LEN);
    }

    #[test]
    fn clear_empties_storage_and_numbering() {
        let mut history = History::new();

        history.add("help");
        history.clear();

        assert!(history.is_empty());
        assert_eq!(history.get(0), None);
        assert!(history.add("version"));
        assert_eq!(history.number(0), Some(1));
    }
}
