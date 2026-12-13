//! The contrast of the bundled UI's text and focus ring, computed from the colours
//! `static/ui.css` defines.
//!
//! The stylesheet promises that every pair of a text and the surface it is written on reads at
//! 4.5:1 or more, WCAG 2.2's level AA for normal text, that the focus ring reads at 3:1 against
//! each surface it is drawn on, AA for a part that is not text, and that the attribute
//! namespaces' chips read at 7:1. The look is light, with dark as the other theme, so each pair
//! is checked in both.
//! A review once found `--faint` at about 3.5:1 against that promise; this decides it instead.

const UI_CSS: &str = include_str!("../../../static/ui.css");

/// Each text the page writes, or the focus ring it draws, the surface under it, and the contrast
/// it needs.
const PAIRS: &[(&str, &str, f64)] = &[
    ("text", "bg", 4.5),
    ("text", "panel", 4.5),
    ("text", "sunken", 4.5),
    ("text", "row-current", 4.5),
    ("text", "row-hover", 4.5),
    ("muted", "bg", 4.5),
    ("muted", "panel", 4.5),
    ("muted", "sunken", 4.5),
    ("muted", "row-current", 4.5),
    ("muted", "row-hover", 4.5),
    // Placeholders and an Agent's UID: on the page, a field, and the rows.
    ("faint", "bg", 4.5),
    ("faint", "panel", 4.5),
    ("faint", "row-current", 4.5),
    ("faint", "row-hover", 4.5),
    ("link", "bg", 4.5),
    ("link", "panel", 4.5),
    ("link", "row-current", 4.5),
    ("link", "row-hover", 4.5),
    // The primary button, at rest and under the pointer.
    ("accent-fg", "accent", 4.5),
    ("accent-fg", "accent-hover", 4.5),
    // The focus ring, a non-text part, against each surface it is drawn on.
    ("accent", "bg", 3.0),
    ("accent", "panel", 3.0),
    ("accent", "sunken", 3.0),
    ("accent", "row-current", 3.0),
    ("accent", "row-hover", 3.0),
    ("accent-text", "accent-tint", 4.5),
    ("accent-text", "panel", 4.5),
    ("accent-text", "bg", 4.5),
    // A configuration under the pointer, in a row.
    ("accent-text", "row-current", 4.5),
    ("accent-text", "row-hover", 4.5),
    // A refusal and a required field's caption, on the panel.
    ("soft-red-fg", "panel", 4.5),
    ("soft-amber-fg", "panel", 4.5),
    ("chip-fg", "chip-bg", 4.5),
    ("ok-fg", "ok-bg", 4.5),
    ("soft-green-fg", "soft-green-bg", 4.5),
    ("soft-gray-fg", "soft-gray-bg", 4.5),
    ("soft-amber-fg", "soft-amber-bg", 4.5),
    ("soft-red-fg", "soft-red-bg", 4.5),
    ("hue-blue-fg", "hue-blue-bg", 7.0),
    ("hue-teal-fg", "hue-teal-bg", 7.0),
    ("hue-pink-fg", "hue-pink-bg", 7.0),
    ("hue-slate-fg", "hue-slate-bg", 7.0),
    ("shiki-foreground", "shiki-background", 4.5),
    ("shiki-token-keyword", "shiki-background", 4.5),
    ("shiki-token-string", "shiki-background", 4.5),
    ("shiki-token-string-expression", "shiki-background", 4.5),
    ("shiki-token-constant", "shiki-background", 4.5),
    ("shiki-token-comment", "shiki-background", 4.5),
    ("shiki-token-parameter", "shiki-background", 4.5),
    ("shiki-token-function", "shiki-background", 4.5),
    ("shiki-token-punctuation", "shiki-background", 4.5),
    ("shiki-token-link", "shiki-background", 4.5),
];

/// The `#rrggbb` custom properties of the rule `selector` opens, by name without the dashes.
fn colours(selector: &str) -> Vec<(String, [u8; 3])> {
    let opening = format!("{selector} {{");
    let start = UI_CSS
        .find(&opening)
        .unwrap_or_else(|| panic!("ui.css has no rule {selector}"));
    let body = &UI_CSS[start + opening.len()..];
    let mut body = body[..body.find("\n}").expect("the rule ends")].to_string();
    while let Some(open) = body.find("/*") {
        let close = body[open..].find("*/").expect("the comment ends") + open + 2;
        body.replace_range(open..close, "");
    }
    body.split(';')
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let name = name.trim().rsplit_once("--")?.1;
            let hex = value.trim().strip_prefix('#')?;
            if hex.len() != 6 {
                return None;
            }
            let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            Some((name.to_string(), [channel(0)?, channel(2)?, channel(4)?]))
        })
        .collect()
}

/// WCAG 2.2's relative luminance of an sRGB colour.
fn luminance([r, g, b]: [u8; 3]) -> f64 {
    let linear = |channel: u8| {
        let c = f64::from(channel) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG 2.2's contrast ratio of two colours.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The ratios WCAG names for its own examples: black on white and white on white.
#[test]
fn the_contrast_is_wcag_s() {
    assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-9);
    assert!((contrast([255, 255, 255], [255, 255, 255]) - 1.0).abs() < 1e-9);
    // #767676 on white is the lightest grey that reaches 4.5:1.
    assert!(contrast([0x76, 0x76, 0x76], [255, 255, 255]) >= 4.5);
    assert!(contrast([0x77, 0x77, 0x77], [255, 255, 255]) < 4.5);
}

/// Every text of the UI reads on its surface at the contrast the stylesheet promises, in light
/// and in dark: 4.5:1, 3:1 for the focus ring, and 7:1 for the attribute namespaces' chips.
#[test]
fn every_text_of_the_ui_reads_at_the_contrast_it_promises() {
    let light = colours(":root");
    let mut dark = light.clone();
    for (name, colour) in colours(r#":root[data-theme="dark"]"#) {
        match dark.iter_mut().find(|(known, _)| *known == name) {
            Some(entry) => entry.1 = colour,
            None => dark.push((name, colour)),
        }
    }
    let mut short = Vec::new();
    for (theme, defined) in [("light", &light), ("dark", &dark)] {
        let colour = |name: &str| {
            defined
                .iter()
                .find(|(known, _)| known == name)
                .unwrap_or_else(|| panic!("{theme} defines no --{name}"))
                .1
        };
        for &(text, surface, needed) in PAIRS {
            let ratio = contrast(colour(text), colour(surface));
            if ratio < needed {
                short.push(format!(
                    "{theme}: --{text} on --{surface} at {ratio:.2}:1, needs {needed}:1"
                ));
            }
        }
    }
    assert!(
        short.is_empty(),
        "text below its contrast:\n{}",
        short.join("\n")
    );
}
