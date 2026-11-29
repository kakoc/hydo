//! hydo's icon on the pages hydo writes: `hydo report --html`, the live map and its showcase, and
//! the guided video's cards. The two files in `src/brand/` are copies of `docs/brand/`, which the
//! test `the_icons_are_the_brand_files` keeps equal. The pages load nothing, so the icon is inline
//! SVG in a page's header and a `data:` URI in its favicon.

/// The icon for a dark background (`docs/brand/hydo-icon-on-dark.svg`).
pub const ICON_ON_DARK: &str = include_str!("brand/hydo-icon-on-dark.svg");

/// The icon for a light background (`docs/brand/hydo-icon-on-light.svg`).
pub const ICON_ON_LIGHT: &str = include_str!("brand/hydo-icon-on-light.svg");

/// The ink of the lines and letters on a light background, and on a dark one.
pub const INK_ON_LIGHT: &str = "#1b2230";
pub const INK_ON_DARK: &str = "#dfe5ee";

/// The opening tag of both icon files.
const OPEN: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 120\">";

/// The placeholder of a page's favicon, which [`fill`] replaces with [`favicon_link`].
pub const FAVICON_SLOT: &str = "<!-- hydo:favicon -->";

/// The placeholder of a page's header icon, which [`fill`] replaces with [`inline_icon`].
pub const ICON_SLOT: &str = "<!-- hydo:icon -->";

/// The icon as inline SVG for an HTML page, with the class `hydo-icon`. Its ink is
/// `currentColor`, so the page's style sets it for its light and dark themes. It has no
/// namespace attribute: HTML puts an `<svg>` element into the SVG namespace by itself.
pub fn inline_icon() -> String {
    let body = ICON_ON_LIGHT
        .trim_end()
        .strip_prefix(OPEN)
        .expect("the icon file starts with its opening tag");
    format!(
        "<svg class=\"hydo-icon\" viewBox=\"0 0 120 120\" aria-hidden=\"true\" focusable=\"false\">{}",
        body.replace(INK_ON_LIGHT, "currentColor")
    )
}

/// The favicon as an SVG file: the icon for a light background, whose ink turns into the dark
/// background's ink when the reader's system is dark.
pub fn favicon_svg() -> String {
    let style = format!(
        "<style>@media (prefers-color-scheme:dark){{[stroke=\"{INK_ON_LIGHT}\"]{{stroke:{INK_ON_DARK}}}\
         [fill=\"{INK_ON_LIGHT}\"]{{fill:{INK_ON_DARK}}}}}</style>"
    );
    ICON_ON_LIGHT
        .trim_end()
        .replacen(OPEN, &format!("{OPEN}{style}"), 1)
}

/// The page's favicon: a `<link>` whose address is a `data:` URI of [`favicon_svg`], so the page
/// still loads nothing.
pub fn favicon_link() -> String {
    format!(
        "<link rel=\"icon\" type=\"image/svg+xml\" href=\"data:image/svg+xml;base64,{}\">",
        base64(favicon_svg().as_bytes())
    )
}

/// `page` with its [`FAVICON_SLOT`] and [`ICON_SLOT`] filled.
pub fn fill(page: &str) -> String {
    page.replace(FAVICON_SLOT, &favicon_link())
        .replace(ICON_SLOT, &inline_icon())
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= c.len() {
                o.push(A[(n >> shift & 63) as usize] as char);
            } else {
                o.push('=');
            }
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_are_the_brand_files() {
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/brand");
        for (name, ours) in [
            ("hydo-icon-on-dark.svg", ICON_ON_DARK),
            ("hydo-icon-on-light.svg", ICON_ON_LIGHT),
        ] {
            let theirs = std::fs::read_to_string(docs.join(name)).unwrap();
            assert_eq!(
                ours, theirs,
                "src/brand/{name} differs from docs/brand/{name}"
            );
        }
        // the two files differ only in their ink, so one of them and the two inks make both
        assert_eq!(
            ICON_ON_LIGHT.replace(INK_ON_LIGHT, INK_ON_DARK),
            ICON_ON_DARK
        );
        assert!(ICON_ON_LIGHT.starts_with(OPEN));
    }

    #[test]
    fn the_inline_icon_and_the_favicon_load_nothing() {
        let icon = inline_icon();
        assert!(icon.starts_with("<svg class=\"hydo-icon\"") && icon.ends_with("</svg>"));
        assert!(!icon.contains(INK_ON_LIGHT) && !icon.contains("http"));
        // the square and the end keep their colours
        assert!(icon.contains("#ff9a3c") && icon.contains("#ff4d5e"));
        let link = favicon_link();
        assert!(link.starts_with("<link rel=\"icon\" type=\"image/svg+xml\" href=\"data:"));
        assert!(!link.contains("http"));
        let page = fill(&format!(
            "<head>{FAVICON_SLOT}</head><h1>{ICON_SLOT}hydo</h1>"
        ));
        assert_eq!(page, format!("<head>{link}</head><h1>{icon}hydo</h1>"));
    }

    #[test]
    fn base64_encodes() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
