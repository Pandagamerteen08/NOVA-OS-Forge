//! Bounded text-grid screen with scrollback.

/// Number of visible text columns.
pub const SCREEN_COLS: usize = 128;

/// Number of visible text rows.
pub const SCREEN_ROWS: usize = 48;

/// Maximum number of scrolled-off lines kept in the scrollback ring.
pub const SCROLLBACK_CAPACITY: usize = 256;

/// Default cell attribute (primary text).
pub const ATTR_DEFAULT: u8 = 0;

/// NOVA accent attribute (prompt and headings).
pub const ATTR_ACCENT: u8 = 1;

/// Secondary or dim attribute (hints and usage lines).
pub const ATTR_DIM: u8 = 2;

/// Error attribute (invalid input and failed commands).
pub const ATTR_ERROR: u8 = 3;

/// One character cell in the text grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    /// ASCII character byte; non-ASCII output is replaced with `?`.
    pub ch: u8,
    /// Colour/style attribute; see the `ATTR_*` constants.
    pub attr: u8,
}

impl Cell {
    /// A blank cell with default attributes.
    pub const BLANK: Self = Self {
        ch: b' ',
        attr: ATTR_DEFAULT,
    };
}

/// One scrolled-off line retained for scrollback.
#[derive(Clone, Copy)]
pub struct ScrollbackLine {
    cells: [Cell; SCREEN_COLS],
}

impl ScrollbackLine {
    const BLANK: Self = Self {
        cells: [Cell::BLANK; SCREEN_COLS],
    };

    /// Returns one cell of the line, or a blank cell outside the grid.
    pub fn cell(&self, col: usize) -> Cell {
        self.cells.get(col).copied().unwrap_or(Cell::BLANK)
    }
}

/// Fixed-size 128x48 text grid with a 256-line scrollback ring.
///
/// The cursor column may equal [`SCREEN_COLS`] after the last text column has
/// been written. The next printable character wraps to the next line. This
/// deferred wrap keeps an exactly full line from producing a blank line when
/// its newline arrives.
#[derive(Clone, Copy)]
pub struct Screen {
    cells: [[Cell; SCREEN_COLS]; SCREEN_ROWS],
    scrollback: [ScrollbackLine; SCROLLBACK_CAPACITY],
    scrollback_start: usize,
    scrollback_len: usize,
    scroll_count: u64,
    cursor_row: usize,
    cursor_col: usize,
}

impl Screen {
    /// Creates a blank screen with the cursor at the top-left cell.
    pub const fn new() -> Self {
        Self {
            cells: [[Cell::BLANK; SCREEN_COLS]; SCREEN_ROWS],
            scrollback: [ScrollbackLine::BLANK; SCROLLBACK_CAPACITY],
            scrollback_start: 0,
            scrollback_len: 0,
            scroll_count: 0,
            cursor_row: 0,
            cursor_col: 0,
        }
    }

    /// Returns the number of columns.
    pub const fn cols(&self) -> usize {
        SCREEN_COLS
    }

    /// Returns the number of visible rows.
    pub const fn rows(&self) -> usize {
        SCREEN_ROWS
    }

    /// Returns one visible cell. Out-of-range coordinates return a blank cell.
    pub fn cell(&self, row: usize, col: usize) -> Cell {
        self.cells
            .get(row)
            .and_then(|line| line.get(col))
            .copied()
            .unwrap_or(Cell::BLANK)
    }

    /// Returns the cursor position as `(row, column)`.
    pub const fn cursor(&self) -> (usize, usize) {
        (self.cursor_row, self.cursor_col)
    }

    /// Sets the cursor position, clamped to the grid.
    pub fn set_cursor(&mut self, row: usize, col: usize) {
        self.cursor_row = row.min(SCREEN_ROWS - 1);
        self.cursor_col = col.min(SCREEN_COLS);
    }

    /// Returns the number of stored scrollback lines.
    pub const fn scrollback_len(&self) -> usize {
        self.scrollback_len
    }

    /// Returns one scrollback line by chronological index (zero = oldest).
    pub fn scrollback_line(&self, index: usize) -> Option<&ScrollbackLine> {
        if index >= self.scrollback_len {
            return None;
        }

        let slot = (self.scrollback_start + index) % SCROLLBACK_CAPACITY;
        Some(&self.scrollback[slot])
    }

    /// Returns the number of times the screen has scrolled.
    pub const fn scroll_count(&self) -> u64 {
        self.scroll_count
    }

    /// Clears the visible grid and moves the cursor to the top-left corner.
    ///
    /// The scrollback ring is kept; use [`Screen::clear_scrollback`] to remove
    /// it too.
    pub fn clear(&mut self) {
        self.cells = [[Cell::BLANK; SCREEN_COLS]; SCREEN_ROWS];
        self.cursor_row = 0;
        self.cursor_col = 0;
    }

    /// Removes every scrollback line without changing the visible grid.
    pub fn clear_scrollback(&mut self) {
        self.scrollback = [ScrollbackLine::BLANK; SCROLLBACK_CAPACITY];
        self.scrollback_start = 0;
        self.scrollback_len = 0;
    }

    /// Blanks every row from `first_row` to the bottom and places the cursor
    /// at the start of `first_row`.
    pub fn clear_rows_from(&mut self, first_row: usize) {
        let start = first_row.min(SCREEN_ROWS);

        for row in self.cells.iter_mut().skip(start) {
            *row = [Cell::BLANK; SCREEN_COLS];
        }

        self.cursor_row = start.min(SCREEN_ROWS - 1);
        self.cursor_col = 0;
    }

    /// Moves to the start of the next line, scrolling when at the bottom.
    pub fn newline(&mut self) {
        self.cursor_col = 0;
        self.advance_row();
    }

    /// Inserts one printable character with an attribute.
    ///
    /// `\n` performs a newline, `\r` is ignored and `\t` advances to the next
    /// four-column tab stop. Other control characters become a space.
    pub fn put_char(&mut self, character: char, attr: u8) {
        match character {
            '\n' => {
                self.newline();
                return;
            }
            '\r' => return,
            '\t' => {
                let spaces = 4 - (self.cursor_col % 4);
                for _ in 0..spaces {
                    self.put_char(' ', attr);
                }
                return;
            }
            _ => {}
        }

        if self.cursor_col >= SCREEN_COLS {
            self.cursor_col = 0;
            self.advance_row();
        }

        let code = if character.is_ascii() && !character.is_ascii_control() {
            character as u8
        } else if character == ' ' {
            b' '
        } else {
            b'?'
        };

        self.cells[self.cursor_row][self.cursor_col] = Cell { ch: code, attr };
        self.cursor_col += 1;
    }

    /// Writes text without adding a trailing newline. Embedded `\n` starts a
    /// new line.
    pub fn write_text(&mut self, text: &str, attr: u8) {
        for character in text.chars() {
            self.put_char(character, attr);
        }
    }

    /// Writes one line of output and advances to the next line.
    ///
    /// Long lines wrap at the grid width. An empty string writes one blank
    /// line. A line that exactly fills the width advances once, not twice.
    pub fn append_line(&mut self, text: &str, attr: u8) {
        if text.is_empty() {
            self.newline();
            return;
        }

        let mut pending = false;

        for character in text.chars() {
            match character {
                '\n' => {
                    self.newline();
                    pending = false;
                }
                '\r' => {}
                _ => {
                    self.put_char(character, attr);
                    pending = true;
                }
            }
        }

        if pending && self.cursor_col > 0 {
            self.newline();
        }
    }

    fn advance_row(&mut self) {
        if self.cursor_row + 1 < SCREEN_ROWS {
            self.cursor_row += 1;
        } else {
            self.scroll_up();
            self.cursor_row = SCREEN_ROWS - 1;
        }
    }

    fn scroll_up(&mut self) {
        let top = ScrollbackLine {
            cells: self.cells[0],
        };

        if self.scrollback_len == SCROLLBACK_CAPACITY {
            self.scrollback[self.scrollback_start] = top;
            self.scrollback_start = (self.scrollback_start + 1) % SCROLLBACK_CAPACITY;
        } else {
            let slot = (self.scrollback_start + self.scrollback_len) % SCROLLBACK_CAPACITY;
            self.scrollback[slot] = top;
            self.scrollback_len += 1;
        }

        for row in 1..SCREEN_ROWS {
            self.cells[row - 1] = self.cells[row];
        }

        self.cells[SCREEN_ROWS - 1] = [Cell::BLANK; SCREEN_COLS];
        self.scroll_count = self.scroll_count.wrapping_add(1);
        self.cursor_col = 0;
    }
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::string::{String, ToString};

    fn row_text(screen: &Screen, row: usize) -> String {
        let mut result = String::new();

        for col in 0..SCREEN_COLS {
            let cell = screen.cell(row, col);
            result.push(cell.ch as char);
        }

        result.trim_end().to_string()
    }

    #[test]
    fn new_screen_is_blank_with_cursor_at_origin() {
        let screen = Screen::new();

        assert_eq!(screen.cols(), 128);
        assert_eq!(screen.rows(), 48);
        assert_eq!(screen.cursor(), (0, 0));
        assert_eq!(screen.scrollback_len(), 0);
        assert_eq!(screen.scroll_count(), 0);
        assert_eq!(screen.cell(0, 0), Cell::BLANK);
        assert_eq!(row_text(&screen, 0), "");
    }

    #[test]
    fn put_char_and_newline_build_lines() {
        let mut screen = Screen::new();

        screen.write_text("hello", ATTR_DEFAULT);
        assert_eq!(row_text(&screen, 0), "hello");
        assert_eq!(screen.cursor(), (0, 5));

        screen.newline();
        screen.write_text("nova", ATTR_ACCENT);
        assert_eq!(screen.cursor(), (1, 4));
        assert_eq!(row_text(&screen, 1), "nova");
        assert_eq!(screen.cell(1, 0).attr, ATTR_ACCENT);
    }

    #[test]
    fn append_line_adds_a_newline() {
        let mut screen = Screen::new();

        screen.append_line("help", ATTR_DEFAULT);
        screen.append_line("echo hi", ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "help");
        assert_eq!(row_text(&screen, 1), "echo hi");
        assert_eq!(screen.cursor(), (2, 0));
    }

    #[test]
    fn append_empty_line_advances_one_row() {
        let mut screen = Screen::new();

        screen.append_line("", ATTR_DEFAULT);
        screen.append_line("x", ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "");
        assert_eq!(row_text(&screen, 1), "x");
        assert_eq!(screen.cursor(), (2, 0));
    }

    #[test]
    fn long_lines_wrap_and_exact_width_does_not_add_blank_line() {
        let mut screen = Screen::new();
        let exact = "a".repeat(SCREEN_COLS);

        screen.append_line(&exact, ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), exact);
        assert_eq!(row_text(&screen, 1), "");
        assert_eq!(screen.cursor(), (1, 0));

        screen.append_line("next", ATTR_DEFAULT);
        assert_eq!(row_text(&screen, 1), "next");
        assert_eq!(screen.cursor(), (2, 0));
    }

    #[test]
    fn long_line_wraps_to_following_row() {
        let mut screen = Screen::new();
        let line = "b".repeat(SCREEN_COLS + 3);

        screen.append_line(&line, ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "b".repeat(SCREEN_COLS));
        assert_eq!(row_text(&screen, 1), "bbb");
        assert_eq!(screen.cursor(), (2, 0));
    }

    #[test]
    fn embedded_newlines_are_preserved() {
        let mut screen = Screen::new();

        screen.append_line("one\ntwo", ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "one");
        assert_eq!(row_text(&screen, 1), "two");
        assert_eq!(screen.cursor(), (2, 0));
    }

    #[test]
    fn scrolling_at_bottom_retains_scrollback() {
        let mut screen = Screen::new();

        for row in 0..SCREEN_ROWS {
            screen.append_line(&format!("line {row}"), ATTR_DEFAULT);
        }

        assert_eq!(screen.cursor().0, SCREEN_ROWS - 1);
        assert_eq!(screen.scrollback_len(), 1);
        assert_eq!(screen.scroll_count(), 1);
        assert_eq!(row_text(&screen, 0), "line 1");

        let oldest = screen.scrollback_line(0).unwrap();
        let mut text = String::new();
        for col in 0..SCREEN_COLS {
            text.push(oldest.cell(col).ch as char);
        }
        assert_eq!(text.trim_end(), "line 0");
    }

    #[test]
    fn scrollback_ring_is_bounded_and_keeps_chronological_order() {
        let mut screen = Screen::new();
        let extra = 10;

        for row in 0..(SCREEN_ROWS + SCROLLBACK_CAPACITY + extra) {
            screen.append_line(&format!("line {row}"), ATTR_DEFAULT);
        }

        assert_eq!(screen.scrollback_len(), SCROLLBACK_CAPACITY);
        let first = screen.scrollback_line(0).unwrap();

        let mut oldest = String::new();
        for col in 0..SCREEN_COLS {
            oldest.push(first.cell(col).ch as char);
        }
        let total_lines = SCREEN_ROWS + SCROLLBACK_CAPACITY + extra;
        let expected_oldest_index = total_lines - (SCREEN_ROWS - 1) - SCROLLBACK_CAPACITY;
        let expected_oldest = format!("line {expected_oldest_index}");
        assert_eq!(oldest.trim_end(), expected_oldest);
    }

    #[test]
    fn clear_blanks_the_screen_but_keeps_scrollback() {
        let mut screen = Screen::new();

        for row in 0..(SCREEN_ROWS + 2) {
            screen.append_line(&format!("line {row}"), ATTR_ERROR);
        }

        let before = screen.scrollback_len();
        screen.clear();

        assert_eq!(screen.cursor(), (0, 0));
        assert_eq!(row_text(&screen, 0), "");
        assert_eq!(screen.scrollback_len(), before);

        screen.clear_scrollback();
        assert_eq!(screen.scrollback_len(), 0);
    }

    #[test]
    fn clear_rows_from_blanks_lower_rows_only() {
        let mut screen = Screen::new();

        screen.append_line("top", ATTR_DEFAULT);
        screen.append_line("middle", ATTR_DEFAULT);
        screen.append_line("bottom", ATTR_DEFAULT);

        screen.clear_rows_from(1);

        assert_eq!(row_text(&screen, 0), "top");
        assert_eq!(row_text(&screen, 1), "");
        assert_eq!(row_text(&screen, 2), "");
        assert_eq!(screen.cursor(), (1, 0));
    }

    #[test]
    fn tabs_advance_to_four_column_stops() {
        let mut screen = Screen::new();

        screen.write_text("a\tb", ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "a   b");
        assert_eq!(screen.cursor(), (0, 5));
    }

    #[test]
    fn non_ascii_characters_become_question_marks() {
        let mut screen = Screen::new();

        screen.write_text("caf\u{e9}", ATTR_DEFAULT);

        assert_eq!(row_text(&screen, 0), "caf?");
    }
}
