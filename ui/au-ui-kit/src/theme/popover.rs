use au_theme::tokens::{Rgb, contrast_ratio, ensure_contrast};
use gpui_kit::Hsla;

use super::{Tokens, channels, colour, mix};

pub(super) struct Popover {
    pub surface: Hsla,
    pub highlight: Hsla,
    pub highlight_ink: Hsla,
}

fn rgb(value: Hsla) -> Rgb {
    let [r, g, b, _] = channels(value);
    Rgb::new(r, g, b)
}

pub(super) fn colours(tokens: &Tokens) -> Popover {
    // Custom surfaces may be translucent. Resolve the layers once so neither
    // artwork nor the controls behind a menu show through its text.
    let raised = tokens
        .background
        .alpha(1.)
        .blend(tokens.surface)
        .blend(tokens.surface_raised);
    let ink = rgb(tokens.ink);
    // GPUI's menu and select rows use the normal foreground, even when the
    // enclosing popover specifies its own. Keep the surface readable under it.
    let surface = colour(ensure_contrast(rgb(raised), ink, 4.5).into());

    // Both controls use the component accent for the keyboard cursor. Derive
    // it from the popup itself so a raised surface cannot hide the highlight.
    let tint = if contrast_ratio(rgb(surface), rgb(tokens.accent)) >= 3. {
        tokens.accent
    } else {
        tokens.ink
    };
    let highlight = mix(surface, tint.alpha(1.), 0.16);
    let highlight_ink = colour(ensure_contrast(ink, rgb(highlight), 4.5).into());
    Popover {
        surface,
        highlight,
        highlight_ink,
    }
}
