//! One terminal session: screen, editor, history and command execution.
//!
//! The session owns all mutable state for one terminal view. Future tabs can
//! create separate sessions without changing the parser, registry or command
//! handlers.

use crate::editor::LineEditor;
use crate::history::History;
use crate::info::TerminalInfo;
use crate::parser::parse;
use crate::registry::{
    CommandAction, CommandContext, CompletionSet, OutputSink, completion_candidates, run_command,
};
use crate::screen::{
    ATTR_ACCENT, ATTR_DEFAULT, ATTR_DIM, ATTR_ERROR, SCREEN_COLS, SCREEN_ROWS, Screen,
};
use crate::{MAX_COMMAND_LEN, TERMINAL_VERSION_LINE};

/// Primary terminal prompt.
pub const PROMPT: &str = "nova> ";

/// Keys that the host or kernel input layer maps into terminal editing keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditKey {
    /// A printable character to insert into the input line.
    Char(char),
    /// Submit the current input line.
    Enter,
    /// Delete the character before the cursor.
    Backspace,
    /// Delete the character under the cursor.
    Delete,
    /// Move the cursor one character left.
    Left,
    /// Move the cursor one character right.
    Right,
    /// Move the cursor to the start of the line.
    Home,
    /// Move the cursor to the end of the line.
    End,
    /// Recall the previous history entry.
    Up,
    /// Recall the next history entry or the saved draft.
    Down,
    /// Complete the command name from the registry.
    Tab,
}

/// What a key press did to the session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyOutcome {
    /// The key had no effect.
    Ignored,
    /// The input line was edited or its cursor moved.
    Edited,
    /// A non-clear command line was submitted.
    Submitted,
    /// A `clear` command cleared the screen.
    Clear,
    /// The submitted line failed to parse.
    ParseError,
}

struct ScreenSink<'a> {
    screen: &'a mut Screen,
}

impl OutputSink for ScreenSink<'_> {
    fn write(&mut self, text: &str, attr: u8) {
        self.screen.write_text(text, attr);
    }

    fn end_line(&mut self) {
        self.screen.newline();
    }
}

/// One terminal session.
#[derive(Clone, Copy)]
pub struct Session {
    /// Visible text grid and scrollback.
    pub screen: Screen,
    /// Bounded command history.
    pub history: History,
    editor: LineEditor,
    version_line: &'static str,
    info: TerminalInfo,
    prompt_origin_row: usize,
    input_active: bool,
    history_index: Option<usize>,
    draft: LineEditor,
    last_submitted: [u8; MAX_COMMAND_LEN],
    last_submitted_len: usize,
}

impl Session {
    /// Creates a blank session with the compiled-in version line.
    pub const fn new() -> Self {
        Self {
            screen: Screen::new(),
            history: History::new(),
            editor: LineEditor::new(),
            version_line: TERMINAL_VERSION_LINE,
            info: TerminalInfo::UNAVAILABLE,
            prompt_origin_row: 0,
            input_active: false,
            history_index: None,
            draft: LineEditor::new(),
            last_submitted: [0; MAX_COMMAND_LEN],
            last_submitted_len: 0,
        }
    }

    /// Creates a session whose `version` command prints `version_line`.
    pub const fn with_version_line(version_line: &'static str) -> Self {
        let mut session = Self::new();
        session.version_line = version_line;
        session
    }

    /// Clears the screen, prints the welcome banner and shows the first
    /// prompt.
    pub fn start(&mut self) {
        self.screen.clear();
        self.screen.append_line(self.version_line, ATTR_ACCENT);
        self.screen
            .append_line("Type 'help' for available commands.", ATTR_DIM);
        self.screen.newline();
        self.show_prompt();
    }

    /// Returns the version line printed by the welcome banner.
    pub const fn version_line(&self) -> &'static str {
        self.version_line
    }

    /// Replaces the read-only kernel information snapshot used by the next
    /// submitted command.
    pub fn set_info(&mut self, info: TerminalInfo) {
        self.info = info;
    }

    /// Returns the current input line editor.
    pub const fn editor(&self) -> &LineEditor {
        &self.editor
    }

    /// Returns true while a prompt is waiting for input.
    pub const fn input_active(&self) -> bool {
        self.input_active
    }

    /// Returns the most recently submitted line, or an empty string.
    pub fn last_submitted(&self) -> &str {
        core::str::from_utf8(&self.last_submitted[..self.last_submitted_len]).unwrap_or("")
    }

    /// Applies one editing key.
    pub fn handle_key(&mut self, key: EditKey) -> KeyOutcome {
        if !self.input_active {
            if key == EditKey::Enter {
                self.show_prompt();
            }
            return KeyOutcome::Ignored;
        }

        match key {
            EditKey::Char(character) => {
                if self.editor.insert_char(character) {
                    self.history_index = None;
                    self.redraw_input();
                    KeyOutcome::Edited
                } else {
                    KeyOutcome::Ignored
                }
            }
            EditKey::Enter => self.submit(),
            EditKey::Backspace => {
                let changed = self.editor.backspace();
                self.edit_result(changed)
            }
            EditKey::Delete => {
                let changed = self.editor.delete();
                self.edit_result(changed)
            }
            EditKey::Left => {
                let changed = self.editor.move_left();
                self.edit_result(changed)
            }
            EditKey::Right => {
                let changed = self.editor.move_right();
                self.edit_result(changed)
            }
            EditKey::Home => {
                let changed = self.editor.home();
                self.edit_result(changed)
            }
            EditKey::End => {
                let changed = self.editor.end();
                self.edit_result(changed)
            }
            EditKey::Up => {
                if self.history_previous() {
                    self.redraw_input();
                    KeyOutcome::Edited
                } else {
                    KeyOutcome::Ignored
                }
            }
            EditKey::Down => {
                if self.history_next() {
                    self.redraw_input();
                    KeyOutcome::Edited
                } else {
                    KeyOutcome::Ignored
                }
            }
            EditKey::Tab => {
                self.complete();
                KeyOutcome::Edited
            }
        }
    }

    /// Types every character of `text`, as if each key was pressed in order.
    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            let _ = self.handle_key(EditKey::Char(character));
        }
    }

    /// Shows an accent notice line without discarding the current input.
    ///
    /// The active input line is committed visually, the notice is appended and
    /// a fresh prompt is shown with the same editor text and cursor restored.
    /// This is used for the NOVA Ctrl+Alt+T focus notification.
    pub fn show_notice(&mut self, text: &str) {
        if !self.input_active {
            self.screen.append_line(text, ATTR_ACCENT);
            self.show_prompt();
            return;
        }

        let saved = self.editor;
        let cursor = saved.cursor();

        self.finish_input_line();
        self.screen.append_line(text, ATTR_ACCENT);
        self.show_prompt();
        self.editor = saved;
        self.editor.set_text_with_cursor(saved.text(), cursor);
        self.redraw_input();
    }

    fn edit_result(&mut self, changed: bool) -> KeyOutcome {
        if changed {
            self.history_index = None;
            self.redraw_input();
            KeyOutcome::Edited
        } else {
            KeyOutcome::Ignored
        }
    }

    fn show_prompt(&mut self) {
        if self.screen.cursor().1 != 0 {
            self.screen.newline();
        }

        self.prompt_origin_row = self.screen.cursor().0;
        self.input_active = true;
        self.history_index = None;
        self.editor.clear();
        self.draft.clear();
        self.redraw_input();
    }

    fn redraw_input(&mut self) {
        if !self.input_active {
            return;
        }

        let origin = self.prompt_origin_row.min(SCREEN_ROWS - 1);
        let scroll_before = self.screen.scroll_count();

        self.screen.clear_rows_from(origin);
        self.screen.set_cursor(origin, 0);

        for character in PROMPT.chars() {
            self.screen.put_char(character, ATTR_ACCENT);
        }

        let cursor = self.editor.cursor();
        let mut caret = self.screen.cursor();
        let text = self.editor.text();

        for (index, character) in text.char_indices() {
            if index == cursor {
                caret = self.screen.cursor();
            }
            self.screen.put_char(character, ATTR_DEFAULT);
        }

        if cursor >= text.len() {
            caret = self.screen.cursor();
        }

        let scrolled = self.screen.scroll_count().wrapping_sub(scroll_before) as usize;
        let adjusted_origin = origin.saturating_sub(scrolled);
        self.prompt_origin_row = adjusted_origin;

        let caret_row = caret.0.saturating_sub(scrolled);
        self.screen.set_cursor(caret_row, caret.1);
    }

    fn finish_input_line(&mut self) {
        if !self.input_active {
            return;
        }

        let origin = self.prompt_origin_row.min(SCREEN_ROWS - 1);
        let scroll_before = self.screen.scroll_count();

        self.screen.clear_rows_from(origin);
        self.screen.set_cursor(origin, 0);

        for character in PROMPT.chars() {
            self.screen.put_char(character, ATTR_ACCENT);
        }

        let text = self.editor.text();
        for character in text.chars() {
            self.screen.put_char(character, ATTR_DEFAULT);
        }

        self.screen.newline();

        let scrolled = self.screen.scroll_count().wrapping_sub(scroll_before) as usize;
        self.prompt_origin_row = origin.saturating_sub(scrolled).min(SCREEN_ROWS - 1);
        self.input_active = false;
    }

    fn submit(&mut self) -> KeyOutcome {
        let mut line_buffer = [0u8; MAX_COMMAND_LEN];
        let text = self.editor.text();
        let length = text.len().min(MAX_COMMAND_LEN);
        line_buffer[..length].copy_from_slice(&text.as_bytes()[..length]);
        let line = core::str::from_utf8(&line_buffer[..length]).unwrap_or("");

        self.last_submitted = line_buffer;
        self.last_submitted_len = length;

        self.finish_input_line();
        self.editor.clear();
        self.history_index = None;
        self.draft.clear();

        if line.trim().is_empty() {
            self.show_prompt();
            return KeyOutcome::Submitted;
        }

        self.history.add(line);

        let parsed = match parse(line) {
            Ok(parsed) => parsed,
            Err(error) => {
                let mut sink = ScreenSink {
                    screen: &mut self.screen,
                };
                sink.write("nova: ", ATTR_ERROR);
                sink.write(error.message(), ATTR_ERROR);
                sink.end_line();
                self.show_prompt();
                return KeyOutcome::ParseError;
            }
        };

        let action = {
            let context = CommandContext {
                history: &self.history,
                version_line: self.version_line,
                info: &self.info,
            };
            let mut sink = ScreenSink {
                screen: &mut self.screen,
            };
            run_command(&parsed, &context, &mut sink)
        };

        if action == CommandAction::Clear {
            self.screen.clear();
        }

        self.show_prompt();

        if action == CommandAction::Clear {
            KeyOutcome::Clear
        } else {
            KeyOutcome::Submitted
        }
    }

    fn history_previous(&mut self) -> bool {
        let length = self.history.len();

        if length == 0 {
            return false;
        }

        match self.history_index {
            None => {
                self.draft
                    .set_text_with_cursor(self.editor.text(), self.editor.cursor());
                self.history_index = Some(length - 1);
                self.load_history(length - 1);
                true
            }
            Some(index) if index > 0 => {
                self.history_index = Some(index - 1);
                self.load_history(index - 1);
                true
            }
            Some(_) => false,
        }
    }

    fn history_next(&mut self) -> bool {
        let length = self.history.len();

        match self.history_index {
            Some(index) if index + 1 < length => {
                self.history_index = Some(index + 1);
                self.load_history(index + 1);
                true
            }
            Some(_) => {
                self.history_index = None;
                self.editor = self.draft;
                true
            }
            None => false,
        }
    }

    fn load_history(&mut self, index: usize) {
        if let Some(entry) = self.history.get(index) {
            self.editor.set_text(entry);
            self.editor.end();
        }
    }

    fn complete(&mut self) {
        let original = self.editor;
        let prefix = original.text();

        if prefix
            .chars()
            .any(|character| character.is_whitespace() || character == '"' || character == '\'')
        {
            return;
        }

        let completions = completion_candidates(prefix);

        if completions.len() == 1 {
            if let Some(name) = completions.get(0) {
                self.editor.set_text(name);
                self.editor.end();
                let _ = self.editor.insert_char(' ');
                self.history_index = None;
                self.redraw_input();
            }
            return;
        }

        if completions.len() > 1 {
            self.finish_input_line();
            self.write_candidates(&completions);
            self.screen.newline();

            if self.screen.cursor().1 != 0 {
                self.screen.newline();
            }

            self.prompt_origin_row = self.screen.cursor().0;
            self.input_active = true;
            self.editor = original;
            self.history_index = None;
            self.redraw_input();
        }
    }

    fn write_candidates(&mut self, completions: &CompletionSet) {
        for (index, name) in completions.as_slice().iter().enumerate() {
            if index > 0 {
                self.screen.write_text("  ", ATTR_DIM);
            }
            self.screen.write_text(name, ATTR_DIM);
        }
    }

    /// Renders the visible screen as rows of 128 ASCII bytes into `rows`.
    ///
    /// `rows` must hold `SCREEN_ROWS * SCREEN_COLS` bytes. The helper is
    /// allocation-free and convenient for host tests.
    pub fn copy_cells(&self, cells: &mut [crate::screen::Cell]) -> bool {
        if cells.len() < SCREEN_ROWS * SCREEN_COLS {
            return false;
        }

        for row in 0..SCREEN_ROWS {
            for col in 0..SCREEN_COLS {
                cells[row * SCREEN_COLS + col] = self.screen.cell(row, col);
            }
        }

        true
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HISTORY_CAPACITY;
    use crate::screen::SCREEN_COLS;
    use std::format;
    use std::string::String;

    fn visible_text(session: &Session) -> String {
        let mut text = String::new();

        for row in 0..SCREEN_ROWS {
            let mut line = String::new();
            for col in 0..SCREEN_COLS {
                line.push(session.screen.cell(row, col).ch as char);
            }
            text.push_str(line.trim_end());
            text.push('\n');
        }

        text
    }

    fn run_line(session: &mut Session, line: &str) -> KeyOutcome {
        session.type_text(line);
        session.handle_key(EditKey::Enter)
    }

    #[test]
    fn start_prints_banner_and_prompt_with_accent() {
        let mut session = Session::new();
        session.start();

        let text = visible_text(&session);
        assert!(text.contains("NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x0410)"));
        assert!(text.contains("Type 'help' for available commands."));
        assert!(text.contains("nova>"));
        assert_eq!(session.screen.cell(3, 0).attr, ATTR_ACCENT);
        assert_eq!(session.editor().text(), "");
        assert!(session.input_active());
        assert_eq!(session.screen.cursor(), (3, PROMPT.len()));
    }

    #[test]
    fn typing_echo_quotes_and_enter_prints_output() {
        let mut session = Session::new();
        session.start();

        assert_eq!(
            run_line(&mut session, r#"echo "hello world" 'nova'"#),
            KeyOutcome::Submitted
        );

        let text = visible_text(&session);
        assert!(text.contains("nova> echo \"hello world\" 'nova'"));
        assert!(text.contains("hello world nova"));
        assert!(text.contains("nova> "));
        assert_eq!(session.last_submitted(), r#"echo "hello world" 'nova'"#);
    }

    #[test]
    fn help_command_lists_complete_registry() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "help");
        let text = visible_text(&session);

        for name in [
            "about",
            "clear",
            "echo",
            "help",
            "history",
            "memory",
            "processes",
            "system",
            "uptime",
            "version",
        ] {
            assert!(text.contains(name), "missing {name}");
        }
        assert!(text.contains("NOVA Terminal commands:"));
        assert!(text.contains("usage: echo [text ...]"));
    }

    #[test]
    fn clear_command_clears_screen_and_keeps_history() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "echo before");
        assert!(visible_text(&session).contains("before"));

        assert_eq!(run_line(&mut session, "clear"), KeyOutcome::Clear);

        let text = visible_text(&session);
        assert!(!text.contains("before"));
        assert!(text.starts_with("nova>"));
        assert_eq!(session.history.len(), 2);
    }

    #[test]
    fn history_command_numbering_and_bounds() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "echo one");
        let _ = run_line(&mut session, "version");
        let _ = run_line(&mut session, "history");
        let text = visible_text(&session);

        assert!(text.contains("  1  echo one"));
        assert!(text.contains("  2  version"));
        assert!(text.contains("  3  history"));

        for index in 0..HISTORY_CAPACITY {
            let _ = run_line(&mut session, &format!("echo line {index}"));
        }

        assert_eq!(session.history.len(), HISTORY_CAPACITY);
    }

    #[test]
    fn unknown_command_and_parse_error_are_safe() {
        let mut session = Session::new();
        session.start();

        assert_eq!(run_line(&mut session, "bogus"), KeyOutcome::Submitted);
        assert!(visible_text(&session).contains("nova: unknown command: bogus"));

        assert_eq!(
            run_line(&mut session, "echo \"unterminated"),
            KeyOutcome::ParseError
        );
        assert!(visible_text(&session).contains("nova: unterminated double quote"));
    }

    #[test]
    fn wrong_argument_count_prints_error_and_usage() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "help extra");
        let text = visible_text(&session);

        assert!(text.contains("nova: help: unexpected arguments"));
        assert!(text.contains("usage: help"));
    }

    #[test]
    fn empty_input_shows_a_fresh_prompt_without_history() {
        let mut session = Session::new();
        session.start();

        assert_eq!(session.handle_key(EditKey::Enter), KeyOutcome::Submitted);
        assert!(session.history.is_empty());
        assert_eq!(session.editor().text(), "");
    }

    #[test]
    fn editing_keys_move_cursor_and_modify_text() {
        let mut session = Session::new();
        session.start();
        session.type_text("helo");

        assert_eq!(session.handle_key(EditKey::Left), KeyOutcome::Edited);
        assert_eq!(session.editor().cursor(), 3);
        session.type_text("l");
        assert_eq!(session.editor().text(), "hello");

        assert_eq!(session.handle_key(EditKey::Home), KeyOutcome::Edited);
        assert_eq!(session.editor().cursor(), 0);
        assert_eq!(session.handle_key(EditKey::Delete), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "ello");

        assert_eq!(session.handle_key(EditKey::End), KeyOutcome::Edited);
        assert_eq!(session.editor().cursor(), 4);
        assert_eq!(session.handle_key(EditKey::Backspace), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "ell");
        assert_eq!(session.handle_key(EditKey::Right), KeyOutcome::Ignored);
    }

    #[test]
    fn cursor_redraw_moves_the_caret_marker_in_the_grid() {
        let mut session = Session::new();
        session.start();
        session.type_text("abc");

        assert_eq!(session.screen.cursor(), (3, PROMPT.len() + 3));
        let _ = session.handle_key(EditKey::Left);
        assert_eq!(session.screen.cursor(), (3, PROMPT.len() + 2));
        let _ = session.handle_key(EditKey::Home);
        assert_eq!(session.screen.cursor(), (3, PROMPT.len()));
        let _ = session.handle_key(EditKey::End);
        assert_eq!(session.screen.cursor(), (3, PROMPT.len() + 3));
    }

    #[test]
    fn editing_does_not_leave_stale_characters() {
        let mut session = Session::new();
        session.start();
        session.type_text("hello");
        let _ = session.handle_key(EditKey::Backspace);
        let _ = session.handle_key(EditKey::Backspace);

        let row: String = (0..SCREEN_COLS)
            .map(|col| session.screen.cell(3, col).ch as char)
            .collect();
        assert_eq!(row.trim_end(), "nova> hel");
    }

    #[test]
    fn up_and_down_navigate_history_and_restore_draft() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "echo first");
        let _ = run_line(&mut session, "echo second");

        session.type_text("draft");
        assert_eq!(session.handle_key(EditKey::Up), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "echo second");
        assert_eq!(session.handle_key(EditKey::Up), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "echo first");
        assert_eq!(session.handle_key(EditKey::Up), KeyOutcome::Ignored);
        assert_eq!(session.handle_key(EditKey::Down), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "echo second");
        assert_eq!(session.handle_key(EditKey::Down), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "draft");
        assert_eq!(session.handle_key(EditKey::Down), KeyOutcome::Ignored);
    }

    #[test]
    fn history_recall_can_be_submitted() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "echo recalled");
        let _ = run_line(&mut session, "echo other");

        let _ = session.handle_key(EditKey::Up);
        let _ = session.handle_key(EditKey::Up);
        assert_eq!(session.handle_key(EditKey::Enter), KeyOutcome::Submitted);
        assert_eq!(session.last_submitted(), "echo recalled");
    }

    #[test]
    fn tab_completes_a_unique_command() {
        let mut session = Session::new();
        session.start();
        session.type_text("ver");

        assert_eq!(session.handle_key(EditKey::Tab), KeyOutcome::Edited);
        assert_eq!(session.editor().text(), "version ");

        session.type_text("extra");
        let _ = session.handle_key(EditKey::Backspace);
        let _ = session.handle_key(EditKey::Backspace);
        let _ = session.handle_key(EditKey::Backspace);
        let _ = session.handle_key(EditKey::Backspace);
        let _ = session.handle_key(EditKey::Backspace);
        assert_eq!(session.handle_key(EditKey::Enter), KeyOutcome::Submitted);
        assert!(visible_text(&session).contains("NOVA Terminal 0.1"));
    }

    #[test]
    fn tab_lists_multiple_matches_and_keeps_the_line() {
        let mut session = Session::new();
        session.start();
        session.type_text("h");

        assert_eq!(session.handle_key(EditKey::Tab), KeyOutcome::Edited);
        let text = visible_text(&session);
        assert!(text.contains("help  history"));
        assert!(text.contains("nova> h"));
        assert_eq!(session.editor().text(), "h");
    }

    #[test]
    fn tab_with_whitespace_or_unknown_prefix_does_nothing() {
        let mut session = Session::new();
        session.start();
        session.type_text("echo he");

        let _ = session.handle_key(EditKey::Tab);
        assert_eq!(session.editor().text(), "echo he");

        session.editor.clear();
        session.type_text("zzz");
        let _ = session.handle_key(EditKey::Tab);
        assert_eq!(session.editor().text(), "zzz");
    }

    #[test]
    fn long_input_wraps_and_scrolls_without_losing_the_prompt() {
        let mut session = Session::new();
        session.start();

        for _ in 0..60 {
            let _ = session.handle_key(EditKey::Enter);
        }

        let long = "a".repeat(300);

        session.type_text(&long);

        assert_eq!(session.editor().len(), MAX_COMMAND_LEN);
        assert!(session.screen.scroll_count() > 0);
        assert_eq!(session.last_submitted(), "");
        assert_eq!(session.handle_key(EditKey::Enter), KeyOutcome::ParseError);
        assert_eq!(session.last_submitted().len(), MAX_COMMAND_LEN);
        assert!(visible_text(&session).contains("argument is too long"));
        assert!(session.input_active());
    }

    #[test]
    fn tab_completes_new_commands() {
        for (prefix, completed) in [
            ("mem", "memory "),
            ("proc", "processes "),
            ("sys", "system "),
            ("up", "uptime "),
        ] {
            let mut session = Session::new();
            session.start();
            session.type_text(prefix);

            assert_eq!(session.handle_key(EditKey::Tab), KeyOutcome::Edited);
            assert_eq!(session.editor().text(), completed);
        }
    }

    #[test]
    fn set_info_supplies_snapshot_to_next_command() {
        let mut session = Session::new();
        session.start();

        let mut info = crate::info::TerminalInfo::UNAVAILABLE;
        info.uptime.available = true;
        info.uptime.seconds = 4;
        info.uptime.subsecond_millis = 2;
        info.uptime.tsc_hz = 100;
        session.set_info(info);

        let _ = run_line(&mut session, "uptime");
        assert!(visible_text(&session).contains("Uptime: 4.002 seconds (TSC 100 Hz)"));
    }

    #[test]
    fn unavailable_info_prints_explicit_message_in_session() {
        let mut session = Session::new();
        session.start();
        let _ = run_line(&mut session, "memory");
        assert!(visible_text(&session).contains("memory: unavailable (kernel query failed)"));
    }

    #[test]
    fn sessions_are_independent() {
        let mut first = Session::new();
        let mut second = Session::new();
        first.start();
        second.start();

        let _ = run_line(&mut first, "echo first-app");
        let _ = run_line(&mut second, "echo second-app");

        assert_eq!(first.history.len(), 1);
        assert_eq!(second.history.len(), 1);
        assert_eq!(first.history.get(0), Some("echo first-app"));
        assert_eq!(second.history.get(0), Some("echo second-app"));
        assert!(visible_text(&first).contains("first-app"));
        assert!(!visible_text(&first).contains("second-app"));
    }
}
