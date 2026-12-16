//! Command registry, shared by help, dispatch and tab completion.

use crate::history::History;
use crate::info::{MAX_PROCESS_ENTRIES, ProcessData, TerminalInfo, UNAVAILABLE_INFO, field_text};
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
    /// Read-only kernel information snapshot for informational commands.
    pub info: &'a TerminalInfo,
}

impl<'a> CommandContext<'a> {
    /// Creates a context with the compiled-in version line and unavailable
    /// kernel information.
    pub const fn new(history: &'a History) -> Self {
        Self {
            history,
            version_line: TERMINAL_VERSION_LINE,
            info: &UNAVAILABLE_INFO,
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
pub const COMMANDS: [CommandSpec; 10] = [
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
        name: "memory",
        summary: "Show memory statistics reported by the kernel.",
        usage: "memory",
        handler: memory_command,
    },
    CommandSpec {
        name: "processes",
        summary: "List live process records reported by the kernel.",
        usage: "processes",
        handler: processes_command,
    },
    CommandSpec {
        name: "system",
        summary: "Show system identity and platform information.",
        usage: "system",
        handler: system_command,
    },
    CommandSpec {
        name: "uptime",
        summary: "Show elapsed system uptime.",
        usage: "uptime",
        handler: uptime_command,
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

fn system_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "system", "system", sink) {
        return CommandAction::None;
    }

    let info = &context.info.system;

    if !info.available {
        write_unavailable(sink, "system: unavailable (kernel query failed)");
        return CommandAction::None;
    }

    sink.write(field_text(&info.kernel_name), ATTR_ACCENT);
    sink.write(" ", ATTR_ACCENT);
    sink.write(field_text(&info.os_release), ATTR_ACCENT);
    sink.write(" (kernel ", ATTR_ACCENT);
    sink.write(field_text(&info.kernel_version), ATTR_ACCENT);
    sink.write_line(")", ATTR_ACCENT);

    sink.write("Architecture: ", ATTR_DEFAULT);
    sink.write(field_text(&info.architecture), ATTR_DEFAULT);
    sink.write("; stage: ", ATTR_DEFAULT);
    sink.write(field_text(&info.stage), ATTR_DEFAULT);
    sink.end_line();

    sink.write("Boot: ", ATTR_DEFAULT);
    sink.write(field_text(&info.firmware), ATTR_DEFAULT);
    sink.write(" + ", ATTR_DEFAULT);
    sink.write(field_text(&info.bootloader), ATTR_DEFAULT);
    sink.write("; ABI: ", ATTR_DEFAULT);
    write_abi_hex(sink, info.abi_version, ATTR_DEFAULT);
    sink.end_line();

    CommandAction::None
}

fn memory_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "memory", "memory", sink) {
        return CommandAction::None;
    }

    let info = &context.info.memory;

    if !info.available {
        write_unavailable(sink, "memory: unavailable (kernel query failed)");
        return CommandAction::None;
    }

    if info.frames_available {
        sink.write("Physical frames: ", ATTR_DEFAULT);
        write_decimal(sink, info.total_frames, ATTR_DEFAULT);
        sink.write(" total, ", ATTR_DEFAULT);
        write_decimal(sink, info.allocated_frames, ATTR_DEFAULT);
        sink.write(" allocated, ", ATTR_DEFAULT);
        write_decimal(sink, info.available_frames, ATTR_DEFAULT);
        sink.write_line(" available", ATTR_DEFAULT);

        sink.write("Physical bytes: ", ATTR_DEFAULT);
        write_decimal(sink, info.total_bytes, ATTR_DEFAULT);
        sink.write(" total, ", ATTR_DEFAULT);
        write_decimal(sink, info.allocated_bytes, ATTR_DEFAULT);
        sink.write(" allocated, ", ATTR_DEFAULT);
        write_decimal(sink, info.available_bytes, ATTR_DEFAULT);
        sink.write_line(" available", ATTR_DEFAULT);

        sink.write("Page size: ", ATTR_DEFAULT);
        write_decimal(sink, info.page_size_bytes, ATTR_DEFAULT);
        sink.write(" bytes; regions: ", ATTR_DEFAULT);
        write_decimal(sink, info.region_count, ATTR_DEFAULT);
        sink.end_line();
    } else {
        sink.write_line("Physical memory: unavailable", ATTR_ERROR);
    }

    if info.heap_available {
        sink.write("Kernel heap: ", ATTR_DEFAULT);
        write_decimal(sink, info.heap_total_bytes, ATTR_DEFAULT);
        sink.write(" total, ", ATTR_DEFAULT);
        write_decimal(sink, info.heap_used_bytes, ATTR_DEFAULT);
        sink.write(" used, ", ATTR_DEFAULT);
        write_decimal(sink, info.heap_free_bytes, ATTR_DEFAULT);
        sink.write_line(" free bytes", ATTR_DEFAULT);
    } else {
        sink.write_line("Kernel heap: unavailable", ATTR_DIM);
    }

    CommandAction::None
}

fn processes_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "processes", "processes", sink) {
        return CommandAction::None;
    }

    let info = &context.info.processes;

    if !info.available {
        write_unavailable(sink, "processes: unavailable (kernel query failed)");
        return CommandAction::None;
    }

    let count = info.count.min(MAX_PROCESS_ENTRIES);
    sink.write("Processes (", ATTR_ACCENT);
    write_decimal(sink, count as u64, ATTR_ACCENT);
    sink.write_line(" records):", ATTR_ACCENT);

    for entry in &info.entries[..count] {
        write_process_entry(sink, entry);
    }

    CommandAction::None
}

fn uptime_command(
    parsed: &ParsedCommand,
    context: &CommandContext<'_>,
    sink: &mut dyn OutputSink,
) -> CommandAction {
    if !require_no_args(parsed, "uptime", "uptime", sink) {
        return CommandAction::None;
    }

    let info = &context.info.uptime;

    if !info.available {
        write_unavailable(sink, "uptime: unavailable (time source not calibrated)");
        return CommandAction::None;
    }

    sink.write("Uptime: ", ATTR_DEFAULT);
    write_decimal(sink, info.seconds, ATTR_DEFAULT);
    sink.write(".", ATTR_DEFAULT);
    write_three_digits(sink, info.subsecond_millis, ATTR_DEFAULT);
    sink.write(" seconds (TSC ", ATTR_DEFAULT);
    write_decimal(sink, info.tsc_hz, ATTR_DEFAULT);
    sink.write_line(" Hz)", ATTR_DEFAULT);

    CommandAction::None
}

fn write_unavailable(sink: &mut dyn OutputSink, message: &str) {
    sink.write_line(message, ATTR_ERROR);
}

fn write_process_entry(sink: &mut dyn OutputSink, entry: &ProcessData) {
    sink.write("  PID ", ATTR_DEFAULT);
    write_decimal(sink, entry.pid, ATTR_DEFAULT);
    sink.write(" PPID ", ATTR_DEFAULT);
    write_decimal(sink, entry.parent_pid, ATTR_DEFAULT);
    sink.write(" STATE ", ATTR_DEFAULT);
    sink.write(process_state_name(entry.state), ATTR_DEFAULT);
    sink.write(" TASK ", ATTR_DEFAULT);

    if entry.task_id == 0 {
        sink.write("-", ATTR_DEFAULT);
    } else {
        write_decimal(sink, u64::from(entry.task_id), ATTR_DEFAULT);
    }

    match entry.state {
        4 => {
            sink.write(" EXIT ", ATTR_DEFAULT);
            write_decimal(sink, entry.exit_code, ATTR_DEFAULT);
        }
        5 => {
            sink.write(" FAULT ", ATTR_DEFAULT);
            write_decimal(sink, entry.fault_vector, ATTR_DEFAULT);
        }
        _ => {}
    }

    sink.end_line();
}

fn process_state_name(state: u32) -> &'static str {
    match state {
        0 => "empty",
        1 => "created",
        2 => "ready",
        3 => "running",
        4 => "exited",
        5 => "faulted",
        _ => "unknown",
    }
}

fn write_abi_hex(sink: &mut dyn OutputSink, value: u32, attr: u8) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";

    sink.write("0x", attr);

    for shift in (0..4).rev() {
        let digit = ((value >> (shift * 4)) & 0xf) as usize;
        let text = [DIGITS[digit]];
        sink.write(core::str::from_utf8(&text).unwrap_or(""), attr);
    }
}

fn write_three_digits(sink: &mut dyn OutputSink, value: u32, attr: u8) {
    let value = value.min(999);
    let digits = [
        b'0' + ((value / 100) % 10) as u8,
        b'0' + ((value / 10) % 10) as u8,
        b'0' + (value % 10) as u8,
    ];

    for digit in digits {
        let text = [digit];
        sink.write(core::str::from_utf8(&text).unwrap_or(""), attr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::info::{MemoryData, ProcessListData, SystemData, UptimeData};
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

    fn run_with_info(input: &str, info: &TerminalInfo) -> (CommandAction, VecSink) {
        let history = History::new();
        let mut sink = VecSink::new();
        let context = CommandContext {
            history: &history,
            version_line: TERMINAL_VERSION_LINE,
            info,
        };
        let action = match execute_line(input, &context, &mut sink) {
            LineOutcome::Executed(action) => action,
            LineOutcome::Empty => CommandAction::None,
            LineOutcome::ParseError(_) => CommandAction::None,
        };
        (action, sink)
    }

    fn fixed<const N: usize>(text: &str) -> [u8; N] {
        let mut bytes = [0u8; N];
        let source = text.as_bytes();
        let length = source.len().min(N.saturating_sub(1));
        bytes[..length].copy_from_slice(&source[..length]);
        bytes
    }

    fn sample_info() -> TerminalInfo {
        TerminalInfo {
            system: SystemData {
                available: true,
                abi_version: 0x0410,
                kernel_name: fixed("NOVA OS"),
                os_release: fixed("0.1"),
                kernel_version: fixed("0.0.1"),
                architecture: fixed("x86-64"),
                stage: fixed("Early Development"),
                bootloader: fixed("Limine"),
                firmware: fixed("UEFI"),
            },
            memory: MemoryData {
                available: true,
                frames_available: true,
                heap_available: true,
                total_frames: 32768,
                allocated_frames: 6144,
                available_frames: 26624,
                region_count: 3,
                page_size_bytes: 4096,
                total_bytes: 134_217_728,
                allocated_bytes: 25_165_824,
                available_bytes: 109_051_904,
                heap_total_bytes: 1_048_576,
                heap_used_bytes: 65_536,
                heap_free_bytes: 983_040,
            },
            processes: ProcessListData {
                available: true,
                count: 3,
                entries: [
                    ProcessData {
                        state: 3,
                        task_id: 1,
                        pid: 1,
                        parent_pid: 0,
                        exit_code: 0,
                        fault_vector: 0,
                    },
                    ProcessData {
                        state: 4,
                        task_id: 0,
                        pid: 2,
                        parent_pid: 1,
                        exit_code: 7,
                        fault_vector: 0,
                    },
                    ProcessData {
                        state: 5,
                        task_id: 0,
                        pid: 3,
                        parent_pid: 1,
                        exit_code: 14,
                        fault_vector: 14,
                    },
                    ProcessData::EMPTY,
                ],
            },
            uptime: UptimeData {
                available: true,
                seconds: 12,
                subsecond_millis: 34,
                tsc_hz: 2_400_000_000,
            },
        }
    }

    #[test]
    fn registry_has_exactly_the_ten_commands() {
        let names: Vec<_> = commands().iter().map(|spec| spec.name).collect();

        assert_eq!(
            names,
            vec![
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
            ]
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
        assert!(find("System").is_none());
        assert!(find("system").is_some());
        assert!(find("reboot").is_none());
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

        assert!(text.contains("memory"));
        assert!(text.contains("processes"));
        assert!(text.contains("system"));
        assert!(text.contains("uptime"));
        assert!(!text.contains("reboot"));
    }

    #[test]
    fn version_prints_the_version_line() {
        let history = History::new();
        let (_, sink) = run("version", &history);

        assert_eq!(sink.text(), "NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x0410)");
    }

    #[test]
    fn version_context_can_override_the_line() {
        let history = History::new();
        let mut sink = VecSink::new();
        let context = CommandContext {
            history: &history,
            version_line: "NOVA Terminal test build",
            info: &UNAVAILABLE_INFO,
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
            ("memory 1", "memory"),
            ("processes all", "processes"),
            ("system now", "system"),
            ("uptime seconds", "uptime"),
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

        let mem = completion_candidates("mem");
        assert_eq!(mem.as_slice(), &["memory"]);

        let proc = completion_candidates("proc");
        assert_eq!(proc.as_slice(), &["processes"]);

        let sys = completion_candidates("sys");
        assert_eq!(sys.as_slice(), &["system"]);

        let up = completion_candidates("up");
        assert_eq!(up.as_slice(), &["uptime"]);

        let none = completion_candidates("zzz");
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

    #[test]
    fn system_command_reports_identity_and_platform() {
        let info = sample_info();
        let (action, sink) = run_with_info("system", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(
            sink.text(),
            "NOVA OS 0.1 (kernel 0.0.1)\nArchitecture: x86-64; stage: Early Development\nBoot: UEFI + Limine; ABI: 0x0410"
        );
    }

    #[test]
    fn system_command_reports_zero_fields_as_data_not_unavailable() {
        let mut info = TerminalInfo::UNAVAILABLE;
        info.system.available = true;
        let (_, sink) = run_with_info("system", &info);

        assert_eq!(
            sink.text(),
            "  (kernel )\nArchitecture: ; stage: \nBoot:  + ; ABI: 0x0000"
        );
    }

    #[test]
    fn system_command_unavailable_is_explicit() {
        let info = TerminalInfo::UNAVAILABLE;
        let (action, sink) = run_with_info("system", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(sink.text(), "system: unavailable (kernel query failed)");
        assert_eq!(sink.lines[0].1, ATTR_ERROR);
    }

    #[test]
    fn memory_command_reports_real_statistics() {
        let info = sample_info();
        let (action, sink) = run_with_info("memory", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(
            sink.text(),
            "Physical frames: 32768 total, 6144 allocated, 26624 available\nPhysical bytes: 134217728 total, 25165824 allocated, 109051904 available\nPage size: 4096 bytes; regions: 3\nKernel heap: 1048576 total, 65536 used, 983040 free bytes"
        );
    }

    #[test]
    fn memory_command_reports_zero_values_and_optional_heap() {
        let mut info = TerminalInfo::UNAVAILABLE;
        info.memory = MemoryData {
            available: true,
            frames_available: true,
            heap_available: true,
            total_frames: 0,
            allocated_frames: 0,
            available_frames: 0,
            region_count: 0,
            page_size_bytes: 0,
            total_bytes: 0,
            allocated_bytes: 0,
            available_bytes: 0,
            heap_total_bytes: 0,
            heap_used_bytes: 0,
            heap_free_bytes: 0,
        };
        let (_, sink) = run_with_info("memory", &info);

        assert_eq!(
            sink.text(),
            "Physical frames: 0 total, 0 allocated, 0 available\nPhysical bytes: 0 total, 0 allocated, 0 available\nPage size: 0 bytes; regions: 0\nKernel heap: 0 total, 0 used, 0 free bytes"
        );

        info.memory.heap_available = false;
        let (_, sink) = run_with_info("memory", &info);
        assert!(sink.text().contains("Physical frames: 0 total"));
        assert!(sink.text().ends_with("Kernel heap: unavailable"));
    }

    #[test]
    fn memory_command_unavailable_is_explicit() {
        let info = TerminalInfo::UNAVAILABLE;
        let (action, sink) = run_with_info("memory", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(sink.text(), "memory: unavailable (kernel query failed)");

        let mut partial = TerminalInfo::UNAVAILABLE;
        partial.memory.available = true;
        let (_, sink) = run_with_info("memory", &partial);
        assert_eq!(
            sink.text(),
            "Physical memory: unavailable\nKernel heap: unavailable"
        );
    }

    #[test]
    fn processes_command_lists_bounded_records() {
        let info = sample_info();
        let (action, sink) = run_with_info("processes", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(
            sink.text(),
            "Processes (3 records):\n  PID 1 PPID 0 STATE running TASK 1\n  PID 2 PPID 1 STATE exited TASK - EXIT 7\n  PID 3 PPID 1 STATE faulted TASK - FAULT 14"
        );
    }

    #[test]
    fn processes_command_handles_zero_records_and_capacity() {
        let mut info = TerminalInfo::UNAVAILABLE;
        info.processes.available = true;
        let (_, sink) = run_with_info("processes", &info);
        assert_eq!(sink.text(), "Processes (0 records):");

        let mut info = sample_info();
        info.processes.count = 9;
        let (_, sink) = run_with_info("processes", &info);
        assert!(sink.text().starts_with("Processes (4 records):\n"));
        assert!(sink.text().contains("STATE faulted TASK - FAULT 14"));
    }

    #[test]
    fn processes_command_unavailable_is_explicit() {
        let info = TerminalInfo::UNAVAILABLE;
        let (action, sink) = run_with_info("processes", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(sink.text(), "processes: unavailable (kernel query failed)");
    }

    #[test]
    fn uptime_command_reports_seconds_and_milliseconds() {
        let info = sample_info();
        let (action, sink) = run_with_info("uptime", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(sink.text(), "Uptime: 12.034 seconds (TSC 2400000000 Hz)");
    }

    #[test]
    fn uptime_command_reports_real_zero_and_pads_milliseconds() {
        let mut info = TerminalInfo::UNAVAILABLE;
        info.uptime = UptimeData {
            available: true,
            seconds: 0,
            subsecond_millis: 0,
            tsc_hz: 0,
        };
        let (_, sink) = run_with_info("uptime", &info);
        assert_eq!(sink.text(), "Uptime: 0.000 seconds (TSC 0 Hz)");

        info.uptime.seconds = 3;
        info.uptime.subsecond_millis = 5;
        let (_, sink) = run_with_info("uptime", &info);
        assert_eq!(sink.text(), "Uptime: 3.005 seconds (TSC 0 Hz)");
    }

    #[test]
    fn uptime_command_unavailable_is_explicit() {
        let info = TerminalInfo::UNAVAILABLE;
        let (action, sink) = run_with_info("uptime", &info);

        assert_eq!(action, CommandAction::None);
        assert_eq!(
            sink.text(),
            "uptime: unavailable (time source not calibrated)"
        );
    }

    #[test]
    fn unavailable_new_commands_never_print_zero() {
        let info = TerminalInfo::UNAVAILABLE;

        for command in ["system", "memory", "processes", "uptime"] {
            let (_, sink) = run_with_info(command, &info);
            assert!(!sink.text().contains('0'), "{command}: {}", sink.text());
        }
    }

    #[test]
    fn new_commands_are_in_help_and_completion() {
        let history = History::new();
        let (_, sink) = run("help", &history);
        let text = sink.text();

        for name in ["memory", "processes", "system", "uptime"] {
            assert!(
                text.contains(&format!("    usage: {name}")),
                "missing {name}"
            );
            assert!(find(name).is_some());
            assert!(!completion_candidates(name).is_empty());
        }
    }
}
