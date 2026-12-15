//! Read-only FAT12, FAT16 and FAT32 path resolution.
//!
//! Paths are absolute and rooted at the validated volume root. The separator
//! is `/` (U+002F); a backslash is an ordinary name unit and is not a
//! separator. A path must start with `/`. Repeated and trailing separators are
//! ignored, so `/`, `///` and `/DIR/` are valid. A trailing separator does not
//! require the final entry to be a directory. The empty path and relative
//! paths are rejected. `.` and `..` components are rejected as invalid; no
//! parent traversal or dot entries are followed.
//!
//! UTF-8 paths (`&str`) and explicit UTF-16 code-unit paths (`&[u16]`) are
//! separate entry points. A UTF-8 component is decoded to Unicode scalar
//! values and encoded to UTF-16 code units for comparison; a UTF-16 path is
//! used directly after unpaired surrogates are rejected. The path length limit
//! is measured in input units: UTF-8 bytes for `&str` and UTF-16 code units for
//! `&[u16]`. Each component is limited to 255 UTF-16 code units, the FAT long
//! filename maximum, and a path has at most 32 components.
//!
//! Comparison is deliberately small and explicit:
//!
//! - A validated long name matches when all UTF-16 code units are equal, with
//!   ASCII letters `A` to `Z` and `a` to `z` folded together. No other
//!   Unicode case folding, normalization or locale rule is applied. Surrogate
//!   pairs compare as code units.
//! - A validated short 8.3 name matches its base and optional extension with
//!   the same ASCII-only folding. Bytes `0x80` and above are OEM code-page
//!   bytes with no Unicode mapping in this crate; they are never matched by a
//!   Unicode code unit. Such an entry is reachable through its validated long
//!   name if it has one.
//! - An entry matches when either its validated long name or its short name
//!   matches. The first matching entry in directory order wins.
//!
//! Resolution is iterative and bounded. Each component lookup reads the
//! directory through the existing validated enumeration parser. The lookup
//! stops at the first match, so later directory sectors are not read. The
//! complete directory chain is validated before any directory data sector is
//! read. No file-content sector is read during resolution, and opening a
//! regular path delegates to [`FatTable::open_file`] only after resolution
//! succeeds.
//!
//! The module is `no_std`, allocates nothing, uses no `unsafe` and has no write
//! path.

use nova_storage::BlockDevice;

use super::{
    DirectoryEntry, DirectoryError, DirectorySlot, FatTable, FileError, FileReader, ShortName,
};

/// Maximum path length in input units.
///
/// For a UTF-8 `&str` input this counts bytes. For a UTF-16 `&[u16]` input it
/// counts code units.
pub const MAX_PATH_LENGTH: usize = 1024;

/// Maximum number of path components, including the final entry.
pub const MAX_COMPONENTS: usize = 32;

/// Maximum UTF-16 code units in one path component.
pub const MAX_COMPONENT_UNITS: usize = 255;

/// Separator code unit (`/`).
const SEPARATOR: u16 = b'/' as u16;

/// Reason a path input is syntactically invalid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathSyntaxError {
    /// The path is empty.
    Empty,
    /// The path does not start with a separator.
    RelativePath,
    /// The path contains a `.` component.
    DotComponent,
    /// The path contains a `..` component.
    DotDotComponent,
    /// The path contains a NUL character or code unit.
    Nul,
    /// A UTF-16 path contains an unpaired surrogate.
    InvalidUtf16 {
        /// Code-unit offset in the UTF-16 path input.
        index: usize,
    },
}

impl PathSyntaxError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Empty => "the path is empty",
            Self::RelativePath => "the path must start with a separator",
            Self::DotComponent => "the path contains a dot component",
            Self::DotDotComponent => "the path contains a dot-dot component",
            Self::Nul => "the path contains a NUL character",
            Self::InvalidUtf16 { .. } => "the UTF-16 path contains an unpaired surrogate",
        }
    }
}

/// Reason path resolution or opening a resolved file fails.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PathError<E> {
    /// The path input is syntactically invalid.
    InvalidPath {
        /// The kind of syntax failure.
        kind: PathSyntaxError,
    },
    /// The path input is longer than [`MAX_PATH_LENGTH`].
    PathTooLong {
        /// Input length in UTF-8 bytes or UTF-16 code units.
        length: usize,
        /// Maximum permitted input length.
        max: usize,
    },
    /// A component is longer than [`MAX_COMPONENT_UNITS`].
    ComponentTooLong {
        /// Zero-based component index.
        component: usize,
        /// UTF-16 code units attempted for that component.
        units: usize,
        /// Maximum permitted code units.
        max: usize,
    },
    /// The path has more than [`MAX_COMPONENTS`] components.
    TooManyComponents {
        /// Maximum permitted component count.
        max: usize,
    },
    /// A component does not match any entry in its directory.
    NotFound {
        /// Zero-based component index that was not found.
        component: usize,
    },
    /// A component resolved to a regular file, but more components follow.
    NotDirectory {
        /// Zero-based index of the component that resolved to a regular file.
        component: usize,
    },
    /// A regular file was requested, but the final component is a directory.
    IsDirectory,
    /// A resolved non-root directory entry has no data cluster.
    ///
    /// This is a defence-in-depth error: validated directory entries other
    /// than dot names always have a cluster, and dot components are rejected.
    DirectoryWithoutCluster {
        /// Zero-based component index of the directory entry.
        component: usize,
    },
    /// Directory enumeration failed while resolving a component.
    Directory {
        /// Zero-based component index being looked up.
        component: usize,
        /// Underlying directory error, including chain and read context.
        error: DirectoryError<E>,
    },
    /// Opening the resolved regular file failed.
    File(FileError<E>),
}

impl<E> PathError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::InvalidPath { .. } => "the path is invalid",
            Self::PathTooLong { .. } => "the path is longer than the supported limit",
            Self::ComponentTooLong { .. } => {
                "a path component is longer than the FAT long-name limit"
            }
            Self::TooManyComponents { .. } => "the path has more components than supported",
            Self::NotFound { .. } => "a path component was not found",
            Self::NotDirectory { .. } => {
                "a path component that must be a directory is not a directory"
            }
            Self::IsDirectory => "a regular file was requested but the path names a directory",
            Self::DirectoryWithoutCluster { .. } => "a resolved directory has no data cluster",
            Self::Directory { .. } => "a directory could not be read while resolving the path",
            Self::File(_) => "the resolved file could not be opened",
        }
    }
}

/// A validated path result: the volume root or one resolved entry.
///
/// [`ResolvedPath::Entry`] contains a [`DirectoryEntry`] produced by the
/// directory parser. Its fields are private, so a caller cannot fabricate a
/// validated entry or cluster reference. [`ResolvedPath::Root`] is only a
/// result marker; no filesystem object can be built from it and no API accepts
/// it as an input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedPath {
    /// The validated volume root directory.
    Root,
    /// One validated short directory entry.
    Entry(DirectoryEntry),
}

impl ResolvedPath {
    /// Returns true when the result is the volume root.
    pub const fn is_root(&self) -> bool {
        match self {
            Self::Root => true,
            Self::Entry(_) => false,
        }
    }

    /// Returns the resolved entry, or `None` for the root.
    pub const fn entry(&self) -> Option<&DirectoryEntry> {
        match self {
            Self::Root => None,
            Self::Entry(entry) => Some(entry),
        }
    }

    /// Returns true when the result names a directory, including the root.
    pub const fn is_directory(&self) -> bool {
        match self {
            Self::Root => true,
            Self::Entry(entry) => entry.is_directory(),
        }
    }

    /// Returns true when the result names a regular file entry.
    pub const fn is_file(&self) -> bool {
        match self {
            Self::Root => false,
            Self::Entry(entry) => !entry.is_directory(),
        }
    }
}

#[derive(Clone, Copy)]
enum PathSource<'p> {
    Utf8(&'p str),
    Utf16(&'p [u16]),
}

impl PathSource<'_> {
    fn len(self) -> usize {
        match self {
            Self::Utf8(text) => text.len(),
            Self::Utf16(units) => units.len(),
        }
    }

    fn starts_with_separator(self) -> bool {
        match self {
            Self::Utf8(text) => text.as_bytes().first() == Some(&b'/'),
            Self::Utf16(units) => units.first() == Some(&SEPARATOR),
        }
    }
}

enum ComponentError {
    Syntax(PathSyntaxError),
    TooLong { component: usize, units: usize },
    TooManyComponents,
}

fn map_component_error<E>(error: ComponentError) -> PathError<E> {
    match error {
        ComponentError::Syntax(kind) => PathError::InvalidPath { kind },
        ComponentError::TooLong { component, units } => PathError::ComponentTooLong {
            component,
            units,
            max: MAX_COMPONENT_UNITS,
        },
        ComponentError::TooManyComponents => PathError::TooManyComponents {
            max: MAX_COMPONENTS,
        },
    }
}

struct PathCursor<'p> {
    source: PathSource<'p>,
    position: usize,
    components: usize,
}

impl<'p> PathCursor<'p> {
    const fn new(source: PathSource<'p>) -> Self {
        Self {
            source,
            position: 0,
            components: 0,
        }
    }

    fn next_component(
        &mut self,
        buffer: &mut [u16; MAX_COMPONENT_UNITS],
    ) -> Result<Option<usize>, ComponentError> {
        match self.source {
            PathSource::Utf8(text) => {
                let bytes = text.as_bytes();

                while self.position < bytes.len() && bytes[self.position] == b'/' {
                    self.position += 1;
                }

                if self.position >= bytes.len() {
                    return Ok(None);
                }

                if self.components >= MAX_COMPONENTS {
                    return Err(ComponentError::TooManyComponents);
                }

                let start = self.position;

                while self.position < bytes.len() && bytes[self.position] != b'/' {
                    self.position += 1;
                }

                let component = self.components;
                let length = encode_utf8_component(&text[start..self.position], component, buffer)?;
                check_special(buffer, length)?;
                self.components += 1;
                Ok(Some(length))
            }
            PathSource::Utf16(units) => {
                while self.position < units.len() && units[self.position] == SEPARATOR {
                    self.position += 1;
                }

                if self.position >= units.len() {
                    return Ok(None);
                }

                if self.components >= MAX_COMPONENTS {
                    return Err(ComponentError::TooManyComponents);
                }

                let start = self.position;

                while self.position < units.len() && units[self.position] != SEPARATOR {
                    self.position += 1;
                }

                let component = self.components;
                let length =
                    decode_utf16_component(units, start, self.position, component, buffer)?;
                check_special(buffer, length)?;
                self.components += 1;
                Ok(Some(length))
            }
        }
    }
}

fn check_special(buffer: &[u16; MAX_COMPONENT_UNITS], length: usize) -> Result<(), ComponentError> {
    if length == 1 && buffer[0] == u16::from(b'.') {
        return Err(ComponentError::Syntax(PathSyntaxError::DotComponent));
    }

    if length == 2 && buffer[0] == u16::from(b'.') && buffer[1] == u16::from(b'.') {
        return Err(ComponentError::Syntax(PathSyntaxError::DotDotComponent));
    }

    Ok(())
}

fn encode_utf8_component(
    text: &str,
    component: usize,
    buffer: &mut [u16; MAX_COMPONENT_UNITS],
) -> Result<usize, ComponentError> {
    let mut length = 0usize;

    for character in text.chars() {
        if character == '\0' {
            return Err(ComponentError::Syntax(PathSyntaxError::Nul));
        }

        let mut encoded = [0u16; 2];
        let units = character.encode_utf16(&mut encoded);
        let needed = units.len();

        if needed > MAX_COMPONENT_UNITS - length {
            return Err(ComponentError::TooLong {
                component,
                units: length.saturating_add(needed),
            });
        }

        for &unit in units.iter() {
            buffer[length] = unit;
            length += 1;
        }
    }

    Ok(length)
}

fn decode_utf16_component(
    units: &[u16],
    start: usize,
    end: usize,
    component: usize,
    buffer: &mut [u16; MAX_COMPONENT_UNITS],
) -> Result<usize, ComponentError> {
    let component_units = &units[start..end];
    let mut length = 0usize;
    let mut index = 0usize;

    while index < component_units.len() {
        let unit = component_units[index];

        if unit == 0 {
            return Err(ComponentError::Syntax(PathSyntaxError::Nul));
        }

        if (0xd800..=0xdbff).contains(&unit) {
            if index + 1 >= component_units.len()
                || !(0xdc00..=0xdfff).contains(&component_units[index + 1])
            {
                return Err(ComponentError::Syntax(PathSyntaxError::InvalidUtf16 {
                    index: start + index,
                }));
            }

            if 2 > MAX_COMPONENT_UNITS - length {
                return Err(ComponentError::TooLong {
                    component,
                    units: length.saturating_add(2),
                });
            }

            buffer[length] = unit;
            buffer[length + 1] = component_units[index + 1];
            length += 2;
            index += 2;
        } else if (0xdc00..=0xdfff).contains(&unit) {
            return Err(ComponentError::Syntax(PathSyntaxError::InvalidUtf16 {
                index: start + index,
            }));
        } else {
            if 1 > MAX_COMPONENT_UNITS - length {
                return Err(ComponentError::TooLong {
                    component,
                    units: length.saturating_add(1),
                });
            }

            buffer[length] = unit;
            length += 1;
            index += 1;
        }
    }

    Ok(length)
}

fn validate_path<E>(source: PathSource<'_>) -> Result<(), PathError<E>> {
    let length = source.len();

    if length > MAX_PATH_LENGTH {
        return Err(PathError::PathTooLong {
            length,
            max: MAX_PATH_LENGTH,
        });
    }

    if length == 0 {
        return Err(PathError::InvalidPath {
            kind: PathSyntaxError::Empty,
        });
    }

    if !source.starts_with_separator() {
        return Err(PathError::InvalidPath {
            kind: PathSyntaxError::RelativePath,
        });
    }

    let mut cursor = PathCursor::new(source);
    let mut buffer = [0u16; MAX_COMPONENT_UNITS];

    while cursor
        .next_component(&mut buffer)
        .map_err(map_component_error::<E>)?
        .is_some()
    {}

    Ok(())
}

fn resolve_source<'a, D: BlockDevice>(
    table: &mut FatTable<'a, D>,
    source: PathSource<'_>,
) -> Result<ResolvedPath, PathError<D::Error>> {
    validate_path(source)?;

    let mut cursor = PathCursor::new(source);
    let mut buffer = [0u16; MAX_COMPONENT_UNITS];
    let mut current: Option<DirectoryEntry> = None;
    let mut component_index = 0usize;

    while let Some(length) = cursor
        .next_component(&mut buffer)
        .map_err(map_component_error::<D::Error>)?
    {
        let component = &buffer[..length];

        if matches!(current, Some(entry) if !entry.is_directory()) {
            return Err(PathError::NotDirectory {
                component: component_index - 1,
            });
        }

        let found = match current {
            Some(directory) => {
                let Some(cluster) = directory.first_cluster() else {
                    return Err(PathError::DirectoryWithoutCluster {
                        component: component_index,
                    });
                };

                table
                    .lookup_cluster_entry(cluster, |slot| slot_matches(slot, component))
                    .map_err(|error| PathError::Directory {
                        component: component_index,
                        error,
                    })?
            }
            None => table
                .lookup_root_entry(|slot| slot_matches(slot, component))
                .map_err(|error| PathError::Directory {
                    component: component_index,
                    error,
                })?,
        };

        match found {
            Some(entry) => {
                current = Some(entry);
                component_index += 1;
            }
            None => {
                return Err(PathError::NotFound {
                    component: component_index,
                });
            }
        }
    }

    Ok(match current {
        Some(entry) => ResolvedPath::Entry(entry),
        None => ResolvedPath::Root,
    })
}

fn slot_matches(slot: DirectorySlot<'_>, component: &[u16]) -> bool {
    if slot
        .long_name()
        .is_some_and(|long_name| utf16_matches(long_name.units(), component))
    {
        return true;
    }

    short_name_matches(slot.entry().name(), component)
}

fn utf16_matches(name: &[u16], component: &[u16]) -> bool {
    name.len() == component.len()
        && name
            .iter()
            .zip(component.iter())
            .all(|(&left, &right)| fold_ascii(left) == fold_ascii(right))
}

fn short_name_matches(name: &ShortName, component: &[u16]) -> bool {
    let base = name.base();
    let extension = name.extension();
    let expected = base.len()
        + if extension.is_empty() {
            0
        } else {
            1 + extension.len()
        };

    if component.len() != expected {
        return false;
    }

    let mut index = 0usize;

    for &byte in base {
        if !short_byte_matches(byte, component[index]) {
            return false;
        }
        index += 1;
    }

    if !extension.is_empty() {
        if component[index] != u16::from(b'.') {
            return false;
        }
        index += 1;

        for &byte in extension {
            if !short_byte_matches(byte, component[index]) {
                return false;
            }
            index += 1;
        }
    }

    true
}

fn short_byte_matches(byte: u8, unit: u16) -> bool {
    if byte >= 0x80 {
        return false;
    }

    fold_ascii(u16::from(byte)) == fold_ascii(unit)
}

/// Folds only ASCII letters to upper case. Every other code unit is unchanged.
const fn fold_ascii(unit: u16) -> u16 {
    if unit >= b'a' as u16 && unit <= b'z' as u16 {
        unit - (b'a' - b'A') as u16
    } else {
        unit
    }
}

impl<'a, D: BlockDevice> FatTable<'a, D> {
    /// Resolves an absolute UTF-8 path from the validated volume root.
    ///
    /// The path uses `/` as its separator and must start with `/`. Repeated
    /// and trailing separators are ignored. `.` and `..` components are
    /// invalid. A successful result is [`ResolvedPath::Root`] or one
    /// validated [`DirectoryEntry`]. Resolution never reads file-content
    /// sectors and never calls [`FatTable::open_file`].
    pub fn resolve_path(&mut self, path: &str) -> Result<ResolvedPath, PathError<D::Error>> {
        resolve_source(self, PathSource::Utf8(path))
    }

    /// Resolves an absolute UTF-16 path from the validated volume root.
    ///
    /// This is the explicit code-unit entry point for callers that already
    /// hold UTF-16 units. Unpaired surrogates are rejected. The syntax and
    /// component rules are the same as [`Self::resolve_path`].
    pub fn resolve_path_utf16(
        &mut self,
        path: &[u16],
    ) -> Result<ResolvedPath, PathError<D::Error>> {
        resolve_source(self, PathSource::Utf16(path))
    }

    /// Resolves an absolute UTF-8 path and opens the regular file it names.
    ///
    /// The final entry must be a regular file. A directory or the root fails
    /// with [`PathError::IsDirectory`] before opening. A successful resolution
    /// reuses [`FatTable::open_file`], so the complete cluster chain is
    /// validated before the returned [`FileReader`] can read file data.
    pub fn open_file_path<'t>(
        &'t mut self,
        path: &str,
    ) -> Result<FileReader<'t, 'a, D>, PathError<D::Error>> {
        let target = self.resolve_path(path)?;
        self.open_resolved(target)
    }

    /// Resolves an absolute UTF-16 path and opens the regular file it names.
    ///
    /// This is the code-unit counterpart of [`Self::open_file_path`].
    pub fn open_file_path_utf16<'t>(
        &'t mut self,
        path: &[u16],
    ) -> Result<FileReader<'t, 'a, D>, PathError<D::Error>> {
        let target = self.resolve_path_utf16(path)?;
        self.open_resolved(target)
    }

    fn open_resolved<'t>(
        &'t mut self,
        target: ResolvedPath,
    ) -> Result<FileReader<'t, 'a, D>, PathError<D::Error>> {
        match target {
            ResolvedPath::Root => Err(PathError::IsDirectory),
            ResolvedPath::Entry(entry) if entry.is_directory() => Err(PathError::IsDirectory),
            ResolvedPath::Entry(entry) => self.open_file(&entry).map_err(PathError::File),
        }
    }
}
