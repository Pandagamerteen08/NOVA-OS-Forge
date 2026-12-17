//! Bounded event queue used by each window.

use crate::protocol::{MAX_EVENT_QUEUE, WindowEvent};

/// Fixed-capacity event queue. When full, the oldest event is dropped so the
/// newest state change remains observable.
#[derive(Clone, Copy, Debug)]
pub struct EventQueue {
    entries: [Option<WindowEvent>; MAX_EVENT_QUEUE],
    len: usize,
}

impl EventQueue {
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_EVENT_QUEUE],
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, event: WindowEvent) {
        if self.len == MAX_EVENT_QUEUE {
            for index in 1..MAX_EVENT_QUEUE {
                self.entries[index - 1] = self.entries[index];
            }
            self.entries[MAX_EVENT_QUEUE - 1] = Some(event);
            return;
        }
        self.entries[self.len] = Some(event);
        self.len += 1;
    }

    pub fn pop(&mut self) -> Option<WindowEvent> {
        if self.len == 0 {
            return None;
        }
        let event = self.entries[0];
        for index in 1..self.len {
            self.entries[index - 1] = self.entries[index];
        }
        self.len -= 1;
        self.entries[self.len] = None;
        event
    }

    pub fn clear(&mut self) {
        self.entries = [None; MAX_EVENT_QUEUE];
        self.len = 0;
    }
}

impl Default for EventQueue {
    fn default() -> Self {
        Self::new()
    }
}
