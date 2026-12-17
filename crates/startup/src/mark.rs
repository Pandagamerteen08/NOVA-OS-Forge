//! Neutral geometric NOVA startup mark and subtle bounded motion model.

/// Coordinate space of the mark.
pub const MARK_VIEWBOX: u16 = 240;
/// One full subtle motion cycle.
pub const MARK_MOTION_PERIOD_MS: u32 = 1_600;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarkPoint {
    pub x: i16,
    pub y: i16,
}

const fn point(x: i16, y: i16) -> MarkPoint {
    MarkPoint { x, y }
}

/// Simple geometric primitives. Polygons have at most four points.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MarkShape {
    Polygon { points: [MarkPoint; 4], count: u8 },
    Circle { center: MarkPoint, radius: u8 },
}

const fn polygon(a: MarkPoint, b: MarkPoint, c: MarkPoint, d: MarkPoint) -> MarkShape {
    MarkShape::Polygon {
        points: [a, b, c, d],
        count: 4,
    }
}

/// Neutral geometric working mark: two upright bars, one diagonal connector
/// and one accent dot. It is a bounded vector model, not a final brand asset.
pub const NOVA_MARK_SHAPES: &[MarkShape] = &[
    polygon(point(34, 46), point(58, 46), point(58, 194), point(34, 194)),
    polygon(
        point(182, 46),
        point(206, 46),
        point(206, 194),
        point(182, 194),
    ),
    polygon(
        point(50, 46),
        point(72, 46),
        point(190, 194),
        point(168, 194),
    ),
    MarkShape::Circle {
        center: point(120, 32),
        radius: 8,
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarkMotion {
    /// Line reveal progress from 0 to 100.
    pub line_progress_percent: u8,
    /// Subtle glow pulse from 0 to 50.
    pub pulse_percent: u8,
    /// True when motion is disabled and the static full mark is shown.
    pub is_static: bool,
}

/// Returns a bounded motion frame for an elapsed time. Reduced motion always
/// returns the static complete mark.
pub const fn mark_motion(elapsed_ms: u32, reduced_motion: bool) -> MarkMotion {
    if reduced_motion {
        return MarkMotion {
            line_progress_percent: 100,
            pulse_percent: 0,
            is_static: true,
        };
    }
    let phase = elapsed_ms % MARK_MOTION_PERIOD_MS;
    let line_progress_percent = ((phase * 100) / MARK_MOTION_PERIOD_MS) as u8;
    let half = MARK_MOTION_PERIOD_MS / 2;
    let pulse_percent = if phase < half {
        ((phase * 50) / half) as u8
    } else {
        (((MARK_MOTION_PERIOD_MS - phase) * 50) / half) as u8
    };
    MarkMotion {
        line_progress_percent,
        pulse_percent,
        is_static: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_shapes_are_inside_the_bounded_viewbox() {
        assert!(!NOVA_MARK_SHAPES.is_empty());
        for shape in NOVA_MARK_SHAPES {
            match shape {
                MarkShape::Polygon { points, count } => {
                    assert!(*count <= 4);
                    for point in &points[..usize::from(*count)] {
                        assert!(point.x >= 0 && point.x <= MARK_VIEWBOX as i16);
                        assert!(point.y >= 0 && point.y <= MARK_VIEWBOX as i16);
                    }
                }
                MarkShape::Circle { center, radius } => {
                    assert!(*radius > 0 && *radius <= 64);
                    assert!(center.x >= i16::from(*radius));
                    assert!(center.x <= MARK_VIEWBOX as i16);
                    assert!(center.y >= i16::from(*radius));
                    assert!(center.y <= MARK_VIEWBOX as i16);
                }
            }
        }
    }

    #[test]
    fn mark_motion_is_deterministic_and_bounded() {
        let start = mark_motion(0, false);
        assert_eq!(start.line_progress_percent, 0);
        assert_eq!(start.pulse_percent, 0);
        assert!(!start.is_static);
        let mut max_line = 0;
        let mut max_pulse = 0;
        for elapsed in (0..=10_000u32).step_by(37) {
            let frame = mark_motion(elapsed, false);
            assert!(frame.line_progress_percent <= 100);
            assert!(frame.pulse_percent <= 50);
            assert!(!frame.is_static);
            max_line = max_line.max(frame.line_progress_percent);
            max_pulse = max_pulse.max(frame.pulse_percent);
            assert_eq!(frame, mark_motion(elapsed, false));
        }
        assert!(max_line > 90);
        assert!(max_pulse > 40);
        assert_eq!(mark_motion(MARK_MOTION_PERIOD_MS, false), start);
    }

    #[test]
    fn reduced_motion_is_always_static_and_complete() {
        let expected = MarkMotion {
            line_progress_percent: 100,
            pulse_percent: 0,
            is_static: true,
        };
        for elapsed in [0, 1, 250, 800, 1_600, u32::MAX] {
            assert_eq!(mark_motion(elapsed, true), expected);
        }
    }
}
