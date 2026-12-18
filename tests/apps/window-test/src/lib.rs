//! Host-testable model for the NOVA two-window graphical test application.
//!
//! The model owns two independent window states, their controls, text field,
//! timer, pointer/key handling and dirty flags. It speaks the display
//! service's event vocabulary from `nova-compositor::wire`, while rendering
//! uses the shared ring-3 UI library. The freestanding entry point in
//! `main.rs` wires this model to the display-service IPC endpoint and shared
//! surfaces.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod app;

pub use app::{
    BUTTON_PRIMARY, BUTTON_SECONDARY, TEXT_FIELD, TIMER_STATUS, WINDOW_COUNT, WindowState,
    WindowTestApp,
};
