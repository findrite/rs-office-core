// SPDX-License-Identifier: MIT OR Apache-2.0
//! WCAG 2.x contrast: relative luminance of sRGB colours and the ratio
//! between two of them, as defined in WCAG 2.2 under "relative luminance"
//! and "contrast ratio".

/// Minimum ratio for normal text at level AA.
pub const AA_NORMAL: f64 = 4.5;
/// Minimum ratio for large text at level AA.
pub const AA_LARGE: f64 = 3.0;

/// Parse six hex digits into sRGB bytes.
pub fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance of an sRGB colour, 0 for black to 1 for white.
pub fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

/// Contrast ratio of two colours, 1 to 21.
pub fn ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Whether text counts as large: at least 18 pt, or at least 14 pt and bold.
pub fn is_large_text(size_pt: f64, bold: bool) -> bool {
    size_pt >= 18.0 || (bold && size_pt >= 14.0)
}

/// The colour automatic text takes against a background: black on a light
/// one, white on a dark one.
pub fn automatic_text_on(background: [u8; 3]) -> [u8; 3] {
    if luminance(background) > 0.179 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_on_white_is_twenty_one_to_one() {
        assert!((ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
        assert!((ratio([255, 255, 255], [255, 255, 255]) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_known_grey_sits_on_the_threshold_side_it_should() {
        // #767676 on white is the lightest grey that still meets 4.5:1.
        assert!(ratio(parse_hex("767676").unwrap(), [255, 255, 255]) >= AA_NORMAL);
        assert!(ratio(parse_hex("777777").unwrap(), [255, 255, 255]) < AA_NORMAL);
    }

    #[test]
    fn large_text_is_decided_by_size_and_weight() {
        assert!(is_large_text(18.0, false));
        assert!(is_large_text(14.0, true));
        assert!(!is_large_text(14.0, false));
    }
}
