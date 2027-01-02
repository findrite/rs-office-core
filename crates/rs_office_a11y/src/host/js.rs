// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text handling that agrees with JavaScript, unit for unit.
//!
//! The host rules were first written in TypeScript and still run there as a
//! fallback, so both engines must give the same answer for the same text.
//! JavaScript strings are UTF-16: lengths, slices and hashes count code
//! units, `\s` and `trim` use ECMAScript's white space set, and a regular
//! expression without the `u` flag matches one code unit at a time. This
//! module reproduces exactly that much, and nothing else: a matcher for the
//! small pattern subset the rules use (literals, classes, groups,
//! alternation, `? * + {m,n}`, `^ $ \b`, `\d \w \s \S`, flag `i`).

/// ECMAScript `WhiteSpace` and `LineTerminator`.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn is_space_unit(u: u16) -> bool {
    char::from_u32(u32::from(u)).is_some_and(is_space)
}

/// `String.prototype.trim`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `String.prototype.trimEnd`.
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `s.trim() === ''`.
pub fn blank(s: &str) -> bool {
    trim(s).is_empty()
}

/// `String.prototype.length`.
pub fn len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The first `units` UTF-16 code units, never ending between the two halves
/// of a character outside the basic plane (the TypeScript engine's `clip`
/// does the same, so neither produces half a character).
pub fn clip(s: &str, units: usize) -> &str {
    let mut used = 0;
    for (at, c) in s.char_indices() {
        if used + c.len_utf16() > units {
            return &s[..at];
        }
        used += c.len_utf16();
    }
    s
}

/// `s.replace(/\s+/g, ' ')`.
pub fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// The number of matches of `/\S+/g`.
pub fn words(s: &str) -> usize {
    s.split(is_space).filter(|w| !w.is_empty()).count()
}

/// `String.prototype.toLowerCase`.
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// 32-bit FNV-1a over UTF-16 units, each part followed by a zero unit; eight
/// hex digits. The TypeScript `contentHash`.
pub fn content_hash<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for part in parts {
        for unit in part.encode_utf16().chain(std::iter::once(0)) {
            h = (h ^ u32::from(unit)).wrapping_mul(0x0100_0193);
        }
    }
    format!("{h:08x}")
}

/// `Number.prototype.toString` for the numbers the rules print: whole
/// numbers without a fraction, others in the shortest form that reads back.
pub fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

// ── Patterns ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum Item {
    Unit(u16),
    Class {
        ranges: Vec<(u16, u16)>,
        space: Option<bool>,
        digit: bool,
        word: bool,
        negate: bool,
    },
    Group(Vec<Vec<Item>>),
    Repeat(Box<Item>, usize, usize),
    Start,
    End,
    Boundary,
}

/// A compiled pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    alternatives: Vec<Vec<Item>>,
    ignore_case: bool,
}

/// ECMAScript `Canonicalize` without the `u` flag: the upper-case form when
/// it is one code unit, except that nothing outside ASCII folds into ASCII.
fn canonical(u: u16) -> u16 {
    let Some(c) = char::from_u32(u32::from(u)) else {
        return u;
    };
    let mut upper = c.to_uppercase();
    let (Some(first), None) = (upper.next(), upper.next()) else {
        return u;
    };
    let up = first as u32;
    if up > 0xffff || (u >= 128 && up < 128) {
        u
    } else {
        up as u16
    }
}

fn is_word(u: u16) -> bool {
    u < 128 && ((u as u8).is_ascii_alphanumeric() || u == u16::from(b'_'))
}

impl Pattern {
    /// Compile a pattern. Panics on syntax outside the supported subset;
    /// every pattern is a constant of this crate and is compiled in a test.
    pub fn new(source: &str, ignore_case: bool) -> Self {
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut at = 0;
        let alternatives = parse_alternatives(&units, &mut at);
        assert!(at == units.len(), "unbalanced ')' in pattern {source}");
        Pattern {
            alternatives,
            ignore_case,
        }
    }

    /// `pattern.test(text)`: whether the pattern matches anywhere.
    pub fn test(&self, text: &str) -> bool {
        let input: Vec<u16> = text.encode_utf16().collect();
        (0..=input.len()).any(|start| {
            self.alternatives
                .iter()
                .any(|seq| self.seq(seq, &input, start, &mut |_| true))
        })
    }

    /// The end of the match that starts at the first unit, if there is one.
    /// For patterns anchored with `^`.
    pub fn prefix(&self, text: &str) -> Option<usize> {
        let input: Vec<u16> = text.encode_utf16().collect();
        let mut end = None;
        for seq in &self.alternatives {
            if self.seq(seq, &input, 0, &mut |e| {
                end = Some(e);
                true
            }) {
                break;
            }
        }
        end
    }

    fn same(&self, a: u16, b: u16) -> bool {
        a == b || (self.ignore_case && canonical(a) == canonical(b))
    }

    fn seq(
        &self,
        items: &[Item],
        input: &[u16],
        at: usize,
        then: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        let Some((first, rest)) = items.split_first() else {
            return then(at);
        };
        match first {
            Item::Start => at == 0 && self.seq(rest, input, at, then),
            Item::End => at == input.len() && self.seq(rest, input, at, then),
            Item::Boundary => {
                let before = at > 0 && is_word(input[at - 1]);
                let after = at < input.len() && is_word(input[at]);
                before != after && self.seq(rest, input, at, then)
            },
            Item::Group(alternatives) => alternatives
                .iter()
                .any(|alt| self.seq(alt, input, at, &mut |end| self.seq(rest, input, end, then))),
            Item::Repeat(item, min, max) => self.repeat(item, *min, *max, 0, rest, input, at, then),
            single => {
                at < input.len()
                    && self.unit(single, input[at])
                    && self.seq(rest, input, at + 1, then)
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &self,
        item: &Item,
        min: usize,
        max: usize,
        done: usize,
        rest: &[Item],
        input: &[u16],
        at: usize,
        then: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        // Greedy: one more repetition first, then the rest of the pattern.
        if done < max
            && self.seq(std::slice::from_ref(item), input, at, &mut |end| {
                end > at && self.repeat(item, min, max, done + 1, rest, input, end, then)
            })
        {
            return true;
        }
        done >= min && self.seq(rest, input, at, then)
    }

    fn unit(&self, item: &Item, u: u16) -> bool {
        match item {
            Item::Unit(want) => self.same(*want, u),
            Item::Class {
                ranges,
                space,
                digit,
                word,
                negate,
            } => {
                let in_ranges = |x: u16| ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&x));
                let mut hit = in_ranges(u)
                    || space.is_some_and(|want| is_space_unit(u) == want)
                    || (*digit && (u16::from(b'0')..=u16::from(b'9')).contains(&u))
                    || (*word && is_word(u));
                if !hit && self.ignore_case {
                    hit = ranges.iter().any(|(lo, hi)| {
                        if lo == hi {
                            canonical(*lo) == canonical(u)
                        } else {
                            // A range under `i`: the unit in either case.
                            let c = char::from_u32(u32::from(u));
                            c.is_some_and(|c| {
                                c.to_lowercase().chain(c.to_uppercase()).any(|v| {
                                    (u32::from(*lo)..=u32::from(*hi)).contains(&(v as u32))
                                })
                            })
                        }
                    });
                }
                hit != *negate
            },
            _ => false,
        }
    }
}

fn parse_alternatives(p: &[u16], at: &mut usize) -> Vec<Vec<Item>> {
    let mut alternatives = vec![Vec::new()];
    while *at < p.len() {
        let c = char::from_u32(u32::from(p[*at])).unwrap_or('\u{fffd}');
        match c {
            ')' => break,
            '|' => {
                *at += 1;
                alternatives.push(Vec::new());
                continue;
            },
            _ => {},
        }
        let item = parse_item(p, at);
        let item = parse_quantifier(p, at, item);
        alternatives.last_mut().expect("one alternative").push(item);
    }
    alternatives
}

fn unit(c: char) -> u16 {
    let mut buf = [0u16; 2];
    let encoded = c.encode_utf16(&mut buf);
    assert!(encoded.len() == 1, "a pattern may only name basic-plane characters");
    encoded[0]
}

fn shorthand(c: char) -> Option<Item> {
    let class = |space, digit, word| Item::Class {
        ranges: Vec::new(),
        space,
        digit,
        word,
        negate: false,
    };
    match c {
        'd' => Some(class(None, true, false)),
        'w' => Some(class(None, false, true)),
        's' => Some(class(Some(true), false, false)),
        'S' => Some(class(Some(false), false, false)),
        _ => None,
    }
}

fn parse_item(p: &[u16], at: &mut usize) -> Item {
    let c = char::from_u32(u32::from(p[*at])).unwrap_or('\u{fffd}');
    *at += 1;
    match c {
        '^' => Item::Start,
        '$' => Item::End,
        '(' => {
            let inner = parse_alternatives(p, at);
            assert!(*at < p.len() && p[*at] == unit(')'), "unclosed '(' in a pattern");
            *at += 1;
            Item::Group(inner)
        },
        '[' => {
            let mut ranges = Vec::new();
            let (mut space, mut digit, mut word) = (None, false, false);
            let negate = p.get(*at) == Some(&unit('^'));
            if negate {
                *at += 1;
            }
            while p[*at] != unit(']') {
                let mut lo = p[*at];
                *at += 1;
                if lo == unit('\\') {
                    let e = char::from_u32(u32::from(p[*at])).unwrap_or('\u{fffd}');
                    *at += 1;
                    match shorthand(e) {
                        Some(Item::Class {
                            space: s,
                            digit: d,
                            word: w,
                            ..
                        }) => {
                            space = space.or(s);
                            digit |= d;
                            word |= w;
                            continue;
                        },
                        _ => lo = unit(e),
                    }
                }
                if p[*at] == unit('-') && p[*at + 1] != unit(']') {
                    ranges.push((lo, p[*at + 1]));
                    *at += 2;
                } else {
                    ranges.push((lo, lo));
                }
            }
            *at += 1;
            Item::Class {
                ranges,
                space,
                digit,
                word,
                negate,
            }
        },
        '\\' => {
            let e = char::from_u32(u32::from(p[*at])).unwrap_or('\u{fffd}');
            *at += 1;
            if e == 'b' {
                Item::Boundary
            } else {
                shorthand(e).unwrap_or(Item::Unit(unit(e)))
            }
        },
        other => Item::Unit(unit(other)),
    }
}

fn parse_quantifier(p: &[u16], at: &mut usize, item: Item) -> Item {
    let Some(&next) = p.get(*at) else {
        return item;
    };
    let (min, max) = match char::from_u32(u32::from(next)) {
        Some('?') => (0, 1),
        Some('*') => (0, usize::MAX),
        Some('+') => (1, usize::MAX),
        Some('{') => {
            let close = p[*at..]
                .iter()
                .position(|u| *u == unit('}'))
                .expect("unclosed '{' in a pattern")
                + *at;
            let body = String::from_utf16_lossy(&p[*at + 1..close]);
            *at = close;
            match body.split_once(',') {
                Some((lo, hi)) => (
                    lo.parse().expect("a count"),
                    if hi.is_empty() {
                        usize::MAX
                    } else {
                        hi.parse().expect("a count")
                    },
                ),
                None => {
                    let n = body.parse().expect("a count");
                    (n, n)
                },
            }
        },
        _ => return item,
    };
    *at += 1;
    Item::Repeat(Box::new(item), min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_slices_and_hashes_count_utf16_units() {
        assert_eq!(len("a😀b"), 4);
        assert_eq!(clip("a😀b", 2), "a", "half an emoji is not kept");
        assert_eq!(clip("a😀b", 3), "a😀");
        assert_eq!(clip("abc", 9), "abc");
        // Values from the TypeScript contentHash.
        assert_eq!(content_hash([""]), "050c5d1f");
        assert_eq!(content_hash(["list", "a", "b"]), content_hash(["list", "a", "b"]));
        assert_ne!(content_hash(["ab"]), content_hash(["a", "b"]));
    }

    #[test]
    fn white_space_is_the_ecmascript_set() {
        assert_eq!(trim("\u{feff}\u{a0} x \u{2028}"), "x");
        assert_eq!(collapse_spaces("a \u{a0}\n b"), "a b");
        assert_eq!(words("  one\u{a0}two\tthree "), 3);
        assert!(blank("\u{3000}"));
        assert!(!blank("\u{200b}"), "a zero-width space is not white space in ECMAScript");
    }

    #[test]
    fn patterns_match_as_javascript_does() {
        let ext = Pattern::new(r"\.(docx?|docm|pptx?|pptm)$", true);
        assert!(ext.test("Report.DOCX"));
        assert!(ext.test("a.doc"));
        assert!(!ext.test("a.docx.pdf"));
        let name = Pattern::new(r"_|\.\w{2,4}$|\b(final|draft|copy|v\d+)\b|^copy of ", true);
        for yes in [
            "my_file",
            "report.pdf",
            "Plan FINAL",
            "notes v12",
            "Copy of plan",
        ] {
            assert!(name.test(yes), "{yes}");
        }
        for no in ["Annual report", "finally", "A.b", "preview"] {
            assert!(!name.test(no), "{no}");
        }
        let bullet = Pattern::new(r"^\s*[-–—*•·▪◦‣]\s+", false);
        assert!(bullet.test(" • item"));
        assert!(!bullet.test("-item"));
        let numbered = Pattern::new(r"^\s*\(?(\d{1,3}|[a-zA-Z])[.)]\s+", false);
        assert!(numbered.test("(a) x") && numbered.test("12. x") && !numbered.test("1234. x"));
        assert_eq!(numbered.prefix("12. x"), Some(4));
    }

    #[test]
    fn case_folding_follows_canonicalize() {
        let p = Pattern::new("^ads[ıi]z (belge|sunu)$", true);
        assert!(p.test("ADSIZ BELGE"), "I folds with i");
        assert!(p.test("adsız sunu"));
        assert!(!p.test("ADSİZ BELGE"), "a dotted capital I folds with nothing in ASCII");
        let s = Pattern::new("^[sş]ekil$", true);
        assert!(s.test("Şekil") && s.test("SEKIL"));
        let range = Pattern::new("^[a-z]+$", true);
        assert!(range.test("ABC"));
    }
}
