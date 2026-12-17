//! Theme tokens with exact sRGB-to-linear contrast math.
//!
//! Themes are token foundations, not a final desktop look. Contrast checks are
//! a design/test target based on WCAG 2.2 AA thresholds; they are not a
//! certification claim.

/// Target contrast ratio for normal text.
pub const AA_NORMAL_TEXT: f32 = 4.5;
/// Target contrast ratio for large text and non-text UI components.
pub const AA_LARGE_TEXT_OR_UI: f32 = 3.0;

/// sRGB channels converted to linear luminance scaled by 1,000,000.
#[rustfmt::skip]
const SRGB_TO_LINEAR: [u32; 256] = [
    0, 304, 607, 911, 1214, 1518, 1821, 2125,
    2428, 2732, 3035, 3347, 3677, 4025, 4391, 4777,
    5182, 5605, 6049, 6512, 6995, 7499, 8023, 8568,
    9134, 9721, 10330, 10960, 11612, 12286, 12983, 13702,
    14444, 15209, 15996, 16807, 17642, 18500, 19382, 20289,
    21219, 22174, 23153, 24158, 25187, 26241, 27321, 28426,
    29557, 30713, 31896, 33105, 34340, 35601, 36889, 38204,
    39546, 40915, 42311, 43735, 45186, 46665, 48172, 49707,
    51269, 52861, 54480, 56128, 57805, 59511, 61246, 63010,
    64803, 66626, 68478, 70360, 72272, 74214, 76185, 78187,
    80220, 82283, 84376, 86500, 88656, 90842, 93059, 95307,
    97587, 99899, 102242, 104616, 107023, 109462, 111932, 114435,
    116971, 119538, 122139, 124772, 127438, 130136, 132868, 135633,
    138432, 141263, 144128, 147027, 149960, 152926, 155926, 158961,
    162029, 165132, 168269, 171441, 174647, 177888, 181164, 184475,
    187821, 191202, 194618, 198069, 201556, 205079, 208637, 212231,
    215861, 219526, 223228, 226966, 230740, 234551, 238398, 242281,
    246201, 250158, 254152, 258183, 262251, 266356, 270498, 274677,
    278894, 283149, 287441, 291771, 296138, 300544, 304987, 309469,
    313989, 318547, 323143, 327778, 332452, 337164, 341914, 346704,
    351533, 356400, 361307, 366253, 371238, 376262, 381326, 386429,
    391572, 396755, 401978, 407240, 412543, 417885, 423268, 428690,
    434154, 439657, 445201, 450786, 456411, 462077, 467784, 473531,
    479320, 485150, 491021, 496933, 502886, 508881, 514918, 520996,
    527115, 533276, 539479, 545724, 552011, 558340, 564712, 571125,
    577580, 584078, 590619, 597202, 603827, 610496, 617207, 623960,
    630757, 637597, 644480, 651406, 658375, 665387, 672443, 679542,
    686685, 693872, 701102, 708376, 715694, 723055, 730461, 737910,
    745404, 752942, 760525, 768151, 775822, 783538, 791298, 799103,
    806952, 814847, 822786, 830770, 838799, 846873, 854993, 863157,
    871367, 879622, 887923, 896269, 904661, 913099, 921582, 930111,
    938686, 947307, 955973, 964686, 973445, 982251, 991102, 1000000,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// WCAG 2.x relative luminance for sRGB colors.
    pub fn relative_luminance(self) -> f32 {
        let r = u64::from(SRGB_TO_LINEAR[usize::from(self.r)]);
        let g = u64::from(SRGB_TO_LINEAR[usize::from(self.g)]);
        let b = u64::from(SRGB_TO_LINEAR[usize::from(self.b)]);
        let linear = 2126u64 * r + 7152u64 * g + 722u64 * b;
        linear as f32 / 10_000_000_000.0
    }

    /// Mixes toward `other` by `percent` (0..=100).
    pub const fn mix(self, other: Self, percent: u8) -> Self {
        let p = if percent > 100 { 100 } else { percent } as u16;
        let inv = 100 - p;
        let r = (self.r as u16 * inv + other.r as u16 * p + 50) / 100;
        let g = (self.g as u16 * inv + other.g as u16 * p + 50) / 100;
        let b = (self.b as u16 * inv + other.b as u16 * p + 50) / 100;
        Self::new(r as u8, g as u8, b as u8)
    }
}

/// WCAG contrast ratio between two colors, from 1.0 to 21.0.
pub fn contrast_ratio(first: Rgb, second: Rgb) -> f32 {
    let a = first.relative_luminance();
    let b = second.relative_luminance();
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Returns a text color (black or white) with the highest contrast on `surface`.
pub fn readable_on(surface: Rgb) -> Rgb {
    let black = Rgb::new(0, 0, 0);
    let white = Rgb::new(255, 255, 255);
    if contrast_ratio(black, surface) >= contrast_ratio(white, surface) {
        black
    } else {
        white
    }
}

/// Deterministically adjusts an accent color toward white or black until it
/// meets the UI-component contrast target against `surface`.
pub fn adjust_accent(requested: Rgb, surface: Rgb) -> Rgb {
    let mut accent = requested;
    let surface_lum = surface.relative_luminance();
    let target = if surface_lum < 0.5 {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    let mut step = 0;
    while contrast_ratio(accent, surface) < AA_LARGE_TEXT_OR_UI && step < 16 {
        accent = accent.mix(target, 25);
        step += 1;
    }
    accent
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeKind {
    Light,
    Dark,
    HighContrast,
    OledBlack,
}

/// Semantic theme token set. The final desktop theme is out of scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Theme {
    pub kind: ThemeKind,
    pub background: Rgb,
    pub surface: Rgb,
    pub text: Rgb,
    pub muted_text: Rgb,
    pub accent: Rgb,
    pub accent_text: Rgb,
    pub border: Rgb,
    pub focus: Rgb,
    pub error: Rgb,
    pub success: Rgb,
}

impl Theme {
    /// Builds a theme with a deterministic adjusted accent.
    pub fn new(kind: ThemeKind, requested_accent: Rgb) -> Self {
        let (background, surface, text, muted_text, border, error, success) = match kind {
            ThemeKind::Light => (
                Rgb::new(245, 246, 250),
                Rgb::new(255, 255, 255),
                Rgb::new(24, 28, 38),
                Rgb::new(82, 88, 102),
                Rgb::new(92, 98, 112),
                Rgb::new(176, 24, 34),
                Rgb::new(20, 110, 60),
            ),
            ThemeKind::Dark => (
                Rgb::new(16, 18, 24),
                Rgb::new(28, 31, 40),
                Rgb::new(240, 244, 252),
                Rgb::new(178, 186, 202),
                Rgb::new(120, 130, 152),
                Rgb::new(255, 120, 120),
                Rgb::new(110, 220, 150),
            ),
            ThemeKind::HighContrast => (
                Rgb::new(0, 0, 0),
                Rgb::new(0, 0, 0),
                Rgb::new(255, 255, 255),
                Rgb::new(230, 230, 230),
                Rgb::new(255, 255, 255),
                Rgb::new(255, 170, 170),
                Rgb::new(170, 255, 170),
            ),
            ThemeKind::OledBlack => (
                Rgb::new(0, 0, 0),
                Rgb::new(0, 0, 0),
                Rgb::new(245, 245, 245),
                Rgb::new(190, 190, 190),
                Rgb::new(150, 150, 150),
                Rgb::new(255, 140, 140),
                Rgb::new(140, 255, 160),
            ),
        };
        let accent = adjust_accent(requested_accent, surface);
        let accent_text = readable_on(accent);
        let focus = accent;
        Self {
            kind,
            background,
            surface,
            text,
            muted_text,
            accent,
            accent_text,
            border,
            focus,
            error,
            success,
        }
    }

    /// Default accent for a theme kind.
    pub fn default_for(kind: ThemeKind) -> Self {
        Self::new(kind, Rgb::new(64, 132, 255))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ThemeKind; 4] = [
        ThemeKind::Light,
        ThemeKind::Dark,
        ThemeKind::HighContrast,
        ThemeKind::OledBlack,
    ];

    #[test]
    fn black_and_white_have_the_known_ratio() {
        let ratio = contrast_ratio(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((ratio - 21.0).abs() < 0.01, "ratio was {ratio}");
        assert!((contrast_ratio(Rgb::new(50, 60, 70), Rgb::new(50, 60, 70)) - 1.0).abs() < 0.001);
    }

    #[test]
    fn key_text_pairs_meet_the_normal_text_target_for_every_theme() {
        for kind in KINDS {
            let theme = Theme::default_for(kind);
            for (label, foreground) in [
                ("text/surface", theme.text),
                ("text/background", theme.text),
                ("muted/surface", theme.muted_text),
                ("muted/background", theme.muted_text),
                ("error/surface", theme.error),
                ("success/surface", theme.success),
            ] {
                let background = if label.ends_with("background") {
                    theme.background
                } else {
                    theme.surface
                };
                let ratio = contrast_ratio(foreground, background);
                assert!(
                    ratio >= AA_NORMAL_TEXT,
                    "{kind:?} {label} contrast {ratio} < {AA_NORMAL_TEXT}"
                );
            }
            let accent_text = contrast_ratio(theme.accent_text, theme.accent);
            assert!(
                accent_text >= AA_NORMAL_TEXT,
                "{kind:?} accent text contrast {accent_text}"
            );
        }
    }

    #[test]
    fn focus_and_border_tokens_meet_ui_component_contrast() {
        for kind in KINDS {
            let theme = Theme::default_for(kind);
            for (label, color) in [("border", theme.border), ("focus", theme.focus)] {
                let ratio = contrast_ratio(color, theme.background);
                assert!(
                    ratio >= AA_LARGE_TEXT_OR_UI,
                    "{kind:?} {label} contrast {ratio}"
                );
            }
            assert!(contrast_ratio(theme.accent, theme.surface) >= AA_LARGE_TEXT_OR_UI);
        }
    }

    #[test]
    fn accent_adjustment_is_deterministic_and_fixes_low_contrast_accents() {
        let requested = Rgb::new(250, 250, 250);
        let light_a = Theme::new(ThemeKind::Light, requested);
        let light_b = Theme::new(ThemeKind::Light, requested);
        assert_eq!(light_a, light_b);
        assert!(contrast_ratio(light_a.accent, light_a.surface) >= AA_LARGE_TEXT_OR_UI);
        assert_ne!(light_a.accent, requested);

        let oled = Theme::new(ThemeKind::OledBlack, Rgb::new(0, 0, 0));
        assert!(contrast_ratio(oled.accent, oled.surface) >= AA_LARGE_TEXT_OR_UI);

        let vivid = Theme::new(ThemeKind::Dark, Rgb::new(64, 132, 255));
        assert_eq!(vivid.accent, Rgb::new(64, 132, 255));
    }

    #[test]
    fn oled_background_and_surface_are_true_black() {
        let theme = Theme::default_for(ThemeKind::OledBlack);
        assert_eq!(theme.background, Rgb::new(0, 0, 0));
        assert_eq!(theme.surface, Rgb::new(0, 0, 0));
    }

    #[test]
    fn color_mixing_is_clamped() {
        let a = Rgb::new(10, 20, 30);
        let b = Rgb::new(200, 100, 0);
        assert_eq!(a.mix(b, 0), a);
        assert_eq!(a.mix(b, 100), b);
        assert_eq!(a.mix(b, 255), b);
    }
}
