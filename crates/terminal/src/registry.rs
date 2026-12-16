//! Command registry, shared by help, dispatch and tab completion.

use crate::history::History;
use crate::parser::{ParseError, ParsedCommand, parse};
use crate::screen::{ATTR_ACCENT, ATTR_DEFAULT, ATTR_DIM, ATTR_ERROR};
use crate::{MAX_TOKENS, TERMINAL_VERSION_LINE};

/// Where command output goes.
///
/// Handlers never allocate. They write text pieces with an attribute and end
/// the line. A host test can collect strings; the session writes into the
/// screen grid.
pub trait OutputSink {
    /// Writes text without adding a newline.
    fn write(&mut self, text: &str, attr: u8);

    /// Ends the current output line and moves to the next one.
    fn end_line(&mut self);

    /// Writes text and ends the line.
    fn write_line(&mut self, text: &str, attr: u8) {
        self.write(text, attr);
        self.end_line();
    }
}

/// What executing a command asks the session to do afterwards.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandAction {
    /// Keep the current screen and show the next prompt.
    None,
    /// Clear the visible screen before showing the next prompt.
    Clear,
}

/// Result of parsing and executing one input line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineOutcome {
    /// The line was empty or whitespace only.
    Empty,
    /// The line parsed and a command ran.
    Executed(CommandAction),
    /// The parser rejected the line.
    ParseError(ParseError),
}

/// Context available to command handlers.
pub struct CommandContext<'a> {
    /// Commands submitted earlier in this session, including the current one
    /// when it was added before execution.
    pub history: &'a History,
    /// Build/version line reported by `version`.
    pub version_line: &'a str,
}

impl<'a> CommandContext<'a> {
    /// Creates a context with the compiled-in version line.
    pub const fn new(history: &'a History) -> Self {
        Self {
            history,
            version_line: TERMINAL_VERSION_LINE,
        }
    }
}

/// Signature of one built-in command handler.
pub type CommandHandler =
    fn(&ParsedCommand, &CommandContext<'_>, &mut dyn OutputSink) -> CommandAction;

/// One registered command.
#[derive(Clone, Copy)]
pub struct CommandSpec {
    /// Command name used for dispatch, help and completion.
    pub name: &'static str,
    /// One-line description shown by `help`.
    pub summary: &'static str,
    /// Usage line shown by `help` and argument errors.
    pub usage: &'static str,
    /// Handler invoked by dispatch.
    pub handler: CommandHandler,
}

/// Every command available in this build, in alphabetical order.
///
/// `help`, dispatch and tab completion all read this one table.
pub const COMMANDS: [CommandSpec; 6] = [
    CommandSpec {
        name: "about",
        summary: "Show information about NOVA OS.",
        usage: "about",
        handler: about_command,
    },
    CommandSpec {
        name: "clear",
        summary: "Clear the terminal screen.",
        usage: "clear",
        handler: clear_command,
    },
    CommandSpec {
        name: "echo",
        summary: "Print the supplied arguments.",
        usage: "echo [text ...]",
        handler: echo_command,
    },
    CommandSpec {
        name: "help",
        summary: "List available NOVA commands.",
        usage: "help",
        handler: help_command,
    },
    CommandSpec {
        name: "history",
        summary: "Show commands entered in this session.",
        usage: "history",
        handler: history_command,
    },
    CommandSpec {
        name: "version",
        summary: "Show the Terminal and NOVA OS version.",
        usage: "version",
        handler: version_command,
    },
];

/// Returns the registered command table.
pub fn commands() -> &'static [CommandSpec] {
    &COMMANDS
}

/// Looks up a command by exact name.
pub fn find(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|spec| spec.name == name)
}

/// Result of a prefix query against the registry.
#[derive(Clone, Copy)]
pub struct CompletionSet {
    names: [&'static str; MAX_TOKENS],
    len: usize,
}

impl CompletionSet {
    /// Returns the number of matching command names.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no command matches the prefix.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns one matching name.
    pub fn get(&self, index: usize) -> Option<&'static str> {
        if index < self.len {
            Some(self.names[index])
        } else {
            None
        }
    }

    /// Returns the matching names as a slice.
    pub fn as_slice(&self) -> &[&'static str] {
        &self.names[..self.len]
    }
}

/// Returns every registered command whose name starts with `prefix`.
pub fn completion_candidates(prefix: &str) -> CompletionSet {
    let mut set = CompletionSet {
        names: [""; MAX_TOKENS],
        len: 0,
    };

    for spec in &COMMANDS {
        if set.len == MAX_TOKENS {
            break;
        }

        if spec.name.starts_with(prefix) {
            set.names[set.len] = spec.name;
            set.len += 1;
        }
    }

    set
}

/// Executes one already parsed command.
///
/// Empty input does nothing. Unknown commands write a consistent error line.
pub fn run_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    let Some(name) = parsed.command() else {
        return CommandAction::None;
    };

    let Some(spec) = find(name) else {
        sink.write("nova: unknown command: ", ATTR_ERROR);
        sink.write(name, ATTR_ERROR);
        sink.end_line();
        return CommandAction::None;
    };

    (spec.handler)(parsed, context, sink)
}

/// Parses and executes one input line.
pub fn execute_line(
    input: &str,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> LineOutcome {
    let parsed = match parse(input) {
        Ok(parsed) => parsed,
        Err(error) => {
            write_parse_error(sink, error);
            return LineOutcome::ParseError(error);
        }
    };

    if parsed.is_empty() {
        return LineOutcome::Empty;
    }

    LineOutcome::Executed(run_command(&parsed, context, sink))
}

fn write_parse_error(sink: &mut dyn OutputSink, error: ParseError) {
    sink.write("nova: ", ATTR_ERROR);
    sink.write(error.message(), ATTR_ERROR);
    sink.end_line();
}

fn require_no_args(
    parsed: &ParsedCommand,
    name: &str,
    usage: &'static str,
    sink: &mut dyn OutputSink,
) -> bool {
    if parsed.arg_count() == 0 {
        return true;
    }

    sink.write("nova: ", ATTR_ERROR);
    sink.write(name, ATTR_ERROR);
    sink.write(": unexpected arguments", ATTR_ERROR);
    sink.end_line();
    sink.write("usage: ", ATTR_DIM);
    sink.write(usage, ATTR_DIM);
    sink.end_line();
    false
}

fn write_decimal(sink: &mut dyn OutputSink, mut value: u64, attr: u8) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;

    if value == 0 {
        sink.write("0", attr);
        return;
    }

    while value > 0 {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }

    while count > 0 {
        count -= 1;
        let text = [digits[count]];
        let piece = core::str::from_utf8(&text).unwrap_or("");
        sink.write(piece, attr);
    }
}

fn help_command(
    parsed: &ParsedCommand,
    _context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "help", "help", sink) {
        return CommandAction::None;
    }

    sink.write_line("NOVA Terminal commands:", ATTR_ACCENT);

    for spec in &COMMANDS {
        sink.write("  ", ATTR_DEFAULT);
        sink.write(spec.name, ATTR_ACCENT);
        let pad = 10usize.saturating_sub(spec.name.len());
        for _ in 0..pad {
            sink.write(" ", ATTR_DEFAULT);
        }
        sink.write("- ", ATTR_DEFAULT);
        sink.write(spec.summary, ATTR_DEFAULT);
        sink.end_line();

        sink.write("    usage: ", ATTR_DIM);
        sink.write(spec.usage, ATTR_DIM);
        sink.end_line();
    }

    CommandAction::None
}

fn clear_command(
    parsed: &ParsedCommand,
    _context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "clear", "clear", sink) {
        return CommandAction::None;
    }

    CommandAction::Clear
}

fn echo_command(
    parsed: &ParsedCommand,
    _context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    for (index, token) in parsed.args().iter().enumerate() {
        if index > 0 {
            sink.write(" ", ATTR_DEFAULT);
        }
        sink.write(token.as_str(), ATTR_DEFAULT);
    }
    sink.end_line();

    CommandAction::None
}

fn version_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "version", "version", sink) {
        return CommandAction::None;
    }

    sink.write_line(context.version_line, ATTR_ACCENT);
    CommandAction::None
}

fn about_command(
    parsed: &ParsedCommand,
    _context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "about", "about", sink) {
        return CommandAction::None;
    }

    sink.write_line(
        "NOVA OS is an experimental, independently built operating system.",
        ATTR_DEFAULT,
    );
    sink.write_line(
        "This Terminal is a native NOVA user-space application.",
        ATTR_DEFAULT,
    );
    sink.write_line(
        "It uses a NOVA command language and is not Bash, PowerShell, or a Linux shell.",
        ATTR_DEFAULT,
    );
    CommandAction::None
}

fn history_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "history", "history", sink) {
        return CommandAction::None;
    }

    for index in 0..context.history.len() {
        let Some(entry) = context.history.get(index) else {
            continue;
        };
        let Some(number) = context.history.number(index) else {
            continue;
        };

        sink.write("  ", ATTR_DIM);
        write_decimal(sink, number, ATTR_DIM);
        sink.write("  ", ATTR_DEFAULT);
        sink.write(entry, ATTR_DEFAULT);
        sink.end_line();
    }

    CommandAction::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    struct VecSink {
        lines: Vec<(String, u8)>,
        current: String,
        attr: u8,
    }

    impl VecSink {
        fn new() -> Self {
            Self {
                lines: Vec::new(),
                current: String::new(),
                attr: ATTR_DEFAULT,
            }
        }

        fn text(&self) -> String {
            self.lines
                .iter()
                .map(|(line, _)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    impl OutputSink for VecSink {
        fn write(&mut self, text: &str, attr: u8) {
            self.current.push_str(text);
            self.attr = attr;
        }

        fn end_line(&mut self) {
            self.lines
                .push((core::mem::take(&mut self.current), self.attr));
        }
    }

    fn run(input: &str, history: &History) -> (CommandAction, VecSink) {
        let mut sink = VecSink::new();
        let context = CommandContext::new(history);
        let action = match execute_line(input, &context, &mut sink) {
            LineOutcome::Executed(action) => action,
            LineOutcome::Empty => CommandAction::None,
            LineOutcome::ParseError(_) => CommandAction::None,
        };
        (action, sink)
    }

    #[test]
    fn registry_has_exactly_the_six_mvp_commands() {
        let names: Vec<_> = commands().iter().map(|spec| spec.name).collect();

        assert_eq!(
            names,
            vec!["about", "clear", "echo", "help", "history", "version"]
        );
    }

    #[test]
    fn registry_entries_have_unique_names_and_non_empty_text() {
        for (index, spec) in commands().iter().enumerate() {
            assert!(!spec.name.is_empty());
            assert!(!spec.summary.is_empty());
            assert!(!spec.usage.is_empty());
            assert!(spec.usage.starts_with(spec.name));

            for other in &commands()[index + 1..] {
                assert_ne!(spec.name, other.name);
            }
        }
    }

    #[test]
    fn find_matches_exact_names_only() {
        for spec in commands() {
            assert_eq!(find(spec.name).map(|found| found.name), Some(spec.name));
        }

        assert!(find("Help").is_none());
        assert!(find("system").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn help_lists_every_registered_command_with_summary_and_usage() {
        let history = History::new();
        let (action, sink) = run("help", &history);

        assert_eq!(action, CommandAction::None);
        let text = sink.text();
        assert!(text.starts_with("NOVA Terminal commands:"));

        for spec in commands() {
            assert!(text.contains(&format!("  {:<10}- {}", spec.name, spec.summary)));
            assert!(text.contains(&format!("    usage: {}", spec.usage)));
        }

        assert!(!text.contains("system"));
        assert!(!text.contains("reboot"));
    }

    #[test]
    fn version_prints_the_version_line() {
        let history = History::new();
        let (_, sink) = run("version", &history);

        assert_eq!(sink.text(), "NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x040f)");
    }

    #[test]
    fn version_context_can_override_the_line() {
        let history = History::new();
        let mut sink = VecSink::new();
        let context = CommandContext {
            history: &history,
            version_line: "NOVA Terminal test build",
        };

        let _ = execute_line("version", &context, &mut sink);

        assert_eq!(sink.text(), "NOVA Terminal test build");
    }

    #[test]
    fn about_describes_nova_accurately() {
        let history = History::new();
        let (_, sink) = run("about", &history);
        let text = sink.text();

        assert!(text.contains("NOVA OS is an experimental"));
        assert!(text.contains("native NOVA user-space application"));
        assert!(text.contains("not Bash, PowerShell, or a Linux shell"));
    }

    #[test]
    fn echo_joins_arguments_with_single_spaces() {
        let history = History::new();
        let (_, sink) = run("echo hello   world", &history);

        assert_eq!(sink.text(), "hello world");
    }

    #[test]
    fn echo_with_no_arguments_prints_an_empty_line() {
        let history = History::new();
        let (_, sink) = run("echo", &history);

        assert_eq!(sink.lines.len(), 1);
        assert_eq!(sink.lines[0].0, "");
    }

    #[test]
    fn echo_uses_parser_quoting_and_escaping() {
        let history = History::new();
        let (_, sink) = run(r#"echo "hello world" 'a b' "say \"hi\"""#, &history);
        let text = sink.text();

        assert!(text.starts_with("hello world a b say \"hi\""));
    }

    #[test]
    fn history_prints_entries_numbered_from_one() {
        let mut history = History::new();
        history.add("help");
        history.add("echo hi");
        let (_, sink) = run("history", &history);
        let lines: Vec<_> = sink.lines.iter().map(|(line, _)| line.as_str()).collect();

        assert_eq!(lines, vec!["  1  help", "  2  echo hi"]);
    }

    #[test]
    fn clear_signals_the_clear_action() {
        let history = History::new();
        let (action, sink) = run("clear", &history);

        assert_eq!(action, CommandAction::Clear);
        assert!(sink.lines.is_empty());
    }

    #[test]
    fn empty_input_does_nothing() {
        let history = History::new();
        let mut sink = VecSink::new();

        assert_eq!(
            execute_line("   ", &CommandContext::new(&history), &mut sink),
            LineOutcome::Empty
        );
        assert!(sink.lines.is_empty());
    }

    #[test]
    fn unknown_command_has_a_consistent_error() {
        let history = History::new();
        let (_, sink) = run("frobnicate", &history);

        assert_eq!(sink.text(), "nova: unknown command: frobnicate");
        assert_eq!(sink.lines[0].1, ATTR_ERROR);
    }

    #[test]
    fn wrong_argument_count_reports_usage() {
        let history = History::new();

        for (input, usage) in [
            ("help extra", "help"),
            ("clear now", "clear"),
            ("version 1", "version"),
            ("about all", "about"),
            ("history 5", "history"),
        ] {
            let (action, sink) = run(input, &history);
            let text = sink.text();

            assert_eq!(action, CommandAction::None);
            assert!(text.contains("unexpected arguments"), "{input}: {text}");
            assert!(text.contains(&format!("usage: {usage}")), "{input}: {text}");
        }
    }

    #[test]
    fn parse_errors_are_rendered_as_error_lines() {
        let history = History::new();
        let mut sink = VecSink::new();
        let context = CommandContext::new(&history);

        assert_eq!(
            execute_line("echo \"oops", &context, &mut sink),
            LineOutcome::ParseError(ParseError::UnterminatedDoubleQuote)
        );
        assert_eq!(sink.text(), "nova: unterminated double quote");
        assert_eq!(sink.lines[0].1, ATTR_ERROR);
    }

    #[test]
    fn completion_uses_the_same_registry() {
        let all = completion_candidates("");
        assert_eq!(all.len(), commands().len());

        let h = completion_candidates("h");
        assert_eq!(h.as_slice(), &["help", "history"]);

        let he = completion_candidates("he");
        assert_eq!(he.as_slice(), &["help"]);

        let ver = completion_candidates("ver");
        assert_eq!(ver.as_slice(), &["version"]);

        let none = completion_candidates("system");
        assert!(none.is_empty());
        assert_eq!(none.get(0), None);
    }

    #[test]
    fn completion_entries_all_name_registered_commands() {
        let set = completion_candidates("");

        for name in set.as_slice() {
            assert!(find(name).is_some());
        }
    }
}
