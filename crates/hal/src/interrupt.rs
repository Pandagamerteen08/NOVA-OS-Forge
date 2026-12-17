//! Interrupt and timer abstractions.

use crate::Result;

/// Description of one interrupt route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptLine {
    /// Interrupt request or GSI number.
    pub irq: u32,
    /// True when the source is level-triggered.
    pub level_triggered: bool,
}

/// Interrupt controller operations provided by the architecture layer.
pub trait InterruptController {
    /// Registers a handler identifier for an interrupt line.
    fn route(&mut self, line: InterruptLine, handler_id: u32) -> Result<()>;
    /// Masks one interrupt line.
    fn mask(&mut self, irq: u32) -> Result<()>;
    /// Unmasks one interrupt line.
    fn unmask(&mut self, irq: u32) -> Result<()>;
    /// Acknowledges one interrupt.
    fn end_of_interrupt(&mut self, irq: u32) -> Result<()>;
}

/// Monotonic timer device.
pub trait TimerDevice {
    /// Calibrated frequency in ticks per second, or zero when unavailable.
    fn frequency_hz(&self) -> u64;
    /// Current monotonic tick count.
    fn ticks(&self) -> u64;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockInterrupts {
        masked: [bool; 16],
    }

    impl InterruptController for MockInterrupts {
        fn route(&mut self, line: InterruptLine, handler_id: u32) -> Result<()> {
            if handler_id == 0 || line.irq >= 16 {
                return Err(crate::Error::InvalidArgument);
            }
            self.masked[line.irq as usize] = true;
            Ok(())
        }

        fn mask(&mut self, irq: u32) -> Result<()> {
            if irq >= 16 {
                return Err(crate::Error::InvalidArgument);
            }
            self.masked[irq as usize] = true;
            Ok(())
        }

        fn unmask(&mut self, irq: u32) -> Result<()> {
            if irq >= 16 {
                return Err(crate::Error::InvalidArgument);
            }
            self.masked[irq as usize] = false;
            Ok(())
        }

        fn end_of_interrupt(&mut self, irq: u32) -> Result<()> {
            if irq >= 16 {
                return Err(crate::Error::InvalidArgument);
            }
            Ok(())
        }
    }

    #[test]
    fn interrupt_trait_is_mockable_and_bounded() {
        let mut controller = MockInterrupts {
            masked: [false; 16],
        };
        let line = InterruptLine {
            irq: 11,
            level_triggered: true,
        };
        assert_eq!(controller.route(line, 7), Ok(()));
        assert!(controller.masked[11]);
        assert_eq!(controller.unmask(11), Ok(()));
        assert!(!controller.masked[11]);
        assert_eq!(controller.end_of_interrupt(11), Ok(()));
        assert_eq!(
            controller.route(line, 0),
            Err(crate::Error::InvalidArgument)
        );
        assert_eq!(controller.mask(16), Err(crate::Error::InvalidArgument));
    }
}
