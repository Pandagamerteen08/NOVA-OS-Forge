//! NOVA command-line tokenizer and parser.
//!
//! The parser is independent from command handlers. It turns one line of NOVA
//! command language into a bounded list of tokens without allocating:
//!
//! - Unquoted whitespace separates arguments.
//! - Single quotes preserve every character literally. There are no escapes
//!   inside single quotes.
//! - Double quotes preserve whitespace. `\"`, `\\` and `\n` are recognised
//!   inside double quotes; any other backslash pair keeps both characters.
//! - Outside quotes, a backslash escapes the next character, including a
//!   space, quote or backslash.
//! - Adjacent quoted and unquoted text forms one token (`"no"va` -> `nova`).
//! - An empty quoted token (`""`) is a valid empty argument.

use crate::{MAX_COMMAND_LEN, MAX_TOKEN_LEN, MAX_TOKENS};

/// A rejected command line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    /// The line is longer than [`MAX_COMMAND_LEN`] bytes.
    CommandTooLong,
    /// A single token is longer than [`MAX_TOKEN_LEN`] bytes.
    TokenTooLong,
    /// The line has more than [`MAX_TOKENS`] tokens.
    TooManyTokens,
    /// A single-quoted section is not closed.
    UnterminatedSingleQuote,
    /// A double-quoted section is not closed.
    UnterminatedDoubleQuote,
    /// A backslash has no following character.
    TrailingBackslash,
}

impl ParseError {
    /// Returns a short message suitable for a terminal error line.
    pub const fn message(self) -> &'static str {
        match self {
            Self::CommandTooLong => "command line is too long (maximum 256 bytes)",
            Self::TokenTooLong => "argument is too long (maximum 64 bytes)",
            Self::TooManyTokens => "too many arguments (maximum 16 tokens)",
            Self::UnterminatedSingleQuote => "unterminated single quote",
            Self::UnterminatedDoubleQuote => "unterminated double quote",
            Self::TrailingBackslash => "trailing backslash",
        }
    }
}

/// One parsed token with fixed storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    bytes: [u8; MAX_TOKEN_LEN],
    len: u8,
}

const EMPTY_TOKEN: Token = Token {
    bytes: [0; MAX_TOKEN_LEN],
    len: 0,
};

impl Token {
    /// Returns the token as UTF-8 text. Parsed bytes always originate from a
    /// UTF-8 string or valid escape output, so the result is valid text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns the token length in bytes.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the token has no bytes.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn push_byte(&mut self, byte: u8) -> Result<(), ParseError> {
        if usize::from(self.len) >= MAX_TOKEN_LEN {
            return Err(ParseError::TokenTooLong);
        }

        self.bytes[usize::from(self.len)] = byte;
        self.len += 1;

        Ok(())
    }
}

/// A bounded list of parsed tokens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParsedCommand {
    tokens: [Token; MAX_TOKENS],
    len: u8,
}

impl ParsedCommand {
    const fn empty() -> Self {
        Self {
            tokens: [EMPTY_TOKEN; MAX_TOKENS],
            len: 0,
        }
    }

    fn push(&mut self, token: Token) -> Result<(), ParseError> {
        if usize::from(self.len) >= MAX_TOKENS {
            return Err(ParseError::TooManyTokens);
        }

        self.tokens[usize::from(self.len)] = token;
        self.len += 1;

        Ok(())
    }

    /// Returns the number of tokens.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true for an empty or whitespace-only command line.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns every token, including the command name at index zero.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens[..usize::from(self.len)]
    }

    /// Returns one token by index.
    pub fn token(&self, index: usize) -> Option<&Token> {
        self.tokens().get(index)
    }

    /// Returns the command name, or `None` for empty input.
    pub fn command(&self) -> Option<&str> {
        self.token(0).map(Token::as_str)
    }

    /// Returns the argument tokens after the command name.
    pub fn args(&self) -> &[Token] {
        if self.len == 0 {
            &[]
        } else {
            &self.tokens[1..usize::from(self.len)]
        }
    }

    /// Returns the argument count.
    pub const fn arg_count(&self) -> usize {
        (self.len as usize).saturating_sub(1)
    }
}

/// Parses one NOVA command line.
///
/// Empty and whitespace-only input returns an empty [`ParsedCommand`].
pub fn parse(input: &str) -> Result<ParsedCommand, ParseError> {
    if input.len() > MAX_COMMAND_LEN {
        return Err(ParseError::CommandTooLong);
    }

    let bytes = input.as_bytes();
    let mut command = ParsedCommand::empty();
    let mut current = EMPTY_TOKEN;
    let mut in_token = false;
    let mut index = 0usize;

    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\n' | b'\r' => {
                if in_token {
                    command.push(current)?;
                    current = EMPTY_TOKEN;
                    in_token = false;
                }
                index += 1;
            }
            b'\'' => {
                in_token = true;
                index += 1;
                let mut closed = false;

                while index < bytes.len() {
                    if bytes[index] == b'\'' {
                        closed = true;
                        index += 1;
                        break;
                    }

                    current.push_byte(bytes[index])?;
                    index += 1;
                }

                if !closed {
                    return Err(ParseError::UnterminatedSingleQuote);
                }
            }
            b'"' => {
                in_token = true;
                index += 1;
                let mut closed = false;

                while index < bytes.len() {
                    let byte = bytes[index];

                    if byte == b'"' {
                        closed = true;
                        index += 1;
                        break;
                    }

                    if byte == b'\\' {
                        if index + 1 >= bytes.len() {
                            return Err(ParseError::TrailingBackslash);
                        }

                        let next = bytes[index + 1];

                        match next {
                            b'"' => current.push_byte(b'"')?,
                            b'\\' => current.push_byte(b'\\')?,
                            b'n' => current.push_byte(b'\n')?,
                            other => {
                                current.push_byte(b'\\')?;
                                current.push_byte(other)?;
                            }
                        }

                        index += 2;
                    } else {
                        current.push_byte(byte)?;
                        index += 1;
                    }
                }

                if !closed {
                    return Err(ParseError::UnterminatedDoubleQuote);
                }
            }
            b'\\' => {
                in_token = true;

                if index + 1 >= bytes.len() {
                    return Err(ParseError::TrailingBackslash);
                }

                current.push_byte(bytes[index + 1])?;
                index += 2;
            }
            byte => {
                in_token = true;
                current.push_byte(byte)?;
                index += 1;
            }
        }
    }

    if in_token {
        command.push(current)?;
    }

    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::vec::Vec;

    #[test]
    fn empty_and_whitespace_input_has_no_tokens() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("   \t\r\n ").unwrap().is_empty());
        assert_eq!(parse(" ").unwrap().tokens(), &[]);
    }

    #[test]
    fn splits_unquoted_arguments_on_whitespace() {
        let parsed = parse("echo one   two\tthree").unwrap();

        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed.command(), Some("echo"));
        assert_eq!(parsed.arg_count(), 3);
        assert_eq!(parsed.args()[0].as_str(), "one");
        assert_eq!(parsed.args()[1].as_str(), "two");
        assert_eq!(parsed.args()[2].as_str(), "three");
    }

    #[test]
    fn single_quotes_preserve_spaces_and_backslashes() {
        let parsed = parse(r#"echo 'hello world' 'a\nb'"#).unwrap();

        assert_eq!(parsed.args()[0].as_str(), "hello world");
        assert_eq!(parsed.args()[1].as_str(), r"a\nb");
    }

    #[test]
    fn double_quotes_preserve_spaces_and_support_escapes() {
        let parsed = parse(r#"echo "hello world" "say \"hi\"" "a\\b" "a\nb""#).unwrap();

        assert_eq!(parsed.args()[0].as_str(), "hello world");
        assert_eq!(parsed.args()[1].as_str(), r#"say "hi""#);
        assert_eq!(parsed.args()[2].as_str(), r"a\b");
        assert_eq!(parsed.args()[3].as_str(), "a\nb");
    }

    #[test]
    fn unknown_double_quote_escape_keeps_both_characters() {
        let parsed = parse(r#"echo "\q""#).unwrap();

        assert_eq!(parsed.args()[0].as_str(), r"\q");
    }

    #[test]
    fn backslash_escapes_outside_quotes() {
        let parsed = parse(r#"echo hello\ world a\"b c\\d \'e"#).unwrap();

        assert_eq!(parsed.args()[0].as_str(), "hello world");
        assert_eq!(parsed.args()[1].as_str(), "a\"b");
        assert_eq!(parsed.args()[2].as_str(), "c\\d");
        assert_eq!(parsed.args()[3].as_str(), "'e");
    }

    #[test]
    fn escaped_n_outside_quotes_is_a_literal_n() {
        let parsed = parse(r"echo a\nb").unwrap();

        assert_eq!(parsed.args()[0].as_str(), "anb");
    }

    #[test]
    fn adjacent_quoted_and_unquoted_text_forms_one_token() {
        let parsed = parse(r#"echo "no"va NO'VA'"#).unwrap();

        assert_eq!(parsed.args()[0].as_str(), "nova");
        assert_eq!(parsed.args()[1].as_str(), "NOVA");
    }

    #[test]
    fn empty_quoted_argument_is_preserved() {
        let parsed = parse(r#"echo "" ''"#).unwrap();

        assert_eq!(parsed.arg_count(), 2);
        assert_eq!(parsed.args()[0].as_str(), "");
        assert!(parsed.args()[0].is_empty());
        assert_eq!(parsed.args()[1].as_str(), "");
    }

    #[test]
    fn unterminated_single_quote_is_rejected() {
        assert_eq!(
            parse("echo 'oops"),
            Err(ParseError::UnterminatedSingleQuote)
        );
        assert_eq!(
            parse("echo 'oops").unwrap_err().message(),
            "unterminated single quote"
        );
    }

    #[test]
    fn unterminated_double_quote_is_rejected() {
        assert_eq!(
            parse(r#"echo "oops"#),
            Err(ParseError::UnterminatedDoubleQuote)
        );
    }

    #[test]
    fn trailing_backslash_is_rejected_outside_quotes() {
        assert_eq!(parse(r"echo oops\"), Err(ParseError::TrailingBackslash));
    }

    #[test]
    fn trailing_backslash_inside_double_quotes_is_rejected() {
        assert_eq!(parse(r#"echo "oops\"#), Err(ParseError::TrailingBackslash));
    }

    #[test]
    fn line_length_limit_is_enforced() {
        let line = format!(
            "{} {} {} {}",
            "a".repeat(MAX_TOKEN_LEN),
            "a".repeat(MAX_TOKEN_LEN),
            "a".repeat(MAX_TOKEN_LEN),
            "a".repeat(MAX_TOKEN_LEN - 3)
        );

        assert_eq!(line.len(), MAX_COMMAND_LEN);
        assert!(parse(&line).is_ok());
        assert_eq!(parse(&(line + " ")), Err(ParseError::CommandTooLong));
    }

    #[test]
    fn token_count_limit_is_enforced() {
        let line = core::iter::repeat_n("x", MAX_TOKENS)
            .collect::<Vec<_>>()
            .join(" ");

        assert_eq!(parse(&line).unwrap().len(), MAX_TOKENS);

        let too_many = core::iter::repeat_n("x", MAX_TOKENS + 1)
            .collect::<Vec<_>>()
            .join(" ");

        assert_eq!(parse(&too_many), Err(ParseError::TooManyTokens));
    }

    #[test]
    fn token_length_limit_is_enforced() {
        let token = "a".repeat(MAX_TOKEN_LEN);

        assert!(parse(&format!("echo {token}")).is_ok());
        assert_eq!(
            parse(&format!("echo {token}a")),
            Err(ParseError::TokenTooLong)
        );
    }

    #[test]
    fn quote_escape_expansion_counts_toward_the_token_limit() {
        let input = format!("echo \"{}\"", r#"\n"#.repeat(MAX_TOKEN_LEN + 1));

        assert_eq!(parse(&input), Err(ParseError::TokenTooLong));
    }
}
