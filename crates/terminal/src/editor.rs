//! Bounded, allocation-free editable input line.

use crate::MAX_LINE_LEN;

/// One editable command line with a byte cursor on UTF-8 boundaries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineEditor {
    buffer: [u8; MAX_LINE_LEN],
    len: usize,
    cursor: usize,
}

impl LineEditor {
    /// Creates an empty editor.
    pub const fn new() -> Self {
        Self {
            buffer: [0; MAX_LINE_LEN],
            len: 0,
            cursor: 0,
        }
    }

    /// Returns the current line text.
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.buffer[..self.len]).unwrap_or("")
    }

    /// Returns the line length in bytes.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when the line is empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the cursor byte offset.
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns true when the cursor is at the end of the line.
    pub const fn cursor_at_end(&self) -> bool {
        self.cursor == self.len
    }

    /// Removes all text.
    pub fn clear(&mut self) {
        self.len = 0;
        self.cursor = 0;
    }

    /// Replaces the line with `text` and moves the cursor to the end.
    ///
    /// Over-long text is truncated at a UTF-8 boundary. Control characters
    /// other than spaces are dropped.
    pub fn set_text(&mut self, text: &str) {
        self.clear();

        for character in text.chars() {
            let _ = self.insert_char(character);
        }
    }

    /// Replaces the line and places the cursor at a clamped byte offset.
    pub fn set_text_with_cursor(&mut self, text: &str, cursor: usize) {
        self.set_text(text);

        let mut target = cursor.min(self.len);
        while target > 0 && !self.text().is_char_boundary(target) {
            target -= 1;
        }
        self.cursor = target;
    }

    /// Inserts one printable character at the cursor.
    ///
    /// Returns false for control characters (including newline and tab) and
    /// when the line is already at the 256-byte limit.
    pub fn insert_char(&mut self, character: char) -> bool {
        if character.is_control() {
            return false;
        }

        let mut encoded = [0u8; 4];
        let bytes = character.encode_utf8(&mut encoded).as_bytes();

        if self.len + bytes.len() > MAX_LINE_LEN {
            return false;
        }

        let mut index = self.len;
        while index > self.cursor {
            self.buffer[index + bytes.len() - 1] = self.buffer[index - 1];
            index -= 1;
        }

        self.buffer[self.cursor..self.cursor + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        self.cursor += bytes.len();

        true
    }

    /// Deletes the character before the cursor. Returns false at line start.
    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }

        let previous = self.previous_boundary(self.cursor);
        let removed = self.cursor - previous;
        self.shift_left(self.cursor, removed);
        self.cursor = previous;

        true
    }

    /// Deletes the character under the cursor. Returns false at line end.
    pub fn delete(&mut self) -> bool {
        if self.cursor >= self.len {
            return false;
        }

        let next = self.next_boundary(self.cursor);
        let removed = next - self.cursor;
        self.shift_left(next, removed);

        true
    }

    /// Moves the cursor one character left.
    pub fn move_left(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }

        self.cursor = self.previous_boundary(self.cursor);
        true
    }

    /// Moves the cursor one character right.
    pub fn move_right(&mut self) -> bool {
        if self.cursor >= self.len {
            return false;
        }

        self.cursor = self.next_boundary(self.cursor);
        true
    }

    /// Moves the cursor to the start of the line.
    pub fn home(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }

        self.cursor = 0;
        true
    }

    /// Moves the cursor to the end of the line.
    pub fn end(&mut self) -> bool {
        if self.cursor == self.len {
            return false;
        }

        self.cursor = self.len;
        true
    }

    fn shift_left(&mut self, from: usize, removed: usize) {
        let mut index = from;
        while index < self.len {
            self.buffer[index - removed] = self.buffer[index];
            index += 1;
        }

        self.len -= removed;
    }

    fn previous_boundary(&self, mut index: usize) -> usize {
        index = index.saturating_sub(1);

        while index > 0 && (self.buffer[index] & 0xc0) == 0x80 {
            index -= 1;
        }

        index
    }

    fn next_boundary(&self, mut index: usize) -> usize {
        index = (index + 1).min(self.len);

        while index < self.len && (self.buffer[index] & 0xc0) == 0x80 {
            index += 1;
        }

        index
    }
}

impl Default for LineEditor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with(text: &str) -> LineEditor {
        let mut editor = LineEditor::new();
        editor.set_text(text);
        editor
    }

    #[test]
    fn new_editor_is_empty() {
        let editor = LineEditor::new();

        assert!(editor.is_empty());
        assert_eq!(editor.len(), 0);
        assert_eq!(editor.cursor(), 0);
        assert_eq!(editor.text(), "");
        assert!(editor.cursor_at_end());
    }

    #[test]
    fn insert_char_appends_and_advances_cursor() {
        let mut editor = LineEditor::new();

        assert!(editor.insert_char('h'));
        assert!(editor.insert_char('i'));
        assert_eq!(editor.text(), "hi");
        assert_eq!(editor.cursor(), 2);
        assert!(editor.cursor_at_end());
    }

    #[test]
    fn insert_char_at_middle_shifts_text() {
        let mut editor = editor_with("helo");

        editor.move_left();
        editor.move_left();
        assert!(editor.insert_char('l'));

        assert_eq!(editor.text(), "hello");
        assert_eq!(editor.cursor(), 3);
    }

    #[test]
    fn backspace_removes_character_before_cursor() {
        let mut editor = editor_with("abc");

        editor.move_left();
        assert!(editor.backspace());

        assert_eq!(editor.text(), "ac");
        assert_eq!(editor.cursor(), 1);
        assert!(editor.backspace());
        assert!(!editor.backspace());
        assert_eq!(editor.text(), "c");
    }

    #[test]
    fn delete_removes_character_at_cursor() {
        let mut editor = editor_with("abc");

        editor.home();
        assert!(editor.delete());
        assert_eq!(editor.text(), "bc");
        assert_eq!(editor.cursor(), 0);
        assert!(editor.delete());
        assert!(editor.delete());
        assert!(!editor.delete());
        assert!(editor.is_empty());
    }

    #[test]
    fn left_right_home_end_move_within_bounds() {
        let mut editor = editor_with("nova");

        assert!(!editor.end());
        assert!(editor.move_left());
        assert_eq!(editor.cursor(), 3);
        assert!(editor.home());
        assert_eq!(editor.cursor(), 0);
        assert!(!editor.move_left());
        assert!(!editor.home());
        assert!(editor.move_right());
        assert_eq!(editor.cursor(), 1);
        assert!(editor.end());
        assert_eq!(editor.cursor(), 4);
        assert!(!editor.move_right());
        assert!(!editor.end());
    }

    #[test]
    fn newline_and_tab_are_rejected() {
        let mut editor = LineEditor::new();

        assert!(!editor.insert_char('\n'));
        assert!(!editor.insert_char('\t'));
        assert!(!editor.insert_char('\0'));
        assert!(editor.is_empty());
    }

    #[test]
    fn line_length_is_bounded() {
        let mut editor = LineEditor::new();

        for _ in 0..MAX_LINE_LEN {
            assert!(editor.insert_char('a'));
        }

        assert_eq!(editor.len(), MAX_LINE_LEN);
        assert!(!editor.insert_char('b'));
        assert_eq!(editor.len(), MAX_LINE_LEN);
    }

    #[test]
    fn utf8_editing_stays_on_character_boundaries() {
        let mut editor = editor_with("a\u{e9}b");

        assert_eq!(editor.len(), 4);
        assert!(editor.move_left());
        assert_eq!(editor.cursor(), 3);
        assert!(editor.backspace());
        assert_eq!(editor.text(), "ab");
        assert_eq!(editor.cursor(), 1);
        assert!(editor.delete());
        assert_eq!(editor.text(), "a");
        assert_eq!(editor.cursor(), 1);
        assert!(editor.insert_char('\u{20ac}'));
        assert_eq!(editor.text(), "a\u{20ac}");
        assert_eq!(editor.len(), 4);
    }

    #[test]
    fn set_text_with_cursor_clamps_and_aligns() {
        let mut editor = LineEditor::new();

        editor.set_text_with_cursor("a\u{e9}b", 2);
        assert_eq!(editor.cursor(), 1);

        editor.set_text_with_cursor("abc", 99);
        assert_eq!(editor.cursor(), 3);

        editor.set_text_with_cursor("abc", 0);
        assert_eq!(editor.cursor(), 0);
    }

    #[test]
    fn set_text_truncates_at_a_character_boundary() {
        let mut editor = LineEditor::new();
        let text = "\u{e9}".repeat(MAX_LINE_LEN);

        editor.set_text(&text);

        assert!(editor.len() <= MAX_LINE_LEN);
        assert!(editor.text().is_char_boundary(editor.len()));
        assert!(core::str::from_utf8(editor.text().as_bytes()).is_ok());
    }
}
