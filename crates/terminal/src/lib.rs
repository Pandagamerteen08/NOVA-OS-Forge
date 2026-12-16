//! Native NOVA Terminal core.
//!
//! This crate is `no_std`, allocation-free and contains no OS or hardware
//! access. The user-space Terminal binary includes the same source and maps
//! kernel key events onto [`EditKey`]. Host tests exercise the parser,
//! registry, commands, history, screen grid, editor and session without a
//! virtual machine.
//!
//! The command language belongs to NOVA. It is not a POSIX shell: there are no
//! pipes, redirections, variables, scripts, background jobs or external
//! commands.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod editor;
pub mod font;
pub mod history;
pub mod info;
pub mod parser;
pub mod registry;
pub mod screen;
pub mod session;

pub use editor::LineEditor;
pub use history::{History, HistoryEntry};
pub use info::{
    MAX_PROCESS_ENTRIES, MemoryData, ProcessData, ProcessListData, SystemData, TerminalInfo,
    UptimeData, field_text,
};
pub use parser::{ParseError, ParsedCommand, Token, parse};
pub use registry::{
    COMMANDS, CommandAction, CommandContext, CommandHandler, CommandSpec, CompletionSet,
    LineOutcome, OutputSink, commands, completion_candidates, execute_line, find, run_command,
};
pub use screen::{
    ATTR_ACCENT, ATTR_DEFAULT, ATTR_DIM, ATTR_ERROR, Cell, SCREEN_COLS, SCREEN_ROWS,
    SCROLLBACK_CAPACITY, Screen, ScrollbackLine,
};
pub use session::{EditKey, KeyOutcome, PROMPT, Session};

/// Maximum input line length in bytes.
pub const MAX_COMMAND_LEN: usize = 256;

/// Maximum number of tokens in one command line, including the command name.
pub const MAX_TOKENS: usize = 16;

/// Maximum length of one token in bytes.
pub const MAX_TOKEN_LEN: usize = 64;

/// Maximum editable input line length in bytes.
pub const MAX_LINE_LEN: usize = 256;

/// Maximum number of retained history entries.
pub const HISTORY_CAPACITY: usize = 32;

/// Version line compiled into the Terminal for this ABI.
pub const TERMINAL_VERSION_LINE: &str = "NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x0410)";
