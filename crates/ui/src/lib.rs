//! Native NOVA accessible user-interface foundations.
//!
//! This crate is `no_std`, allocation-free and contains no hardware or
//! syscall access. It provides bounded geometry/layout, widget models, input
//! routing including the trusted credential path, a deterministic semantic
//! accessibility tree, theme tokens with WCAG contrast math, scaling and
//! motion preferences, English externalizable strings, strict UTF-8 boundary
//! validation, US English regional formatting and keyboard-layout mapping.
//!
//! It is a foundation for startup, installer, setup, Settings and
//! applications. It is not a desktop shell and does not draw pixels itself.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod event;
pub mod geometry;
pub mod scale;
pub mod semantic;
pub mod strings;
pub mod theme;
pub mod widgets;

/// Errors returned by the bounded UI toolkit. Input-driven failures return an
/// error instead of panicking or truncating silently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiError {
    /// A fixed-capacity collection is full.
    Capacity,
    /// A caller-supplied output buffer is too small.
    BufferTooSmall,
    /// A value is invalid for the requested operation.
    InvalidArgument,
    /// Input is not valid UTF-8.
    InvalidUtf8,
    /// A catalogue entry is missing.
    MissingString,
    /// A message template is malformed.
    InvalidTemplate,
    /// A template placeholder has no supplied parameter.
    MissingPlaceholder,
    /// A supplied parameter is not used by the template.
    UnusedPlaceholder,
    /// The requested layout or feature is not registered.
    UnsupportedLayout,
    /// The requested node was not found.
    NotFound,
    /// The control is disabled.
    Disabled,
    /// The control cannot take focus.
    NotFocusable,
    /// A modal dialog traps focus inside its subtree.
    FocusTrapped,
    /// No modal dialog is open.
    NoDialog,
    /// The requested date or time value is invalid.
    InvalidDateTime,
}

pub use event::{
    InputRouter, InputTarget, Key, Modifiers, PointerButton, RoutedInput, ShortcutAction,
    ShortcutBinding, ShortcutTable, UiEvent,
};
pub use geometry::{Edges, Point, Rect, Size, row_layout, stack_vertical};
pub use scale::{
    MAX_INTERFACE_SCALE_PERCENT, MAX_TEXT_SCALE_PERCENT, MIN_INTERFACE_SCALE_PERCENT,
    MIN_TEXT_SCALE_PERCENT, MotionPreference, Scaling, SoundCueKind, VisualCue, motion_duration_ms,
    scale_metric, visual_cue,
};
pub use semantic::{
    ACTION_ACTIVATE, ACTION_FOCUS, ACTION_SET_VALUE, AccessibilitySnapshot, MAX_SEMANTIC_NODES,
    NodeState, Role, SemanticNode, SemanticTree, TabOrder,
};
pub use strings::{
    ALL_STRING_KEYS, CatalogueEntry, Date, ENGLISH_CATALOGUE, KeyMapper, LayoutManager,
    NormalizedBoundary, Region, StringKey, Time, TimeZone, format_currency_usd, format_date,
    format_distance_miles, format_number, format_text_into, format_time, format_zoned_time,
    lookup_in, lookup_text, validate_catalogue, validate_template, validate_utf8_boundary,
};
pub use theme::{AA_LARGE_TEXT_OR_UI, AA_NORMAL_TEXT, Rgb, Theme, ThemeKind, contrast_ratio};
pub use widgets::{
    Button, ButtonKind, CompositionEvent, DialogModel, Label, ListItem, TextBuffer, TextField,
    WidgetError, WindowFrame, WindowHit,
};
