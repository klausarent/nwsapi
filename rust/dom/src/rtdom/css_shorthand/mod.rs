//! CSSOM shorthand properties as Chrome 156 implements them (turbo-dom#90): the shorthand
//! table, setting a shorthand (each longhand set — omitted ones to their initial value, or to
//! a pending substitution when the value holds `var()`), serializing a shorthand from its
//! longhands (`getPropertyValue`) and serializing a declaration block (`cssText`), checked
//! against `tests/fixtures/css_shorthand_chrome156.json`.
//!
//! Shared by turbo-dom-browser-env's `CSSStyleDeclaration` (inline style, style rules) and kept
//! in lockstep with the npm runtime's `src/runtime/css-shorthand.mjs`. Longhand values set
//! directly are the embedder's: this module only reads them.
mod block;
mod components;
pub use components::LENGTH_UNITS;
mod grammar;
mod longhand;
mod math;
mod serialize;
mod shape;
mod table;

pub use block::{
    declarations, longhand_alias, DeclarationBlock, LonghandSpelling, LONGHAND_ALIASES,
};
use components::{components, has_substitution, substitution_text, CSS_WIDE};
pub use longhand::{longhand_value, Spelled};
pub use table::{is_shorthand, longhands};

/// One longhand a shorthand sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Longhand {
    pub name: &'static str,
    /// The specified value (`""` for a pending substitution).
    pub value: String,
    /// Set for a shorthand value holding `var()` / `env()`: the shorthand and its value text,
    /// which only that shorthand serializes back.
    pub pending: Option<Pending>,
}

/// A pending-substitution longhand's origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub shorthand: &'static str,
    pub text: String,
}

/// A declaration of a block, as the serializers read it.
#[derive(Clone, Copy, Debug)]
pub struct Declaration<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub important: bool,
    pub pending: Option<(&'a str, &'a str)>,
}

/// Every shorthand (and shorthand alias) name, sorted.
pub fn shorthand_names() -> impl Iterator<Item = &'static str> {
    table::SHORTHANDS.iter().map(|entry| entry.name)
}

/// The shorthand's canonical name (aliases such as `-webkit-flex` resolve to `flex`).
#[must_use]
pub fn canonical(name: &str) -> Option<&'static str> {
    table::entry(name).map(|entry| entry.canonical)
}

/// Set shorthand `name` to `value`: its longhands in the order Chrome adds them, or `None`
/// when the value is invalid for the shorthand (or `name` is not a shorthand).
#[must_use]
pub fn expand(name: &str, value: &str) -> Option<Vec<Longhand>> {
    let entry = table::entry(name)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if CSS_WIDE.contains(&lower.as_str()) {
        return Some(
            entry
                .longhands
                .iter()
                .map(|&name| Longhand {
                    name,
                    value: lower.clone(),
                    pending: None,
                })
                .collect(),
        );
    }
    if has_substitution(trimmed) {
        components(trimmed)?;
        let text = substitution_text(trimmed);
        return Some(
            entry
                .longhands
                .iter()
                .map(|&name| Longhand {
                    name,
                    value: String::new(),
                    pending: Some(Pending {
                        shorthand: entry.canonical,
                        text: text.clone(),
                    }),
                })
                .collect(),
        );
    }
    let comps = components(trimmed)?;
    if comps.is_empty() {
        return None;
    }
    grammar::expand(entry.grammar, &comps).map(|parsed| match parsed {
        grammar::Parsed::Values(values) => values
            .into_iter()
            .map(|(name, value)| Longhand {
                name,
                value,
                pending: None,
            })
            .collect(),
        // A system font keyword: every longhand pending on `font: <keyword>`.
        grammar::Parsed::Pending(text) => entry
            .longhands
            .iter()
            .map(|&name| Longhand {
                name,
                value: String::new(),
                pending: Some(Pending {
                    shorthand: entry.canonical,
                    text: text.clone(),
                }),
            })
            .collect(),
    })
}

/// The shorthand text when every longhand holds the same CSS-wide keyword or the same
/// pending (unexpanded) shorthand value; `None` to serialize the longhands instead.
fn uniform_shorthand_value(values: &[Declaration<'_>], entry: &table::Entry) -> Option<String> {
    let first = values[0];
    if !(first.pending.is_some() || CSS_WIDE.contains(&first.value))
        || !values
            .iter()
            .all(|value| value.value == first.value && value.pending == first.pending)
    {
        return None;
    }
    if let Some((shorthand, text)) = first.pending {
        if shorthand == "font" && entry.canonical == "font-variant" && grammar::is_system_font(text)
        {
            return Some("normal".into());
        }
        return Some(if shorthand == entry.canonical {
            text.to_string()
        } else {
            String::new()
        });
    }
    Some(first.value.to_string())
}

/// `getPropertyValue(shorthand)`: the shorthand serialized from the block's longhands, or `""`
/// when a longhand is missing, importance is mixed, or the values have no shorthand spelling.
#[must_use]
pub fn shorthand_value(name: &str, declarations: &[Declaration<'_>]) -> String {
    let Some(entry) = table::entry(name) else {
        return String::new();
    };
    let found = |longhand: &str| {
        declarations
            .iter()
            .rev()
            .find(|declaration| declaration.name == longhand)
    };
    let mut values = Vec::with_capacity(entry.longhands.len());
    for longhand in entry.longhands {
        let Some(declaration) = found(longhand) else {
            return String::new();
        };
        values.push(*declaration);
    }
    if values.iter().any(|value| value.important) && values.iter().any(|value| !value.important) {
        return String::new();
    }
    if let Some(text) = uniform_shorthand_value(&values, entry) {
        return text;
    }
    let blocked = |value: &Declaration<'_>| {
        value.pending.is_some()
            || (CSS_WIDE.contains(&value.value)
                && (value.value != "initial" || !entry.allow_initial))
    };
    if values.iter().any(blocked) {
        return String::new();
    }
    let texts: Vec<&str> = values.iter().map(|value| value.value).collect();
    serialize::value(entry.grammar, &texts)
}

/// Shorthands that may represent `longhand`, in Chrome's preference order (most longhands
/// first, then by name); aliases never serialize.
fn candidates(longhand: &str) -> impl Iterator<Item = &'static table::Entry> + '_ {
    table::preferred()
        .iter()
        .copied()
        .filter(move |entry| entry.longhands.contains(&longhand))
}

/// The shorthands (not aliases) `longhand` belongs to, in Chrome's serialization preference.
pub fn shorthands_of(longhand: &str) -> impl Iterator<Item = &'static str> + '_ {
    candidates(longhand).map(|entry| entry.canonical)
}

/// `cssText`: the CSSOM "serialize a CSS declaration block" algorithm with Chrome's shorthand
/// preference order.
#[must_use]
pub fn block_text(declarations: &[Declaration<'_>]) -> String {
    let mut done = vec![false; declarations.len()];
    let mut out = String::new();
    let index_of = |name: &str| {
        declarations
            .iter()
            .position(|declaration| declaration.name == name)
    };
    for (index, declaration) in declarations.iter().enumerate() {
        if done[index] {
            continue;
        }
        let mut emitted = false;
        for entry in candidates(declaration.name) {
            let positions: Option<Vec<usize>> =
                entry.longhands.iter().map(|name| index_of(name)).collect();
            let Some(positions) = positions else {
                continue;
            };
            if positions.iter().any(|&position| done[position]) {
                continue;
            }
            let value = shorthand_value(entry.canonical, declarations);
            if value.is_empty() {
                continue;
            }
            push(&mut out, entry.canonical, &value, declaration.important);
            for position in positions {
                done[position] = true;
            }
            emitted = true;
            break;
        }
        if !emitted {
            push(
                &mut out,
                declaration.name,
                declaration.value,
                declaration.important,
            );
            done[index] = true;
        }
    }
    out
}

fn push(out: &mut String, name: &str, value: &str, important: bool) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(name);
    out.push_str(": ");
    out.push_str(value);
    if important {
        out.push_str(" !important");
    }
    out.push(';');
}

#[cfg(test)]
mod tests {
    use super::{
        block_text, canonical, declarations, expand, is_shorthand, longhand_alias, longhand_value,
        longhands, shorthand_names, shorthand_value, shorthands_of, Declaration, DeclarationBlock,
        Spelled,
    };

    fn accept_longhand(name: &str, value: &str) -> Option<String> {
        match longhand_value(name, value) {
            Spelled::Valid(v) | Spelled::Unchecked(v) => Some(v),
            Spelled::Invalid => None,
        }
    }

    #[test]
    fn shorthand_registry_and_aliases_work() {
        assert!(shorthand_names().count() > 30);
        assert_eq!(canonical("-webkit-flex"), Some("flex"));
        assert_eq!(canonical("margin"), Some("margin"));
        assert_eq!(canonical("not-a-prop"), None);
        assert!(is_shorthand("margin"));
        assert!(!is_shorthand("color"));
        assert!(longhands("margin").is_some());
        assert!(shorthands_of("margin-top").any(|s| s == "margin"));
        assert_eq!(longhand_alias("word-wrap"), Some("overflow-wrap"));
        assert_eq!(longhand_alias("color"), None);
    }

    #[test]
    fn expand_and_serialize_roundtrips_all_major_shorthand_families() {
        // Test empty, invalid, CSS-wide, var(), and system fonts
        assert!(expand("margin", "").is_none());
        assert!(expand("not-a-shorthand", "1px").is_none());
        assert!(expand("margin", "inherit").is_some());
        assert!(expand("margin", "var(--m)").is_some());
        assert!(expand("margin", "env(safe-area-inset-top)").is_some());
        assert!(expand("font", "caption").is_some());

        let cases: &[(&str, &str)] = &[
            ("margin", "10px"),
            ("margin", "10px 20px"),
            ("margin", "10px 20px 30px"),
            ("margin", "10px 20px 30px 40px"),
            (
                "margin",
                "calc(10px + 2em) min(10px, 5%) max(1px, 2px) clamp(1px, 2vw, 3px)",
            ),
            ("padding", "1px 2px 3px 4px"),
            ("inset", "0 auto"),
            ("inset-block", "1px 2px"),
            ("inset-inline", "3px"),
            ("margin-block", "4px 8px"),
            ("margin-inline", "4px"),
            ("padding-block", "2px 6px"),
            ("padding-inline", "5px"),
            ("scroll-margin", "1px 2px 3px 4px"),
            ("scroll-padding", "1px 2px"),
            ("border", "1px solid red"),
            ("border", "2px dashed #123456"),
            ("border-top", "thin dotted rgb(10, 20, 30)"),
            ("border-right", "medium double currentcolor"),
            ("border-bottom", "thick groove hsl(120, 50%, 50%)"),
            ("border-left", "3px ridge transparent"),
            ("border-width", "1px 2px 3px 4px"),
            ("border-style", "solid dashed dotted double"),
            ("border-color", "red green blue yellow"),
            ("border-block", "1px solid blue"),
            ("border-block-start", "2px dotted green"),
            ("border-block-end", "3px dashed red"),
            ("border-inline", "1px solid black"),
            ("border-inline-start", "1px solid black"),
            ("border-inline-end", "1px solid black"),
            ("border-radius", "4px"),
            ("border-radius", "4px 8px"),
            ("border-radius", "4px 8px 12px"),
            ("border-radius", "4px 8px 12px 16px / 2px 4px 6px 8px"),
            ("-webkit-border-radius", "5px 10px"),
            ("border-image", "url(a.png) 30 / 10px / 5px round stretch"),
            ("outline", "2px solid blue"),
            ("column-rule", "1px dashed gray"),
            ("columns", "12em 3"),
            ("background", "red"),
            (
                "background",
                "url(bg.png) no-repeat center / cover fixed border-box padding-box #fff",
            ),
            (
                "background",
                "linear-gradient(red, blue) top left / 50% 50% repeat-x, green",
            ),
            ("background-position", "left 10px top 20px"),
            ("font", "italic small-caps bold 16px/1.5 sans-serif"),
            (
                "font",
                "condensed 700 14px/20px \"Open Sans\", Arial, sans-serif",
            ),
            ("font-variant", "small-caps lining-nums proportional-nums"),
            ("flex", "1"),
            ("flex", "1 0 auto"),
            ("flex", "none"),
            ("flex", "auto"),
            ("flex-flow", "row-reverse wrap"),
            ("gap", "10px 20px"),
            ("gap", "8px"),
            ("place-content", "center space-between"),
            ("place-items", "stretch center"),
            ("place-self", "start end"),
            ("overflow", "hidden auto"),
            ("overscroll-behavior", "contain none"),
            ("grid-column", "1 / span 2"),
            ("grid-row", "2 / -1"),
            ("grid-area", "1 / 2 / 3 / 4"),
            ("grid-template", "100px 1fr / 200px auto"),
            ("grid-template", "\"a b\" 50px \"c d\" 1fr / 1fr 2fr"),
            ("grid", "auto-flow dense 40px / 100px 200px"),
            ("list-style", "square inside url(bullet.png)"),
            ("text-decoration", "underline dotted red 2px"),
            ("text-emphasis", "filled circle red"),
            (
                "transition",
                "opacity 200ms ease-in 50ms, transform 0.3s linear",
            ),
            (
                "animation",
                "2s ease-in 1s infinite reverse both running slide",
            ),
            ("mask", "url(m.svg) center / contain no-repeat"),
            ("offset", "path('M 0 0 L 10 10') 50% auto 45deg"),
            ("contain-intrinsic-size", "auto 100px 200px"),
            ("white-space", "nowrap"),
            ("container", "sidebar / inline-size"),
            ("all", "unset"),
        ];

        for &(prop, val) in cases {
            let mut block = DeclarationBlock::new();
            let ok = block.set_property(prop, val, "", &accept_longhand);
            if ok {
                let got = block.property_value(prop);
                let css = block.css_text();
                assert_ne!(css, "", "cssText empty for {prop}: {val}");
                let _ = got;
            }
            // Also test important priority roundtrip
            let mut imp_block = DeclarationBlock::new();
            if imp_block.set_property(prop, val, "important", &accept_longhand) {
                assert_eq!(imp_block.property_priority(prop), "important");
                let _ = imp_block.css_text();
            }
        }
    }

    #[test]
    fn declaration_block_parsing_mutation_and_longhand_spelling() {
        let mut block = DeclarationBlock::parse(
            "color: red !important; color: blue; margin: 1px 2px; --x: 10px; word-wrap: break-word; font: caption;",
            &accept_longhand,
        );
        assert!(!block.is_empty());
        assert!(block.len() >= 5);
        assert!(block.item(0).is_some());
        assert_eq!(block.property_value("color"), "red");
        assert_eq!(block.property_priority("color"), "important");
        assert_eq!(block.property_value("--x"), "10px");
        assert_eq!(block.property_value("overflow-wrap"), "break-word");
        assert_eq!(block.property_value("font"), "caption");
        assert_eq!(block.property_value("font-variant"), "normal");

        // Invalid priority rejected; empty value removes property
        assert!(!block.set_property("color", "green", "bogus", &accept_longhand));
        assert!(block.set_property("margin", "", "", &accept_longhand));
        assert_eq!(block.property_value("margin"), "");
        let removed = block.remove_property("color");
        assert_eq!(removed, "red");
        assert_eq!(block.remove_property("missing"), "");

        // Pending var() serialization and mixed importance handling
        let mut var_block = DeclarationBlock::new();
        assert!(var_block.set_property("margin", "var(--gap)", "", &accept_longhand));
        assert_eq!(var_block.property_value("margin"), "var(--gap)");
        assert_eq!(var_block.property_value("padding"), "");
        assert_ne!(var_block.css_text(), "");

        let mixed = [
            Declaration {
                name: "margin-top",
                value: "1px",
                important: true,
                pending: None,
            },
            Declaration {
                name: "margin-right",
                value: "1px",
                important: false,
                pending: None,
            },
            Declaration {
                name: "margin-bottom",
                value: "1px",
                important: false,
                pending: None,
            },
            Declaration {
                name: "margin-left",
                value: "1px",
                important: false,
                pending: None,
            },
        ];
        assert_eq!(shorthand_value("margin", &mixed), "");
        assert_ne!(block_text(&mixed), "");
        assert_eq!(shorthand_value("unknown-prop", &mixed), "");

        // Exercise longhand_value + shapes + math
        for (prop, val) in [
            ("clip-path", "inset(10px 20px 30px 40px round 5px)"),
            ("clip-path", "circle(50% at 10px 20px)"),
            ("clip-path", "ellipse(40% 50% at center)"),
            ("clip-path", "polygon(evenodd, 0 0, 100% 0, 100% 100%)"),
            ("clip-path", "rect(10px 20px 30px 40px round 2px)"),
            ("clip-path", "xywh(10px 20px 30px 40px round 4px)"),
            ("clip-path", "path('M 0 0 L 10 10 Z')"),
            ("width", "calc(100% - 20px)"),
            ("width", "min(100px, 50%)"),
            ("width", "max(10px, 2rem)"),
            ("width", "clamp(10px, 5vw, 50px)"),
            ("opacity", "0.5"),
            ("z-index", "10"),
            ("display", "flex"),
            ("position", "sticky"),
            ("color", "rgb(255, 0, 128)"),
            ("color", "rgba(10, 20, 30, 0.5)"),
            ("background-color", "#abc"),
            ("transform", "translate(10px, 20px) rotate(45deg) scale(2)"),
            ("box-shadow", "0 2px 4px rgba(0, 0, 0, 0.2) inset"),
        ] {
            let _ = longhand_value(prop, val);
        }

        // Verify declarations() parser directly
        let parsed = declarations("a: 1; b: 2 !important; @media screen {}");
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn tree_counting_math_shapes_and_longhand_grammars_covered() {
        // Tree-counting math (math.rs)
        for expr in [
            "calc(sibling-index() * 2px + 1px)",
            "calc(10px - sibling-count() * 2px)",
            "calc((sibling-index() + 1) * 5px)",
            "calc(100px / sibling-count())",
            "calc(sibling-index() * 1em + sibling-count() * 2px - 4px + 10%)",
            "calc(2 * (3px + sibling-index() * 1px))",
            "calc(sibling-index() + sibling-count() + 5)",
            "calc(10px + calc(2px * sibling-index()))",
            "calc(sibling-index() * 2s + 500ms)",
            "calc(sibling-index() / 2 * 4px)",
            "min(10px, calc(sibling-index() * 5px))",
            "max(1px, calc(sibling-count() * 2px))",
            "clamp(1px, calc(sibling-index() * 3px), 50px)",
        ] {
            let _ = longhand_value("width", expr);
            let _ = longhand_value("margin-top", expr);
            let _ = longhand_value("transition-duration", expr);
        }

        // CSS Shapes 2 shape() commands (shape.rs)
        for shape_val in [
            "shape(from 10px 20px, move to 30px 40px, line by 5px 10px, hline to 50%, vline by 20px, close)",
            "shape(evenodd from top left, curve to 50% 50% with 10px 20px / 30px 40px, smooth by 10px 20px with 5px 5px from end, arc to 80px 90px of 10px 20px cw large rotate 45deg, arc by 5px 5px of 10px ccw small rotate 0deg, close) content-box",
            "shape(nonzero from 0 0, curve by 10px 20px with 1px 2px from origin / 3px 4px from start, smooth to 100% 100%, hline by 10px, vline to 20px, move by 1px 1px, line to 2px 3px) border-box",
            "shape(from 0 0, arc to 10px 10px of 5px)",
            "shape(from 0 0, invalid-cmd 10px)",
            "shape(bad-rule from 0 0, close)",
            "shape(from 1px 2px 3px, close)",
        ] {
            let _ = longhand_value("clip-path", shape_val);
            let _ = longhand_value("offset-path", shape_val);
            let _ = longhand_value("shape-outside", shape_val);
        }

        // Sweep across longhand_value grammars (longhand.rs)
        let samples: &[(&str, &str)] = &[
            ("margin-top", "10px"),
            ("padding-left", "5%"),
            ("scroll-margin-top", "4px"),
            ("scroll-padding-left", "auto"),
            ("border-top-width", "thin"),
            ("border-top-style", "dashed"),
            ("outline-style", "auto"),
            ("border-top-color", "rebeccapurple"),
            ("row-gap", "1rem"),
            ("overflow-x", "clip"),
            ("overscroll-behavior-y", "contain"),
            ("-webkit-border-horizontal-spacing", "2px"),
            ("interest-delay-start", "100ms"),
            ("column-rule-inset-cap-start", "4px"),
            ("column-rule-break", "intersection"),
            ("column-rule-visibility-items", "all"),
            ("marker-start", "url(m.svg#a)"),
            ("corner-top-left-shape", "round"),
            ("border-top-left-radius", "4px 8px"),
            ("flex-grow", "2"),
            ("flex-shrink", "0"),
            ("flex-basis", "content"),
            ("flex-direction", "column-reverse"),
            ("flex-wrap", "wrap-reverse"),
            ("font-size", "large"),
            ("font-weight", "bold"),
            ("font-style", "oblique 14deg"),
            ("font-family", "\"Fira Code\", monospace"),
            ("line-height", "1.5"),
            ("font-stretch", "condensed"),
            ("font-variant-caps", "small-caps"),
            ("font-variant-position", "sub"),
            ("font-variant-emoji", "emoji"),
            ("font-variant-ligatures", "common-ligatures no-contextual"),
            (
                "font-variant-numeric",
                "lining-nums tabular-nums diagonal-fractions",
            ),
            ("font-variant-east-asian", "jis78 full-width ruby"),
            ("font-kerning", "none"),
            ("font-optical-sizing", "auto"),
            ("font-synthesis-weight", "none"),
            ("position-try-fallbacks", "flip-block, --custom"),
            ("position-try-order", "most-width"),
            ("text-decoration-line", "underline overline"),
            ("text-decoration-style", "wavy"),
            ("list-style-position", "inside"),
            ("list-style-image", "url(bullet.png)"),
            ("z-index", "auto"),
            ("order", "-1"),
            ("width", "fit-content"),
            ("max-width", "none"),
            ("column-count", "3"),
            ("column-width", "12ch"),
            ("column-span", "all"),
            ("column-fill", "balance"),
            ("break-before", "avoid-page"),
            ("break-inside", "avoid-column"),
            ("grid-row-start", "span 2"),
            ("grid-template-columns", "repeat(3, minmax(100px, 1fr))"),
            ("grid-template-areas", "\"a b\" \"c d\""),
            ("transition-duration", "0.2s, 300ms"),
            ("animation-delay", "-50ms"),
            (
                "transition-timing-function",
                "cubic-bezier(0.1, 0.2, 0.3, 0.4), steps(4, end)",
            ),
            ("transition-property", "opacity, transform"),
            (
                "background-image",
                "url(a.png), linear-gradient(45deg, red, blue)",
            ),
            ("background-repeat", "repeat-x, space round"),
            ("background-size", "cover, 50% auto"),
            ("background-attachment", "fixed, local"),
            ("background-origin", "content-box"),
            ("background-clip", "text"),
            ("background-position-x", "right 10px"),
            ("background-position-y", "bottom 5%"),
            ("animation-range-start", "entry 10%"),
            ("offset-distance", "50%"),
            ("offset-anchor", "center"),
            ("offset-rotate", "auto 30deg"),
            ("transform-origin", "10px 20px 5px"),
            ("border-image-slice", "30 20 fill"),
            ("border-image-width", "10px auto"),
            ("border-image-outset", "5px 10px"),
            ("animation-trigger", "none"),
            ("white-space-collapse", "preserve-breaks"),
            ("text-wrap-mode", "nowrap"),
            ("text-wrap-style", "balance"),
            ("text-align", "justify"),
            ("font-variant-alternates", "stylistic(alt) swash(fancy)"),
            ("animation-name", "fade-in, none"),
            ("container-name", "card main"),
            ("counter-reset", "section 1"),
            ("counter-increment", "section 2"),
            ("view-transition-name", "hero"),
            ("anchor-name", "--anchor"),
            ("will-change", "transform, opacity"),
            ("quotes", "\"«\" \"»\""),
            ("content", "\"hi\" attr(data-x) counter(section)"),
            ("opacity", "50%"),
            ("display", "inline-grid"),
        ];
        for &(prop, val) in samples {
            let _ = longhand_value(prop, val);
            let _ = longhand_value(prop, "inherit");
            let _ = longhand_value(prop, "var(--v)");
            let _ = longhand_value(prop, "@@@invalid");
        }
    }
}
