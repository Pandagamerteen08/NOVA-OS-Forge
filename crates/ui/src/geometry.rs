//! Bounded geometry, layout constraints and simple stack layout.

/// A point in logical surface coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A non-negative size in logical pixels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// An axis-aligned rectangle. Zero width or height marks an empty rectangle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn empty() -> Self {
        Self::new(0, 0, 0, 0)
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn right(self) -> i64 {
        self.x as i64 + self.width as i64
    }

    pub const fn bottom(self) -> i64 {
        self.y as i64 + self.height as i64
    }

    pub const fn size(self) -> Size {
        Size::new(self.width, self.height)
    }

    pub const fn origin(self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Returns true when `point` is inside the half-open rectangle.
    pub fn contains(self, point: Point) -> bool {
        if self.is_empty() {
            return false;
        }
        let px = i64::from(point.x);
        let py = i64::from(point.y);
        px >= i64::from(self.x)
            && px < self.right()
            && py >= i64::from(self.y)
            && py < self.bottom()
    }

    /// Returns the intersection of two rectangles, or `None`.
    pub fn intersect(self, other: Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let left = i64::from(self.x).max(i64::from(other.x));
        let top = i64::from(self.y).max(i64::from(other.y));
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            return None;
        }
        let width = right - left;
        let height = bottom - top;
        if width > i64::from(u32::MAX) || height > i64::from(u32::MAX) {
            return None;
        }
        Some(Self::new(
            i32::try_from(left).ok()?,
            i32::try_from(top).ok()?,
            width as u32,
            height as u32,
        ))
    }

    /// Shrinks the rectangle by the given edges, saturating at empty.
    pub fn inset(self, edges: Edges) -> Self {
        if self.is_empty() {
            return Self::empty();
        }
        let horizontal = u64::from(edges.left) + u64::from(edges.right);
        let vertical = u64::from(edges.top) + u64::from(edges.bottom);
        let width = u64::from(self.width).saturating_sub(horizontal);
        let height = u64::from(self.height).saturating_sub(vertical);
        if width == 0 || height == 0 {
            return Self::empty();
        }
        let x = i64::from(self.x) + i64::from(edges.left);
        let y = i64::from(self.y) + i64::from(edges.top);
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return Self::empty();
        };
        Self::new(
            x,
            y,
            u32::try_from(width).unwrap_or(u32::MAX),
            u32::try_from(height).unwrap_or(u32::MAX),
        )
    }

    /// Clips the rectangle to `bounds`.
    pub fn clip(self, bounds: Self) -> Self {
        self.intersect(bounds).unwrap_or(Self::empty())
    }
}

/// Insets for the four edges of a rectangle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Edges {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

impl Edges {
    pub const fn all(value: u32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    pub const fn symmetric(horizontal: u32, vertical: u32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
}

/// Places children vertically inside `area` with a fixed gap.
///
/// Returns the number of rectangles written. Items that do not fully fit are
/// omitted; no partial or overflowing rectangle is produced.
pub fn stack_vertical(area: Rect, gap: u32, heights: &[u32], out: &mut [Rect]) -> usize {
    if area.is_empty() {
        return 0;
    }
    let mut cursor = i64::from(area.y);
    let limit = area.bottom();
    let mut written = 0usize;
    for &height in heights {
        if written >= out.len() {
            break;
        }
        if height == 0 {
            continue;
        }
        let next = cursor.checked_add(i64::from(height)).unwrap_or(i64::MAX);
        if next > limit {
            break;
        }
        let Ok(y) = i32::try_from(cursor) else {
            break;
        };
        out[written] = Rect::new(area.x, y, area.width, height);
        written += 1;
        cursor = next.checked_add(i64::from(gap)).unwrap_or(i64::MAX);
    }
    written
}

/// Places children horizontally inside `area` with a fixed gap.
///
/// Returns the number of rectangles written. Items that do not fully fit are
/// omitted; no partial or overflowing rectangle is produced.
pub fn row_layout(area: Rect, gap: u32, widths: &[u32], out: &mut [Rect]) -> usize {
    if area.is_empty() {
        return 0;
    }
    let mut cursor = i64::from(area.x);
    let limit = area.right();
    let mut written = 0usize;
    for &width in widths {
        if written >= out.len() {
            break;
        }
        if width == 0 {
            continue;
        }
        let next = cursor.checked_add(i64::from(width)).unwrap_or(i64::MAX);
        if next > limit {
            break;
        }
        let Ok(x) = i32::try_from(cursor) else {
            break;
        };
        out[written] = Rect::new(x, area.y, width, area.height);
        written += 1;
        cursor = next.checked_add(i64::from(gap)).unwrap_or(i64::MAX);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_contains_uses_half_open_bounds() {
        let rect = Rect::new(-10, 20, 30, 40);
        assert!(rect.contains(Point::new(-10, 20)));
        assert!(rect.contains(Point::new(19, 59)));
        assert!(!rect.contains(Point::new(20, 59)));
        assert!(!rect.contains(Point::new(0, 60)));
        assert!(!Rect::empty().contains(Point::new(0, 0)));
    }

    #[test]
    fn rectangle_intersection_and_clipping_are_safe() {
        let a = Rect::new(0, 0, 100, 100);
        let b = Rect::new(50, 60, 100, 10);
        assert_eq!(a.intersect(b), Some(Rect::new(50, 60, 50, 10)));
        assert_eq!(a.intersect(Rect::new(200, 0, 10, 10)), None);
        assert_eq!(a.clip(Rect::new(-5, -5, 10, 10)), Rect::new(0, 0, 5, 5));
        assert_eq!(a.clip(Rect::new(200, 0, 10, 10)), Rect::empty());
    }

    #[test]
    fn inset_saturates_instead_of_overflowing() {
        let r = Rect::new(4, 5, 10, 6);
        assert_eq!(r.inset(Edges::all(2)), Rect::new(6, 7, 6, 2));
        assert_eq!(r.inset(Edges::all(10)), Rect::empty());
        assert_eq!(
            Rect::new(i32::MAX, 0, 10, 10).inset(Edges::all(0)),
            Rect::new(i32::MAX, 0, 10, 10)
        );
    }

    #[test]
    fn vertical_stack_stops_before_overflow() {
        let mut out = [Rect::empty(); 4];
        let count = stack_vertical(Rect::new(10, 10, 80, 50), 5, &[10, 10, 20, 20], &mut out);
        assert_eq!(count, 3);
        assert_eq!(out[0], Rect::new(10, 10, 80, 10));
        assert_eq!(out[1], Rect::new(10, 25, 80, 10));
        assert_eq!(out[2], Rect::new(10, 40, 80, 20));
    }

    #[test]
    fn horizontal_row_stops_at_area_width() {
        let mut out = [Rect::empty(); 4];
        let count = row_layout(Rect::new(0, 0, 60, 20), 4, &[20, 20, 20, 20], &mut out);
        assert_eq!(count, 2);
        assert_eq!(out[0], Rect::new(0, 0, 20, 20));
        assert_eq!(out[1], Rect::new(24, 0, 20, 20));
    }

    #[test]
    fn empty_and_zero_sized_items_are_ignored() {
        let mut out = [Rect::empty(); 2];
        assert_eq!(stack_vertical(Rect::empty(), 0, &[10], &mut out), 0);
        assert_eq!(
            stack_vertical(Rect::new(0, 0, 10, 10), 0, &[0, 10], &mut out),
            1
        );
        assert_eq!(
            row_layout(Rect::new(0, 0, 10, 10), 0, &[0, 10], &mut out),
            1
        );
    }
}
