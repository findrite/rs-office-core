// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where the look of a piece of content comes from.
//!
//! A font size in an Office file is rarely written on the text it applies
//! to. It may be stated on the run, by a character style, by a paragraph
//! style or one the style is based on, by the document defaults; on a slide
//! by the shape's own list style, the layout's placeholder, the master's, the
//! master's text styles, the presentation defaults; in a sheet by the cell's
//! format record or the named style behind it. A theme may supply the colour
//! or the font by reference.
//!
//! [`trace`] walks that chain for one node and reports, for each property,
//! the value in effect, which level stated it, and every farther level whose
//! statement it overrides. Nothing is flattened: a theme reference stays a
//! reference, with the colour it resolves to beside it, and a fix written
//! from this model changes the one level it names, never every user of a
//! shared style.
//!
//! What the file does not say is reported as such. `absent` means no level
//! states the property, so the application's built-in default applies and
//! this crate does not guess it. `unknown` means something states it in a
//! form that is not resolved here (a gradient, a pattern, a preset colour).
//! Levels that exist and are not consulted are listed in `notConsulted`.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Value, json};

use super::error::{A11yError, Code, Result};
use super::model::{DocumentSnapshot, Format, Node, NodeKind};
use super::ns;
use super::package::Package;
use super::xml::{ElemId, XmlDoc};

/// A colour or font named through the theme.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeRef {
    /// The name as written, for example `accent1`, `tx1` or `minorHAnsi`.
    pub name: String,
    /// The theme slot it maps to, for example `dk1`.
    pub slot: String,
    /// Adjustments as written, in order: `lumMod`, `lumOff`, `tint`, `shade`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transforms: Vec<(String, f64)>,
}

/// One level of the chain that states a property.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stated {
    /// `direct`, `paragraph`, `characterStyle`, `paragraphStyle`,
    /// `documentDefaults`, `shapeListStyle`, `layoutPlaceholder`,
    /// `masterPlaceholder`, `masterTextStyles`, `presentationDefaults`,
    /// `cellFormat`, `cellStyle`.
    pub level: String,
    /// Style id or name at that level, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// The part that states it.
    pub part: String,
    /// Locator of the stating element in that part.
    pub locator: String,
    /// The value, in the unit of [`Computed::unit`].
    pub value: Value,
    /// The value exactly as the file has it.
    pub raw: String,
    /// Present when the value is named through the theme.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeRef>,
}

/// The value of one property in effect on a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Computed {
    /// Property name, for example `font.sizePt`.
    pub name: String,
    /// `explicit`: stated on the content itself. `inherited`: stated by a
    /// style or a level above. `absent`: no level states it. `unknown`: a
    /// level states it in a form this crate does not resolve.
    pub state: String,
    /// The value in effect. Absent for `absent` and `unknown`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// `pt`, `hex`, `emu`, or none for names and flags.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<&'static str>,
    /// The level whose statement is in effect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Stated>,
    /// Farther levels that also state it, nearest first. Changing the
    /// source to match one of these is how a direct override is removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<Stated>,
    /// `high` unless something this crate does not read may change the
    /// value; then `medium` or `low`, with the reason in the trace's notes.
    pub confidence: &'static str,
}

/// The chain for one node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleTrace {
    /// The node.
    pub node_id: String,
    /// Its kind.
    pub kind: NodeKind,
    /// The levels that were consulted, nearest first.
    pub levels: Vec<String>,
    /// One entry per property.
    pub properties: Vec<Computed>,
    /// Levels and mechanisms that exist for this content and were not
    /// consulted, each with what it could change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_consulted: Vec<String>,
    /// Anything else a reader should know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A reusable style of the document.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleDef {
    /// Style id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// `paragraph`, `character`, `table`, `numbering`, `cell`.
    pub kind: String,
    /// The style it is based on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// Whether it is the default of its kind.
    pub default: bool,
    /// The part that defines it.
    pub part: String,
    /// Locator of its definition.
    pub locator: String,
    /// What it states itself, not what it inherits.
    pub properties: Vec<Stated>,
}

/// The theme a document's styles refer to.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    /// The theme part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Colour by slot (`dk1`, `lt1`, `accent1`…), six hex digits.
    pub colors: std::collections::BTreeMap<String, String>,
    /// Latin typeface of headings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub major_font: Option<String>,
    /// Latin typeface of body text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor_font: Option<String>,
}

/// The reusable styles of a document and its theme.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleSheet {
    /// Package format.
    pub format: Format,
    /// The theme.
    pub theme: Theme,
    /// What the document defaults state.
    pub defaults: Vec<Stated>,
    /// Named styles.
    pub styles: Vec<StyleDef>,
}

// ── Colour arithmetic ──────────────────────────────────────────────────────

fn parse_hex(hex: &str) -> Option<[f64; 3]> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some([c(0)?, c(2)?, c(4)?])
}

fn to_hex(rgb: [f64; 3]) -> String {
    let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

fn to_hsl([r, g, b]: [f64; 3]) -> [f64; 3] {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < f64::EPSILON {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn from_hsl([h, s, l]: [f64; 3]) -> [f64; 3] {
    if s == 0.0 {
        return [l * 255.0; 3];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        v * 255.0
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

fn to_linear(v: f64) -> f64 {
    let s = v / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(l: f64) -> f64 {
    let l = l.clamp(0.0, 1.0);
    255.0
        * if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        }
}

/// Apply colour adjustments, each a fraction of one (`lumMod` 0.75 is 75%).
///
/// DrawingML `tint` mixes towards white and `shade` towards black by the
/// fraction of the original that is kept, and the mixing is done in linear
/// light, not on the stored sRGB values: that is what reproduces the colours
/// PowerPoint itself shows (accent 4472C4 at shade 50% is 2F528F, its default
/// outline). WordprocessingML `themeTint` and `themeShade` are a different
/// operation under a similar name: they scale the HSL lightness, which
/// reproduces the value Word stores beside the reference (4472C4 at
/// themeShade BF is 2F5496); they are named `wordTint` and `wordShade` here.
/// Adjustments this function does not know are returned, so the caller can
/// lower its confidence.
pub fn adjust(hex: &str, transforms: &[(String, f64)]) -> Option<(String, Vec<String>)> {
    let mut rgb = parse_hex(hex)?;
    let mut unknown = Vec::new();
    for (name, amount) in transforms {
        match name.as_str() {
            "lumMod" => {
                let mut hsl = to_hsl(rgb);
                hsl[2] = (hsl[2] * amount).clamp(0.0, 1.0);
                rgb = from_hsl(hsl);
            },
            "lumOff" => {
                let mut hsl = to_hsl(rgb);
                hsl[2] = (hsl[2] + amount).clamp(0.0, 1.0);
                rgb = from_hsl(hsl);
            },
            "satMod" => {
                let mut hsl = to_hsl(rgb);
                hsl[1] = (hsl[1] * amount).clamp(0.0, 1.0);
                rgb = from_hsl(hsl);
            },
            "tint" => rgb = rgb.map(|v| from_linear(to_linear(v) * amount + (1.0 - amount))),
            "shade" => rgb = rgb.map(|v| from_linear(to_linear(v) * amount)),
            "wordTint" => {
                let mut hsl = to_hsl(rgb);
                hsl[2] = (hsl[2] * amount + (1.0 - amount)).clamp(0.0, 1.0);
                rgb = from_hsl(hsl);
            },
            "wordShade" => {
                let mut hsl = to_hsl(rgb);
                hsl[2] = (hsl[2] * amount).clamp(0.0, 1.0);
                rgb = from_hsl(hsl);
            },
            other => unknown.push(other.to_string()),
        }
    }
    Some((to_hex(rgb), unknown))
}

/// SpreadsheetML `tint`, from -1 (black) to 1 (white), on the lightness of
/// the colour.
pub fn spreadsheet_tint(hex: &str, tint: f64) -> Option<String> {
    let mut hsl = to_hsl(parse_hex(hex)?);
    hsl[2] = if tint < 0.0 {
        hsl[2] * (1.0 + tint)
    } else {
        hsl[2] * (1.0 - tint) + tint
    };
    Some(to_hex(from_hsl(hsl)))
}

// ── Theme ──────────────────────────────────────────────────────────────────

/// Read a theme part.
pub fn theme(package: &Package, part: &str) -> Theme {
    let mut out = Theme {
        part: Some(part.to_string()),
        ..Theme::default()
    };
    let Ok(doc) = package.xml(part) else {
        return out;
    };
    let Some(elements) = doc.child(doc.root(), ns::A, "themeElements") else {
        return out;
    };
    if let Some(scheme) = doc.child(elements, ns::A, "clrScheme") {
        for slot in doc.children(scheme) {
            let hex = doc.children(slot).next().and_then(|c| match doc.local(c) {
                "srgbClr" => doc.attr(c, "", "val"),
                // `lastClr` is optional. Without it, the two system colours
                // a theme uses have one meaning on a default desktop.
                "sysClr" => {
                    doc.attr(c, "", "lastClr")
                        .or_else(|| match doc.attr(c, "", "val").as_deref() {
                            Some("windowText") => Some("000000".to_string()),
                            Some("window") => Some("FFFFFF".to_string()),
                            _ => None,
                        })
                },
                _ => None,
            });
            if let Some(hex) = hex.filter(|h| h.len() == 6) {
                out.colors
                    .insert(doc.local(slot).to_string(), hex.to_uppercase());
            }
        }
    }
    let face = |which: &str| {
        doc.path(elements, ns::A, &["fontScheme", which, "latin"])
            .and_then(|l| doc.attr(l, "", "typeface"))
            .filter(|t| !t.is_empty())
    };
    out.major_font = face("majorFont");
    out.minor_font = face("minorFont");
    out
}

fn theme_of(package: &Package, source: &str) -> Theme {
    package
        .rels(source)
        .iter()
        .find(|r| r.kind() == "theme")
        .map(|r| theme(package, &Package::resolve(source, &r.target)))
        .unwrap_or_default()
}

/// The theme slot a WordprocessingML or DrawingML colour name means, through
/// a colour map (`tx1` → `dk1`) when one is given.
fn slot_for(name: &str, map: &HashMap<String, String>) -> String {
    let mapped = match name {
        "dark1" | "text1" => "tx1",
        "light1" | "background1" => "bg1",
        "dark2" | "text2" => "tx2",
        "light2" | "background2" => "bg2",
        "hyperlink" => "hlink",
        "followedHyperlink" => "folHlink",
        other => other,
    };
    if let Some(slot) = map.get(mapped) {
        return slot.clone();
    }
    match mapped {
        "tx1" => "dk1",
        "bg1" => "lt1",
        "tx2" => "dk2",
        "bg2" => "lt2",
        other => other,
    }
    .to_string()
}

// ── Collecting statements ──────────────────────────────────────────────────

/// A property some level states in a form that is not resolved here.
#[derive(Debug, Clone)]
struct Unresolved {
    name: &'static str,
    at: String,
    why: String,
    /// Position of the stating level in the chain, nearest first.
    level: usize,
}

/// A level of the chain: where it is and what it states.
struct Level {
    name: String,
    style: Option<String>,
    stated: Vec<(&'static str, Option<&'static str>, Stated)>,
}

struct Collector<'a> {
    part: &'a str,
    doc: &'a XmlDoc,
    theme: &'a Theme,
    color_map: &'a HashMap<String, String>,
    level: String,
    style: Option<String>,
    out: Vec<(&'static str, Option<&'static str>, Stated)>,
    /// Properties stated in a form that is not resolved.
    unknown: Vec<Unresolved>,
}

impl<'a> Collector<'a> {
    fn new(
        part: &'a str,
        doc: &'a XmlDoc,
        theme: &'a Theme,
        color_map: &'a HashMap<String, String>,
        level: &str,
        style: Option<&str>,
    ) -> Self {
        Collector {
            part,
            doc,
            theme,
            color_map,
            level: level.to_string(),
            style: style.map(str::to_string),
            out: Vec::new(),
            unknown: Vec::new(),
        }
    }

    fn push(
        &mut self,
        name: &'static str,
        unit: Option<&'static str>,
        at: ElemId,
        value: Value,
        raw: String,
        theme: Option<ThemeRef>,
    ) {
        self.out.push((
            name,
            unit,
            Stated {
                level: self.level.clone(),
                style: self.style.clone(),
                part: self.part.to_string(),
                locator: self.doc.locator(at),
                value,
                raw,
                theme,
            },
        ));
    }

    fn finish(self) -> (Level, Vec<Unresolved>) {
        (
            Level {
                name: self.level,
                style: self.style,
                stated: self.out,
            },
            self.unknown,
        )
    }

    fn theme_color(
        &mut self,
        name: &'static str,
        at: ElemId,
        scheme: &str,
        transforms: Vec<(String, f64)>,
        raw: String,
    ) {
        let slot = slot_for(scheme, self.color_map);
        let reference = ThemeRef {
            name: scheme.to_string(),
            slot: slot.clone(),
            transforms: transforms.clone(),
        };
        match self
            .theme
            .colors
            .get(&slot)
            .and_then(|base| adjust(base, &transforms))
        {
            Some((hex, unknown)) if unknown.is_empty() => {
                self.push(name, Some("hex"), at, json!(hex), raw, Some(reference));
            },
            Some((_, unknown)) => self.unknown.push(Unresolved {
                name,
                at: self.doc.locator(at),
                why: format!(
                    "theme colour {scheme} with {}, which is not applied here",
                    unknown.join(", ")
                ),
                level: 0,
            }),
            None => self.unknown.push(Unresolved {
                name,
                at: self.doc.locator(at),
                why: format!("theme colour {scheme}, and the theme has no colour in slot {slot}"),
                level: 0,
            }),
        }
    }

    // WordprocessingML ----------------------------------------------------

    fn w_val(&self, parent: ElemId, local: &str) -> Option<(ElemId, String)> {
        let e = self.doc.child(parent, ns::W, local)?;
        Some((e, self.doc.attr(e, ns::W, "val")?))
    }

    fn w_toggle(&mut self, name: &'static str, rpr: ElemId, local: &str) {
        if let Some(e) = self.doc.child(rpr, ns::W, local) {
            let raw = self.doc.attr(e, ns::W, "val").unwrap_or_default();
            let on = !matches!(raw.as_str(), "0" | "false" | "off");
            self.push(name, None, e, json!(on), self.doc.outer(e).to_string(), None);
        }
    }

    fn w_run(&mut self, rpr: ElemId) {
        let doc = self.doc;
        if let Some(fonts) = doc.child(rpr, ns::W, "rFonts") {
            if let Some(face) = doc.attr(fonts, ns::W, "ascii") {
                self.push(
                    "font.family",
                    None,
                    fonts,
                    json!(face),
                    doc.outer(fonts).to_string(),
                    None,
                );
            } else if let Some(name) = doc.attr(fonts, ns::W, "asciiTheme") {
                let major = name.starts_with("major");
                let face = if major {
                    &self.theme.major_font
                } else {
                    &self.theme.minor_font
                };
                let reference = ThemeRef {
                    name: name.clone(),
                    slot: if major { "majorFont" } else { "minorFont" }.to_string(),
                    transforms: Vec::new(),
                };
                match face.clone() {
                    Some(face) => self.push(
                        "font.family",
                        None,
                        fonts,
                        json!(face),
                        doc.outer(fonts).to_string(),
                        Some(reference),
                    ),
                    None => self.unknown.push(Unresolved {
                        name: "font.family",
                        at: doc.locator(fonts),
                        why: format!("theme font {name}, and the theme names none"),
                        level: 0,
                    }),
                }
            }
        }
        if let Some((e, v)) = self.w_val(rpr, "sz") {
            if let Ok(half) = v.parse::<f64>() {
                self.push(
                    "font.sizePt",
                    Some("pt"),
                    e,
                    json!(half / 2.0),
                    doc.outer(e).to_string(),
                    None,
                );
            }
        }
        self.w_toggle("font.bold", rpr, "b");
        self.w_toggle("font.italic", rpr, "i");
        if let Some(c) = doc.child(rpr, ns::W, "color") {
            let raw = doc.outer(c).to_string();
            let val = doc.attr(c, ns::W, "val").unwrap_or_default();
            if let Some(scheme) = doc.attr(c, ns::W, "themeColor") {
                let byte = |a: &str| {
                    doc.attr(c, ns::W, a)
                        .and_then(|v| u8::from_str_radix(&v, 16).ok())
                };
                let mut transforms = Vec::new();
                if let Some(t) = byte("themeTint") {
                    transforms.push(("wordTint".to_string(), f64::from(t) / 255.0));
                }
                if let Some(s) = byte("themeShade") {
                    transforms.push(("wordShade".to_string(), f64::from(s) / 255.0));
                }
                if parse_hex(&val).is_some() {
                    // The application that saved the file wrote the colour it
                    // arrived at beside the reference. That is the value; the
                    // reference is kept so a fix can follow the theme.
                    let slot = slot_for(&scheme, self.color_map);
                    self.push(
                        "font.color",
                        Some("hex"),
                        c,
                        json!(val.to_uppercase()),
                        raw,
                        Some(ThemeRef {
                            name: scheme,
                            slot,
                            transforms,
                        }),
                    );
                } else {
                    self.theme_color("font.color", c, &scheme, transforms, raw);
                }
            } else if parse_hex(&val).is_some() {
                self.push("font.color", Some("hex"), c, json!(val.to_uppercase()), raw, None);
            } else if val == "auto" {
                // Automatic: black or white, chosen by the application against the background.
                self.push("font.color", None, c, json!("auto"), raw, None);
            }
        }
        if let Some((e, v)) = self.w_val(rpr, "highlight") {
            self.push("text.highlight", None, e, json!(v), doc.outer(e).to_string(), None);
        }
        if let Some(shd) = doc.child(rpr, ns::W, "shd") {
            self.w_shading("text.shading", shd);
        }
        if let Some((e, v)) = self.w_val(rpr, "lang") {
            self.push("language", None, e, json!(v), doc.outer(e).to_string(), None);
        }
    }

    fn w_shading(&mut self, name: &'static str, shd: ElemId) {
        let doc = self.doc;
        let fill = doc.attr(shd, ns::W, "fill").unwrap_or_default();
        let pattern = doc.attr(shd, ns::W, "val").unwrap_or_default();
        if pattern != "clear" && !pattern.is_empty() && pattern != "nil" {
            self.unknown.push(Unresolved {
                name,
                at: doc.locator(shd),
                why: format!("shading pattern {pattern}, a mix of two colours"),
                level: 0,
            });
        } else if parse_hex(&fill).is_some() {
            self.push(
                name,
                Some("hex"),
                shd,
                json!(fill.to_uppercase()),
                doc.outer(shd).to_string(),
                None,
            );
        }
    }

    fn w_paragraph(&mut self, ppr: ElemId) {
        let doc = self.doc;
        if let Some((e, v)) = self.w_val(ppr, "jc") {
            self.push("paragraph.alignment", None, e, json!(v), doc.outer(e).to_string(), None);
        }
        if let Some(sp) = doc.child(ppr, ns::W, "spacing") {
            let twips = |a: &str| doc.attr(sp, ns::W, a).and_then(|v| v.parse::<f64>().ok());
            let raw = doc.outer(sp).to_string();
            if let Some(v) = twips("before") {
                self.push(
                    "paragraph.spacingBeforePt",
                    Some("pt"),
                    sp,
                    json!(v / 20.0),
                    raw.clone(),
                    None,
                );
            }
            if let Some(v) = twips("after") {
                self.push(
                    "paragraph.spacingAfterPt",
                    Some("pt"),
                    sp,
                    json!(v / 20.0),
                    raw.clone(),
                    None,
                );
            }
            if let Some(v) = twips("line") {
                let rule = doc
                    .attr(sp, ns::W, "lineRule")
                    .unwrap_or_else(|| "auto".to_string());
                // `auto` counts 240ths of a line; the other rules count twentieths of a point.
                let value = if rule == "auto" {
                    json!({"multiple": v / 240.0})
                } else {
                    json!({"pt": v / 20.0, "rule": rule})
                };
                self.push("paragraph.lineSpacing", None, sp, value, raw, None);
            }
        }
        if let Some((e, v)) = self.w_val(ppr, "outlineLvl") {
            if let Ok(level) = v.parse::<u8>() {
                self.push(
                    "paragraph.outlineLevel",
                    None,
                    e,
                    json!(level + 1),
                    doc.outer(e).to_string(),
                    None,
                );
            }
        }
        if let Some(num) = doc.child(ppr, ns::W, "numPr") {
            let val = |l: &str| self.w_val(num, l).map(|(_, v)| v);
            self.push(
                "paragraph.numbering",
                None,
                num,
                json!({"numId": val("numId"), "level": val("ilvl")}),
                doc.outer(num).to_string(),
                None,
            );
        }
        if let Some(shd) = doc.child(ppr, ns::W, "shd") {
            self.w_shading("paragraph.shading", shd);
        }
    }

    // DrawingML -----------------------------------------------------------

    /// The colour a fill or line element states: its first child decides.
    fn a_color(&mut self, name: &'static str, holder: ElemId) {
        let doc = self.doc;
        let Some(c) = doc.children(holder).next() else {
            return;
        };
        let raw = doc.outer(holder).to_string();
        let mut transforms = Vec::new();
        for t in doc.children(c) {
            if let Some(v) = doc.attr(t, "", "val").and_then(|v| v.parse::<f64>().ok()) {
                transforms.push((doc.local(t).to_string(), v / 100_000.0));
            }
        }
        // Opacity does not change which colour it is; it is reported apart.
        let alpha = transforms
            .iter()
            .find(|(n, _)| n == "alpha")
            .map(|(_, v)| *v);
        transforms.retain(|(n, _)| n != "alpha");
        if alpha.is_some_and(|a| a < 1.0) {
            self.unknown.push(Unresolved {
                name,
                at: doc.locator(c),
                why: "a colour that is partly transparent, so what is behind it shows through"
                    .to_string(),
                level: 0,
            });
            return;
        }
        match doc.local(c) {
            "srgbClr" => {
                let val = doc.attr(c, "", "val").unwrap_or_default();
                match adjust(&val, &transforms) {
                    Some((hex, unknown)) if unknown.is_empty() => {
                        self.push(name, Some("hex"), c, json!(hex), raw, None)
                    },
                    _ => self.unknown.push(Unresolved {
                        name,
                        at: doc.locator(c),
                        why: "a colour with adjustments that are not applied here".to_string(),
                        level: 0,
                    }),
                }
            },
            "schemeClr" => {
                let scheme = doc.attr(c, "", "val").unwrap_or_default();
                self.theme_color(name, c, &scheme, transforms, raw);
            },
            "sysClr" => {
                if let Some(hex) = doc
                    .attr(c, "", "lastClr")
                    .filter(|h| parse_hex(h).is_some())
                {
                    self.push(name, Some("hex"), c, json!(hex.to_uppercase()), raw, None);
                }
            },
            other => self.unknown.push(Unresolved {
                name,
                at: doc.locator(c),
                why: format!("a colour given as {other}"),
                level: 0,
            }),
        }
    }

    fn a_run(&mut self, rpr: ElemId) {
        let doc = self.doc;
        let raw = || {
            // The start tag only: a run's properties can hold a whole fill.
            let outer = doc.outer(rpr);
            outer[..outer.find('>').map_or(outer.len(), |i| i + 1)].to_string()
        };
        if let Some(sz) = doc.attr(rpr, "", "sz").and_then(|v| v.parse::<f64>().ok()) {
            self.push("font.sizePt", Some("pt"), rpr, json!(sz / 100.0), raw(), None);
        }
        for (name, attr) in [("font.bold", "b"), ("font.italic", "i")] {
            if let Some(v) = doc.attr(rpr, "", attr) {
                self.push(name, None, rpr, json!(v == "1" || v == "true"), raw(), None);
            }
        }
        if let Some(lang) = doc.attr(rpr, "", "lang") {
            self.push("language", None, rpr, json!(lang), raw(), None);
        }
        if let Some(latin) = doc.child(rpr, ns::A, "latin") {
            let face = doc.attr(latin, "", "typeface").unwrap_or_default();
            let themed = match face.as_str() {
                "+mj-lt" => Some(("majorFont", self.theme.major_font.clone())),
                "+mn-lt" => Some(("minorFont", self.theme.minor_font.clone())),
                _ => None,
            };
            match themed {
                Some((slot, Some(resolved))) => self.push(
                    "font.family",
                    None,
                    latin,
                    json!(resolved),
                    doc.outer(latin).to_string(),
                    Some(ThemeRef {
                        name: face,
                        slot: slot.to_string(),
                        transforms: Vec::new(),
                    }),
                ),
                Some((_, None)) => self.unknown.push(Unresolved {
                    name: "font.family",
                    at: doc.locator(latin),
                    why: format!("theme font {face}, and the theme names none"),
                    level: 0,
                }),
                None if !face.is_empty() => self.push(
                    "font.family",
                    None,
                    latin,
                    json!(face),
                    doc.outer(latin).to_string(),
                    None,
                ),
                None => {},
            }
        }
        if let Some(fill) = doc.child(rpr, ns::A, "solidFill") {
            self.a_color("font.color", fill);
        } else if let Some(other) = ["gradFill", "pattFill", "blipFill", "noFill"]
            .iter()
            .find_map(|l| doc.child(rpr, ns::A, l))
        {
            self.unknown.push(Unresolved {
                name: "font.color",
                at: doc.locator(other),
                why: format!("text filled with {}", doc.local(other)),
                level: 0,
            });
        }
    }

    fn a_paragraph(&mut self, ppr: ElemId) {
        let doc = self.doc;
        let outer = doc.outer(ppr);
        let raw = outer[..outer.find('>').map_or(outer.len(), |i| i + 1)].to_string();
        if let Some(algn) = doc.attr(ppr, "", "algn") {
            self.push("paragraph.alignment", None, ppr, json!(algn), raw.clone(), None);
        }
        for (name, local) in [
            ("paragraph.spacingBeforePt", "spcBef"),
            ("paragraph.spacingAfterPt", "spcAft"),
            ("paragraph.lineSpacing", "lnSpc"),
        ] {
            let Some(e) = doc.child(ppr, ns::A, local) else {
                continue;
            };
            let num = |l: &str| {
                doc.child(e, ns::A, l)
                    .and_then(|c| doc.attr(c, "", "val"))
                    .and_then(|v| v.parse::<f64>().ok())
            };
            if let Some(points) = num("spcPts") {
                let value = if name == "paragraph.lineSpacing" {
                    json!({"pt": points / 100.0, "rule": "exact"})
                } else {
                    json!(points / 100.0)
                };
                let unit = (name != "paragraph.lineSpacing").then_some("pt");
                self.push(name, unit, e, value, doc.outer(e).to_string(), None);
            } else if let Some(percent) = num("spcPct") {
                // A percentage of the line: it has no size in points until the text is laid out.
                self.push(
                    name,
                    None,
                    e,
                    json!({"multiple": percent / 100_000.0}),
                    doc.outer(e).to_string(),
                    None,
                );
            }
        }
        if let Some(def) = doc.child(ppr, ns::A, "defRPr") {
            self.a_run(def);
        }
    }
}

// ── Resolution ─────────────────────────────────────────────────────────────

/// Property names in the order they are reported.
const ORDER: &[&str] = &[
    "font.family",
    "font.sizePt",
    "font.bold",
    "font.italic",
    "font.color",
    "text.highlight",
    "text.shading",
    "language",
    "paragraph.alignment",
    "paragraph.spacingBeforePt",
    "paragraph.spacingAfterPt",
    "paragraph.lineSpacing",
    "paragraph.outlineLevel",
    "paragraph.numbering",
    "paragraph.shading",
    "fill.color",
    "numberFormat",
    "alignment.horizontal",
    "alignment.vertical",
    "alignment.wrapText",
    "border.left",
    "border.right",
    "border.top",
    "border.bottom",
];

fn resolve(
    levels: &[Level],
    unknown: &[Unresolved],
    expected: &[&'static str],
    direct: &[&str],
) -> Vec<Computed> {
    let mut names: Vec<&'static str> = expected.to_vec();
    for level in levels {
        for (name, ..) in &level.stated {
            if !names.contains(name) {
                names.push(name);
            }
        }
    }
    for u in unknown {
        if !names.contains(&u.name) {
            names.push(u.name);
        }
    }
    names.sort_by_key(|n| ORDER.iter().position(|o| o == n).unwrap_or(usize::MAX));
    names
        .into_iter()
        .map(|name| {
            let mut stated = levels
                .iter()
                .enumerate()
                .flat_map(|(at, l)| {
                    l.stated
                        .iter()
                        .filter(|s| s.0 == name)
                        .map(move |s| (at, s))
                })
                .map(|(at, (_, unit, s))| (at, *unit, s.clone()));
            let first = stated.next();
            let overrides: Vec<Stated> = stated.map(|(_, _, s)| s).collect();
            let blocked = unknown
                .iter()
                .filter(|u| u.name == name)
                .map(|u| u.level)
                .min();
            match (first, blocked) {
                // A level at least as near states it in a form that is not
                // resolved: a farther, readable statement is not the value.
                (first, Some(unresolved))
                    if first.as_ref().is_none_or(|(at, ..)| unresolved <= *at) =>
                {
                    Computed {
                        name: name.to_string(),
                        state: "unknown".to_string(),
                        value: None,
                        unit: None,
                        source: None,
                        overrides: first
                            .into_iter()
                            .map(|(_, _, s)| s)
                            .chain(overrides)
                            .collect(),
                        confidence: "low",
                    }
                },
                (Some((_, unit, source)), _) => Computed {
                    name: name.to_string(),
                    state: if direct.contains(&source.level.as_str()) {
                        "explicit"
                    } else {
                        "inherited"
                    }
                    .to_string(),
                    value: Some(source.value.clone()),
                    unit,
                    source: Some(source),
                    overrides,
                    confidence: "high",
                },
                (None, _) => Computed {
                    name: name.to_string(),
                    state: "absent".to_string(),
                    value: None,
                    unit: None,
                    source: None,
                    overrides: Vec::new(),
                    confidence: "high",
                },
            }
        })
        .collect()
}

fn missing(node: &Node) -> A11yError {
    A11yError::new(
        Code::TargetNotFound,
        format!(
            "'{}' is not at {} in {} any more",
            node.id, node.source.locator, node.source.part
        ),
    )
}

// ── Word ───────────────────────────────────────────────────────────────────

struct WordStyles {
    part: String,
    doc: XmlDoc,
    by_id: HashMap<String, ElemId>,
    default_paragraph: Option<String>,
}

impl WordStyles {
    fn read(package: &Package, main: &str) -> Option<WordStyles> {
        let part = package
            .rels(main)
            .iter()
            .find(|r| r.kind() == "styles")
            .map(|r| Package::resolve(main, &r.target))?;
        let doc = package.xml(&part).ok()?;
        let mut by_id = HashMap::new();
        let mut default_paragraph = None;
        for s in doc
            .children(doc.root())
            .filter(|c| doc.is(*c, ns::W, "style"))
        {
            let Some(id) = doc.attr(s, ns::W, "styleId") else {
                continue;
            };
            let is_default = doc
                .attr(s, ns::W, "default")
                .is_some_and(|d| d == "1" || d == "true");
            if is_default && doc.attr(s, ns::W, "type").as_deref() == Some("paragraph") {
                default_paragraph = Some(id.clone());
            }
            by_id.insert(id, s);
        }
        Some(WordStyles {
            part,
            doc,
            by_id,
            default_paragraph,
        })
    }

    fn val(&self, style: ElemId, local: &str) -> Option<String> {
        self.doc
            .child(style, ns::W, local)
            .and_then(|e| self.doc.attr(e, ns::W, "val"))
    }

    /// A style and the styles it is based on, nearest first.
    fn chain(&self, id: &str) -> Vec<(String, ElemId)> {
        let mut out = Vec::new();
        let mut at = Some(id.to_string());
        while let Some(id) = at {
            let Some(&style) = self.by_id.get(&id) else {
                break;
            };
            if out.len() >= 20 || out.iter().any(|(seen, _)| *seen == id) {
                break;
            }
            at = self.val(style, "basedOn");
            out.push((id, style));
        }
        out
    }
}

fn word_trace(package: &Package, node: &Node) -> Result<StyleTrace> {
    let main = package
        .main_part()
        .ok_or_else(|| A11yError::new(Code::InvalidPackage, "the package has no main part"))?;
    let doc = package.xml(&node.source.part)?;
    let mut p = doc
        .resolve(&node.source.locator)
        .ok_or_else(|| missing(node))?;
    let mut notes = Vec::new();
    // A run, a picture or a link is traced through the paragraph that holds it.
    while !doc.is(p, ns::W, "p") {
        p = doc.parent(p).ok_or_else(|| {
            A11yError::new(
                Code::OperationUnsupported,
                format!(
                    "'{}' is not inside a paragraph, so it has no text style to trace",
                    node.id
                ),
            )
        })?;
    }
    let theme = theme_of(package, &main);
    let none = HashMap::new();
    let styles = WordStyles::read(package, &main);
    let ppr = doc.child(p, ns::W, "pPr");
    let first_run = doc.descendants(p).find(|e| {
        doc.is(*e, ns::W, "r")
            && doc
                .children(*e)
                .any(|c| doc.is(c, ns::W, "t") && !doc.text(c).trim().is_empty())
    });
    let runs = doc
        .descendants(p)
        .filter(|e| doc.is(*e, ns::W, "r") && doc.children(*e).any(|c| doc.is(c, ns::W, "t")))
        .count();
    if runs > 1 {
        notes.push(format!(
            "The paragraph has {runs} runs; run properties are those of the first run with text."
        ));
    }
    let mut levels = Vec::new();
    let mut unknown = Vec::new();
    let mut add = |c: Collector, levels: &mut Vec<Level>| {
        let (level, mut u) = c.finish();
        u.iter_mut().for_each(|x| x.level = levels.len());
        unknown.append(&mut u);
        levels.push(level);
    };

    let mut direct = Collector::new(&node.source.part, &doc, &theme, &none, "direct", None);
    let rpr = first_run.and_then(|r| doc.child(r, ns::W, "rPr"));
    if let Some(rpr) = rpr {
        direct.w_run(rpr);
    }
    if let Some(ppr) = ppr {
        direct.w_paragraph(ppr);
    }
    add(direct, &mut levels);

    let character = rpr
        .and_then(|r| doc.child(r, ns::W, "rStyle"))
        .and_then(|s| doc.attr(s, ns::W, "val"));
    let paragraph_style = ppr
        .and_then(|pp| doc.child(pp, ns::W, "pStyle"))
        .and_then(|s| doc.attr(s, ns::W, "val"));
    if let Some(styles) = &styles {
        if let Some(id) = &character {
            for (id, style) in styles.chain(id) {
                let mut c = Collector::new(
                    &styles.part,
                    &styles.doc,
                    &theme,
                    &none,
                    "characterStyle",
                    Some(&id),
                );
                if let Some(r) = styles.doc.child(style, ns::W, "rPr") {
                    c.w_run(r);
                }
                add(c, &mut levels);
            }
        }
        let used = paragraph_style
            .clone()
            .or_else(|| styles.default_paragraph.clone());
        if paragraph_style.is_none() {
            if let Some(id) = &used {
                notes.push(format!(
                    "The paragraph names no style, so the default paragraph style '{id}' applies."
                ));
            }
        }
        if let Some(id) = &used {
            let chain = styles.chain(id);
            if chain.is_empty() {
                notes.push(format!(
                    "The paragraph names the style '{id}', which the style sheet does not define."
                ));
            }
            for (id, style) in chain {
                let mut c = Collector::new(
                    &styles.part,
                    &styles.doc,
                    &theme,
                    &none,
                    "paragraphStyle",
                    Some(&id),
                );
                if let Some(r) = styles.doc.child(style, ns::W, "rPr") {
                    c.w_run(r);
                }
                if let Some(pp) = styles.doc.child(style, ns::W, "pPr") {
                    c.w_paragraph(pp);
                }
                add(c, &mut levels);
            }
        }
        let mut defaults =
            Collector::new(&styles.part, &styles.doc, &theme, &none, "documentDefaults", None);
        let root = styles.doc.root();
        if let Some(r) = styles
            .doc
            .path(root, ns::W, &["docDefaults", "rPrDefault", "rPr"])
        {
            defaults.w_run(r);
        }
        if let Some(pp) = styles
            .doc
            .path(root, ns::W, &["docDefaults", "pPrDefault", "pPr"])
        {
            defaults.w_paragraph(pp);
        }
        add(defaults, &mut levels);
    } else {
        notes.push(
            "The document has no style sheet part; only direct formatting is reported.".to_string(),
        );
    }

    let mut not_consulted = Vec::new();
    let in_table = {
        let mut at = doc.parent(p);
        let mut found = false;
        while let Some(e) = at {
            found |= doc.is(e, ns::W, "tbl");
            at = doc.parent(e);
        }
        found
    };
    if in_table {
        not_consulted.push("The table style of the table this paragraph is in, which can set fonts, colours and shading for its rows and columns.".to_string());
    }
    if ppr.is_some_and(|pp| doc.child(pp, ns::W, "numPr").is_some()) {
        not_consulted.push(
            "The numbering definition, which sets the indent and the look of the list marker."
                .to_string(),
        );
    }
    if doc.descendants(p).any(|e| {
        doc.is(e, ns::W, "ins") || doc.is(e, ns::W, "del") || doc.is(e, ns::W, "rPrChange")
    }) {
        notes.push("The paragraph holds tracked changes; the formatting reported is the current one, with insertions in place.".to_string());
    }
    let mut properties = resolve(
        &levels,
        &unknown,
        &[
            "font.family",
            "font.sizePt",
            "font.bold",
            "font.color",
            "language",
            "paragraph.alignment",
            "paragraph.outlineLevel",
        ],
        &["direct"],
    );
    if in_table {
        for c in properties.iter_mut().filter(|c| c.state != "explicit") {
            c.confidence = "medium";
        }
    }
    for u in &unknown {
        notes.push(format!("{} at {}: {}.", u.name, u.at, u.why));
    }
    Ok(StyleTrace {
        node_id: node.id.clone(),
        kind: node.kind,
        levels: levels
            .iter()
            .map(|l| match &l.style {
                Some(s) => format!("{}:{s}", l.name),
                None => l.name.clone(),
            })
            .collect(),
        properties,
        not_consulted,
        notes,
    })
}

// ── PowerPoint ─────────────────────────────────────────────────────────────

struct Placeholder {
    kind: String,
    idx: Option<String>,
}

fn placeholder_of(doc: &XmlDoc, shape: ElemId) -> Option<Placeholder> {
    let nv = doc
        .children(shape)
        .find(|c| doc.local(*c).starts_with("nv"))?;
    let ph = doc.child(doc.child(nv, ns::P, "nvPr")?, ns::P, "ph")?;
    Some(Placeholder {
        kind: doc
            .attr(ph, "", "type")
            .unwrap_or_else(|| "body".to_string()),
        idx: doc.attr(ph, "", "idx"),
    })
}

/// The placeholder of a layout or master that a slide's placeholder takes
/// after: the same index first, then the same type.
fn matching_placeholder(doc: &XmlDoc, wanted: &Placeholder) -> Option<ElemId> {
    let tree = doc.path(doc.root(), ns::P, &["cSld", "spTree"])?;
    let all: Vec<(ElemId, Placeholder)> = doc
        .descendants(tree)
        .filter(|e| doc.is(*e, ns::P, "sp"))
        .filter_map(|e| placeholder_of(doc, e).map(|p| (e, p)))
        .collect();
    let same_kind = |a: &str, b: &str| {
        let group = |k: &str| {
            match k {
                "title" | "ctrTitle" => "title",
                "body" | "subTitle" | "obj" => "body",
                other => other,
            }
            .to_string()
        };
        group(a) == group(b)
    };
    all.iter()
        .find(|(_, p)| wanted.idx.is_some() && p.idx == wanted.idx)
        .or_else(|| all.iter().find(|(_, p)| same_kind(&p.kind, &wanted.kind)))
        .map(|(e, _)| *e)
}

fn color_map(doc: &XmlDoc) -> HashMap<String, String> {
    doc.child(doc.root(), ns::P, "clrMap")
        .map(|m| {
            doc.attrs(m)
                .into_iter()
                .map(|(_, name, value)| (name.to_string(), value))
                .collect()
        })
        .unwrap_or_default()
}

fn ppt_trace(package: &Package, node: &Node) -> Result<StyleTrace> {
    let main = package
        .main_part()
        .ok_or_else(|| A11yError::new(Code::InvalidPackage, "the package has no main part"))?;
    let part = &node.source.part;
    let doc = package.xml(part)?;
    let shape = doc
        .resolve(&node.source.locator)
        .ok_or_else(|| missing(node))?;
    let rel = |source: &str, kind: &str| {
        package
            .rels(source)
            .iter()
            .find(|r| r.kind() == kind && !r.external)
            .map(|r| Package::resolve(source, &r.target))
    };
    let layout_part = rel(part, "slideLayout");
    let master_part = layout_part.as_deref().and_then(|l| rel(l, "slideMaster"));
    let layout = layout_part.as_deref().and_then(|l| package.xml(l).ok());
    let master = master_part.as_deref().and_then(|m| package.xml(m).ok());
    let presentation = package.xml(&main).ok();
    let theme = master_part
        .as_deref()
        .map(|m| theme_of(package, m))
        .unwrap_or_default();
    let map = master.as_ref().map(color_map).unwrap_or_default();
    let mut notes = Vec::new();
    let mut levels: Vec<Level> = Vec::new();
    let mut unknown = Vec::new();
    let mut add = |c: Collector, levels: &mut Vec<Level>| {
        let (level, mut u) = c.finish();
        u.iter_mut().for_each(|x| x.level = levels.len());
        unknown.append(&mut u);
        levels.push(level);
    };

    let body = doc.child(shape, ns::P, "txBody");
    let paragraph = body.and_then(|b| {
        doc.children(b)
            .filter(|c| doc.is(*c, ns::A, "p"))
            .find(|p| {
                doc.descendants(*p)
                    .any(|e| doc.is(e, ns::A, "t") && !doc.text(e).trim().is_empty())
            })
    });
    let ppr = paragraph.and_then(|p| doc.child(p, ns::A, "pPr"));
    let level_index = ppr
        .and_then(|pp| doc.attr(pp, "", "lvl"))
        .and_then(|l| l.parse::<u8>().ok())
        .unwrap_or(0);
    let list_level = format!("lvl{}pPr", level_index + 1);
    let run = paragraph.and_then(|p| doc.descendants(p).find(|e| doc.is(*e, ns::A, "r")));
    let placeholder = placeholder_of(&doc, shape);

    let mut direct = Collector::new(part, &doc, &theme, &map, "direct", None);
    if let Some(rpr) = run.and_then(|r| doc.child(r, ns::A, "rPr")) {
        direct.a_run(rpr);
    }
    if let Some(sp_pr) = doc.child(shape, ns::P, "spPr") {
        if let Some(fill) = doc.child(sp_pr, ns::A, "solidFill") {
            direct.a_color("fill.color", fill);
        } else if let Some(other) = ["gradFill", "pattFill", "blipFill", "grpFill"]
            .iter()
            .find_map(|l| doc.child(sp_pr, ns::A, l))
        {
            direct.unknown.push(Unresolved {
                name: "fill.color",
                at: doc.locator(other),
                why: format!("a shape filled with {}", doc.local(other)),
                level: 0,
            });
        } else if let Some(none) = doc.child(sp_pr, ns::A, "noFill") {
            direct.push("fill.color", None, none, json!("none"), doc.outer(none).to_string(), None);
        }
    }
    add(direct, &mut levels);
    if paragraph.is_none() {
        notes.push("The shape has no text, so only its own fill is reported.".to_string());
    }
    if let Some(pp) = ppr {
        let mut c = Collector::new(part, &doc, &theme, &map, "paragraph", None);
        c.a_paragraph(pp);
        add(c, &mut levels);
    }
    let list_style =
        |d: &XmlDoc, holder: Option<ElemId>| holder.and_then(|h| d.child(h, ns::A, &list_level));
    if let Some(lvl) = list_style(&doc, body.and_then(|b| doc.child(b, ns::A, "lstStyle"))) {
        let mut c = Collector::new(part, &doc, &theme, &map, "shapeListStyle", None);
        c.a_paragraph(lvl);
        add(c, &mut levels);
    }
    if let Some(wanted) = &placeholder {
        for (name, source_part, source) in [
            ("layoutPlaceholder", &layout_part, &layout),
            ("masterPlaceholder", &master_part, &master),
        ] {
            let (Some(source_part), Some(source)) = (source_part, source) else {
                continue;
            };
            let Some(sp) = matching_placeholder(source, wanted) else {
                continue;
            };
            let mut c = Collector::new(source_part, source, &theme, &map, name, Some(&wanted.kind));
            if let Some(lvl) = list_style(
                source,
                source
                    .child(sp, ns::P, "txBody")
                    .and_then(|b| source.child(b, ns::A, "lstStyle")),
            ) {
                c.a_paragraph(lvl);
            }
            if let Some(fill) = source
                .child(sp, ns::P, "spPr")
                .and_then(|p| source.child(p, ns::A, "solidFill"))
            {
                c.a_color("fill.color", fill);
            }
            add(c, &mut levels);
        }
    }
    if let (Some(master_part), Some(master)) = (&master_part, &master) {
        let which = match placeholder.as_ref().map(|p| p.kind.as_str()) {
            Some("title" | "ctrTitle") => "titleStyle",
            Some(_) => "bodyStyle",
            None => "otherStyle",
        };
        if let Some(lvl) = master
            .path(master.root(), ns::P, &["txStyles", which])
            .and_then(|s| master.child(s, ns::A, &list_level))
        {
            let mut c =
                Collector::new(master_part, master, &theme, &map, "masterTextStyles", Some(which));
            c.a_paragraph(lvl);
            add(c, &mut levels);
        }
    }
    if let Some(pres) = &presentation {
        if let Some(lvl) = pres
            .child(pres.root(), ns::P, "defaultTextStyle")
            .and_then(|s| pres.child(s, ns::A, &list_level))
        {
            let mut c = Collector::new(&main, pres, &theme, &map, "presentationDefaults", None);
            c.a_paragraph(lvl);
            add(c, &mut levels);
        }
    }
    if placeholder.is_none() && paragraph.is_some() {
        notes.push("For a text box that is not a placeholder, the master's 'otherStyle' is read before the presentation defaults. The file format does not settle which of the two an application prefers, so a value that comes from either is reported with medium confidence.".to_string());
    }
    if layout.is_none() || master.is_none() {
        notes.push("The slide's layout or master could not be read, so values they give are missing from this trace.".to_string());
    }
    let mut properties = resolve(
        &levels,
        &unknown,
        if paragraph.is_some() {
            &[
                "font.family",
                "font.sizePt",
                "font.bold",
                "font.color",
                "language",
                "paragraph.alignment",
                "fill.color",
            ]
        } else {
            &["fill.color"]
        },
        &["direct", "paragraph"],
    );
    for c in &mut properties {
        let far = c.source.as_ref().is_some_and(|s| {
            matches!(s.level.as_str(), "masterTextStyles" | "presentationDefaults")
        });
        if placeholder.is_none() && far {
            c.confidence = "medium";
        }
    }
    let mut not_consulted = Vec::new();
    if doc.child(shape, ns::P, "style").is_some() {
        not_consulted.push("The shape's theme style reference (p:style), which can give a fill, a line and a font colour from the theme.".to_string());
        for c in properties.iter_mut().filter(|c| {
            matches!(c.name.as_str(), "fill.color" | "font.color") && c.state != "explicit"
        }) {
            c.confidence = "low";
        }
    }
    if body
        .and_then(|b| doc.child(b, ns::A, "bodyPr"))
        .is_some_and(|bp| doc.child(bp, ns::A, "normAutofit").is_some())
    {
        notes.push("The text is set to shrink on overflow, so the size shown on the slide may be smaller than font.sizePt.".to_string());
        for c in properties.iter_mut().filter(|c| c.name == "font.sizePt") {
            c.confidence = "medium";
        }
    }
    for u in &unknown {
        notes.push(format!("{} at {}: {}.", u.name, u.at, u.why));
    }
    Ok(StyleTrace {
        node_id: node.id.clone(),
        kind: node.kind,
        levels: levels
            .iter()
            .map(|l| match &l.style {
                Some(s) => format!("{}:{s}", l.name),
                None => l.name.clone(),
            })
            .collect(),
        properties,
        not_consulted,
        notes,
    })
}

// ── Excel ──────────────────────────────────────────────────────────────────

const BUILTIN_FORMATS: &[(u32, &str)] = &[
    (0, "General"),
    (1, "0"),
    (2, "0.00"),
    (3, "#,##0"),
    (4, "#,##0.00"),
    (9, "0%"),
    (10, "0.00%"),
    (11, "0.00E+00"),
    (12, "# ?/?"),
    (13, "# ??/??"),
    (14, "mm-dd-yy"),
    (15, "d-mmm-yy"),
    (16, "d-mmm"),
    (17, "mmm-yy"),
    (18, "h:mm AM/PM"),
    (19, "h:mm:ss AM/PM"),
    (20, "h:mm"),
    (21, "h:mm:ss"),
    (22, "m/d/yy h:mm"),
    (37, "#,##0 ;(#,##0)"),
    (38, "#,##0 ;[Red](#,##0)"),
    (39, "#,##0.00;(#,##0.00)"),
    (40, "#,##0.00;[Red](#,##0.00)"),
    (45, "mm:ss"),
    (46, "[h]:mm:ss"),
    (47, "mmss.0"),
    (48, "##0.0E+0"),
    (49, "@"),
];

const SHEET_THEME_ORDER: &[&str] = &[
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

fn sheet_color(c: &mut Collector, name: &'static str, e: ElemId) {
    let doc = c.doc;
    let raw = doc.outer(e).to_string();
    if let Some(rgb) = doc.attr(e, "", "rgb") {
        let hex = if rgb.len() == 8 {
            rgb[2..].to_uppercase()
        } else {
            rgb.to_uppercase()
        };
        if parse_hex(&hex).is_some() {
            c.push(name, Some("hex"), e, json!(hex), raw, None);
        }
    } else if let Some(index) = doc
        .attr(e, "", "theme")
        .and_then(|t| t.parse::<usize>().ok())
    {
        let tint = doc
            .attr(e, "", "tint")
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or(0.0);
        let slot = SHEET_THEME_ORDER.get(index).copied().unwrap_or("");
        let resolved = c.theme.colors.get(slot).and_then(|base| {
            if tint == 0.0 {
                Some(base.clone())
            } else {
                spreadsheet_tint(base, tint)
            }
        });
        let reference = ThemeRef {
            name: format!("theme {index}"),
            slot: slot.to_string(),
            transforms: if tint == 0.0 {
                Vec::new()
            } else {
                vec![("sheetTint".to_string(), tint)]
            },
        };
        match resolved {
            Some(hex) => c.push(name, Some("hex"), e, json!(hex), raw, Some(reference)),
            None => c.unknown.push(Unresolved {
                name,
                at: doc.locator(e),
                why: format!("theme colour {index}, and the theme has none in that slot"),
                level: 0,
            }),
        }
    } else if doc.attr(e, "", "indexed").is_some() {
        c.unknown.push(Unresolved {
            name,
            at: doc.locator(e),
            why: "a colour from the legacy indexed palette".to_string(),
            level: 0,
        });
    } else if doc.attr(e, "", "auto").is_some() {
        c.push(name, None, e, json!("auto"), raw, None);
    }
}

fn sheet_xf(c: &mut Collector, styles: &XmlDoc, xf: ElemId, formats: &HashMap<u32, String>) {
    let root = styles.root();
    let nth = |list: &str, item: &str, attr: &str| {
        let index = styles
            .attr(xf, "", attr)
            .and_then(|v| v.parse::<usize>().ok())?;
        styles
            .child(root, ns::S, list)?
            .let_children(styles, item)
            .nth(index)
    };
    if let Some(font) = nth("fonts", "font", "fontId") {
        let val = |l: &str| {
            styles
                .child(font, ns::S, l)
                .map(|e| (e, styles.attr(e, "", "val")))
        };
        if let Some((e, Some(v))) = val("name") {
            c.push("font.family", None, e, json!(v), styles.outer(e).to_string(), None);
        }
        if let Some((e, Some(v))) = val("sz") {
            if let Ok(pt) = v.parse::<f64>() {
                c.push("font.sizePt", Some("pt"), e, json!(pt), styles.outer(e).to_string(), None);
            }
        }
        for (name, local) in [("font.bold", "b"), ("font.italic", "i")] {
            let on = val(local).is_some_and(|(_, v)| !matches!(v.as_deref(), Some("0" | "false")));
            c.push(
                name,
                None,
                font,
                json!(on),
                format!("<{local}/> {}", if on { "present" } else { "absent" }),
                None,
            );
        }
        if let Some(color) = styles.child(font, ns::S, "color") {
            sheet_color(c, "font.color", color);
        }
    }
    if let Some(fill) = nth("fills", "fill", "fillId") {
        if let Some(pattern) = styles.child(fill, ns::S, "patternFill") {
            match styles.attr(pattern, "", "patternType").as_deref() {
                Some("solid") => {
                    if let Some(fg) = styles.child(pattern, ns::S, "fgColor") {
                        sheet_color(c, "fill.color", fg);
                    }
                },
                None | Some("none") => c.push(
                    "fill.color",
                    None,
                    pattern,
                    json!("none"),
                    styles.outer(pattern).to_string(),
                    None,
                ),
                Some(other) => c.unknown.push(Unresolved {
                    name: "fill.color",
                    at: styles.locator(pattern),
                    why: format!("the fill pattern {other}, a mix of two colours"),
                    level: 0,
                }),
            }
        } else if let Some(gradient) = styles.child(fill, ns::S, "gradientFill") {
            c.unknown.push(Unresolved {
                name: "fill.color",
                at: styles.locator(gradient),
                why: "a gradient fill".to_string(),
                level: 0,
            });
        }
    }
    if let Some(border) = nth("borders", "border", "borderId") {
        for (name, side) in [
            ("border.left", "left"),
            ("border.right", "right"),
            ("border.top", "top"),
            ("border.bottom", "bottom"),
        ] {
            if let Some(e) = styles.child(border, ns::S, side) {
                let style = styles
                    .attr(e, "", "style")
                    .unwrap_or_else(|| "none".to_string());
                c.push(name, None, e, json!(style), styles.outer(e).to_string(), None);
            }
        }
    }
    let format_id = styles
        .attr(xf, "", "numFmtId")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let code = formats.get(&format_id).cloned().or_else(|| {
        BUILTIN_FORMATS
            .iter()
            .find(|(id, _)| *id == format_id)
            .map(|(_, c)| (*c).to_string())
    });
    match code {
        Some(code) => {
            c.push("numberFormat", None, xf, json!(code), format!("numFmtId=\"{format_id}\""), None)
        },
        None => c.unknown.push(Unresolved {
            name: "numberFormat",
            at: styles.locator(xf),
            why: format!("the built-in format {format_id}, which depends on the system's region"),
            level: 0,
        }),
    }
    if let Some(alignment) = styles.child(xf, ns::S, "alignment") {
        for (name, attr) in [
            ("alignment.horizontal", "horizontal"),
            ("alignment.vertical", "vertical"),
            ("alignment.wrapText", "wrapText"),
        ] {
            if let Some(v) = styles.attr(alignment, "", attr) {
                let value = if attr == "wrapText" {
                    json!(v == "1" || v == "true")
                } else {
                    json!(v)
                };
                c.push(name, None, alignment, value, styles.outer(alignment).to_string(), None);
            }
        }
    }
}

trait Children {
    fn let_children<'d>(
        self,
        doc: &'d XmlDoc,
        local: &'d str,
    ) -> Box<dyn Iterator<Item = ElemId> + 'd>;
}
impl Children for ElemId {
    fn let_children<'d>(
        self,
        doc: &'d XmlDoc,
        local: &'d str,
    ) -> Box<dyn Iterator<Item = ElemId> + 'd> {
        Box::new(doc.children(self).filter(move |c| doc.is(*c, ns::S, local)))
    }
}

fn sheet_trace(package: &Package, node: &Node) -> Result<StyleTrace> {
    let main = package
        .main_part()
        .ok_or_else(|| A11yError::new(Code::InvalidPackage, "the package has no main part"))?;
    let doc = package.xml(&node.source.part)?;
    let cell = doc
        .resolve(&node.source.locator)
        .filter(|c| doc.is(*c, ns::S, "c"))
        .ok_or_else(|| {
            A11yError::new(
                Code::OperationUnsupported,
                format!("'{}' is not a cell, so it has no cell format to trace", node.id),
            )
        })?;
    let styles_part = package
        .rels(&main)
        .iter()
        .find(|r| r.kind() == "styles")
        .map(|r| Package::resolve(&main, &r.target))
        .ok_or_else(|| {
            A11yError::new(Code::OperationUnsupported, "the workbook has no styles part")
        })?;
    let styles = package.xml(&styles_part)?;
    let theme = theme_of(package, &main);
    let none = HashMap::new();
    let root = styles.root();
    let formats: HashMap<u32, String> = styles
        .child(root, ns::S, "numFmts")
        .map(|list| {
            styles
                .children(list)
                .filter_map(|f| {
                    Some((
                        styles.attr(f, "", "numFmtId")?.parse().ok()?,
                        styles.attr(f, "", "formatCode")?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let index = doc
        .attr(cell, "", "s")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let xf = styles
        .child(root, ns::S, "cellXfs")
        .and_then(|l| l.let_children(&styles, "xf").nth(index))
        .ok_or_else(|| {
            A11yError::new(
                Code::InvalidPackage,
                format!("the cell names format {index}, which the workbook does not define"),
            )
        })?;
    let mut levels = Vec::new();
    let mut unknown = Vec::new();
    let mut c = Collector::new(
        &styles_part,
        &styles,
        &theme,
        &none,
        "cellFormat",
        Some(&index.to_string()),
    );
    sheet_xf(&mut c, &styles, xf, &formats);
    let (level, mut u) = c.finish();
    unknown.append(&mut u);
    levels.push(level);

    let style_index = styles
        .attr(xf, "", "xfId")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let named = styles.child(root, ns::S, "cellStyles").and_then(|l| {
        l.let_children(&styles, "cellStyle")
            .find(|s| {
                styles
                    .attr(*s, "", "xfId")
                    .and_then(|v| v.parse::<usize>().ok())
                    == Some(style_index)
            })
            .and_then(|s| styles.attr(s, "", "name"))
    });
    if let Some(style_xf) = styles
        .child(root, ns::S, "cellStyleXfs")
        .and_then(|l| l.let_children(&styles, "xf").nth(style_index))
    {
        let mut c =
            Collector::new(&styles_part, &styles, &theme, &none, "cellStyle", named.as_deref());
        sheet_xf(&mut c, &styles, style_xf, &formats);
        let (level, mut u) = c.finish();
        u.iter_mut().for_each(|x| x.level = levels.len());
        unknown.append(&mut u);
        levels.push(level);
    }
    let mut properties = resolve(
        &levels,
        &unknown,
        &[
            "font.family",
            "font.sizePt",
            "font.bold",
            "font.color",
            "fill.color",
            "numberFormat",
        ],
        &[],
    );
    // A cell format repeats what its named style gives. The value is the
    // cell's own only where it differs from the style's.
    for p in &mut properties {
        let differs = p
            .overrides
            .first()
            .is_none_or(|o| Some(&o.value) != p.value.as_ref());
        if p.state == "inherited"
            && differs
            && p.source.as_ref().is_some_and(|s| s.level == "cellFormat")
        {
            p.state = "explicit".to_string();
        }
    }
    let mut notes = Vec::new();
    let mut not_consulted = Vec::new();
    let reference = doc.attr(cell, "", "r").unwrap_or_default();
    if let Some((col, row)) = super::extract::xlsx::parse_a1(&reference) {
        let covered = doc
            .children(doc.root())
            .filter(|e| doc.is(*e, ns::S, "conditionalFormatting"))
            .filter_map(|e| doc.attr(e, "", "sqref"))
            .any(|sqref| {
                sqref.split_whitespace().any(|range| {
                    super::extract::xlsx::parse_range(range).is_some_and(|(c0, r0, c1, r1)| {
                        (c0..=c1).contains(&col) && (r0..=r1).contains(&row)
                    })
                })
            });
        if covered {
            not_consulted.push("Conditional formatting covers this cell; it can change the fill and the font colour depending on the value, which is not evaluated here.".to_string());
            for p in properties
                .iter_mut()
                .filter(|p| matches!(p.name.as_str(), "fill.color" | "font.color" | "font.bold"))
            {
                p.confidence = "low";
            }
        }
    }
    if package
        .rels(&node.source.part)
        .iter()
        .any(|r| r.kind() == "table")
    {
        not_consulted.push("The sheet has tables; a table style can give banded fills and header formatting to cells inside a table.".to_string());
        for p in properties
            .iter_mut()
            .filter(|p| p.name == "fill.color" && p.confidence == "high")
        {
            p.confidence = "medium";
        }
    }
    for u in &unknown {
        notes.push(format!("{} at {}: {}.", u.name, u.at, u.why));
    }
    Ok(StyleTrace {
        node_id: node.id.clone(),
        kind: node.kind,
        levels: levels
            .iter()
            .map(|l| match &l.style {
                Some(s) => format!("{}:{s}", l.name),
                None => l.name.clone(),
            })
            .collect(),
        properties,
        not_consulted,
        notes,
    })
}

// ── Entry points ───────────────────────────────────────────────────────────

/// The style chain of one node of a snapshot of this package.
pub fn trace(package: &Package, snapshot: &DocumentSnapshot, node_id: &str) -> Result<StyleTrace> {
    let node = snapshot.node(node_id).ok_or_else(|| {
        A11yError::new(
            Code::TargetNotFound,
            format!("no node '{node_id}' in revision {}", snapshot.revision),
        )
    })?;
    match snapshot.format {
        Format::Docx => word_trace(package, node),
        Format::Pptx => ppt_trace(package, node),
        Format::Xlsx => sheet_trace(package, node),
    }
}

/// The reusable styles of a document, each with what it states itself.
pub fn sheet(package: &Package) -> Result<StyleSheet> {
    let format = package.format()?;
    let main = package
        .main_part()
        .ok_or_else(|| A11yError::new(Code::InvalidPackage, "the package has no main part"))?;
    let none = HashMap::new();
    let mut out = StyleSheet {
        format,
        theme: match format {
            Format::Pptx => package
                .rels(&main)
                .iter()
                .find(|r| r.kind() == "slideMaster")
                .map(|r| theme_of(package, &Package::resolve(&main, &r.target)))
                .unwrap_or_default(),
            _ => theme_of(package, &main),
        },
        defaults: Vec::new(),
        styles: Vec::new(),
    };
    match format {
        Format::Docx => {
            let Some(styles) = WordStyles::read(package, &main) else {
                return Ok(out);
            };
            let d = &styles.doc;
            let mut defaults =
                Collector::new(&styles.part, d, &out.theme, &none, "documentDefaults", None);
            if let Some(r) = d.path(d.root(), ns::W, &["docDefaults", "rPrDefault", "rPr"]) {
                defaults.w_run(r);
            }
            if let Some(pp) = d.path(d.root(), ns::W, &["docDefaults", "pPrDefault", "pPr"]) {
                defaults.w_paragraph(pp);
            }
            out.defaults = defaults
                .finish()
                .0
                .stated
                .into_iter()
                .map(|s| s.2)
                .collect();
            for s in d.children(d.root()).filter(|c| d.is(*c, ns::W, "style")) {
                let Some(id) = d.attr(s, ns::W, "styleId") else {
                    continue;
                };
                let kind = d.attr(s, ns::W, "type").unwrap_or_default();
                let mut c = Collector::new(
                    &styles.part,
                    d,
                    &out.theme,
                    &none,
                    &format!("{kind}Style"),
                    Some(&id),
                );
                if let Some(r) = d.child(s, ns::W, "rPr") {
                    c.w_run(r);
                }
                if let Some(pp) = d.child(s, ns::W, "pPr") {
                    c.w_paragraph(pp);
                }
                out.styles.push(StyleDef {
                    name: styles.val(s, "name").unwrap_or_default(),
                    based_on: styles.val(s, "basedOn"),
                    default: d
                        .attr(s, ns::W, "default")
                        .is_some_and(|v| v == "1" || v == "true"),
                    part: styles.part.clone(),
                    locator: d.locator(s),
                    properties: c.finish().0.stated.into_iter().map(|s| s.2).collect(),
                    id,
                    kind,
                });
            }
        },
        Format::Xlsx => {
            let Some(part) = package
                .rels(&main)
                .iter()
                .find(|r| r.kind() == "styles")
                .map(|r| Package::resolve(&main, &r.target))
            else {
                return Ok(out);
            };
            let d = package.xml(&part)?;
            let formats = HashMap::new();
            let xfs: Vec<ElemId> = d
                .child(d.root(), ns::S, "cellStyleXfs")
                .map(|l| l.let_children(&d, "xf").collect())
                .unwrap_or_default();
            if let Some(list) = d.child(d.root(), ns::S, "cellStyles") {
                for s in list.let_children(&d, "cellStyle") {
                    let name = d.attr(s, "", "name").unwrap_or_default();
                    let index = d
                        .attr(s, "", "xfId")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    let mut c =
                        Collector::new(&part, &d, &out.theme, &none, "cellStyle", Some(&name));
                    if let Some(xf) = xfs.get(index) {
                        sheet_xf(&mut c, &d, *xf, &formats);
                    }
                    out.styles.push(StyleDef {
                        id: index.to_string(),
                        default: index == 0,
                        name,
                        kind: "cell".to_string(),
                        based_on: None,
                        part: part.clone(),
                        locator: d.locator(s),
                        properties: c.finish().0.stated.into_iter().map(|s| s.2).collect(),
                    });
                }
            }
        },
        // A presentation's reusable styles are its masters and layouts; they
        // are reported per node by `trace`, which knows which one applies.
        Format::Pptx => {},
    }
    Ok(out)
}
