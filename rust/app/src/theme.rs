use crate::vault::Appearance;
use gpui_kit::*;

#[cfg(windows)]
pub const FONT_FAMILY: &str = "Inter Variable Text";
#[cfg(not(windows))]
pub const FONT_FAMILY: &str = "Inter Variable";

#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: Rgba,
    pub sidebar: Rgba,
    pub surface: Rgba,
    pub surface_alt: Rgba,
    pub field: Rgba,
    pub ink: Rgba,
    pub muted: Rgba,
    pub border: Rgba,
    pub soft: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub accent: Rgba,
    pub on_category: Rgba,
    pub lavender: Rgba,
    pub yellow: Rgba,
    pub mint: Rgba,
    pub shadow: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
}

impl Palette {
    /// Jellykit Settings CSS custom properties at https://jellykit.site/settings/.
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                paper: rgb(0x1b1b1a),
                sidebar: rgb(0x151515),
                surface: rgb(0x232321),
                surface_alt: rgb(0x2c2c2a),
                field: rgb(0x181817),
                ink: rgb(0xdcd8cf),
                muted: rgb(0x99938a),
                border: rgba(0xdcd8cf57),
                soft: rgba(0xdcd8cf29),
                hover: rgba(0xdcd8cf12),
                pressed: rgba(0xf5f2ea1f),
                accent: rgb(0x8ea2ff),
                on_category: rgb(0x111111),
                lavender: rgb(0xac9ed9),
                yellow: rgb(0xddc15c),
                mint: rgb(0x6bc798),
                shadow: rgb(0x8f8a80),
                danger: rgb(0xff7a6e),
                danger_soft: rgba(0xff7a6e24),
            }
        } else {
            Self {
                paper: rgb(0xeee9df),
                sidebar: rgb(0xece6da),
                surface: rgb(0xf8f5ee),
                surface_alt: rgb(0xe4ddd0),
                field: rgb(0xfaf7f1),
                ink: rgb(0x2b2a27),
                muted: rgb(0x6b665c),
                border: rgba(0x2b2a274d),
                soft: rgba(0x2b2a2724),
                hover: rgba(0x2b2a270e),
                pressed: rgba(0x1111111a),
                accent: rgb(0x3554f5),
                on_category: rgb(0x111111),
                lavender: rgb(0xc9bcf5),
                yellow: rgb(0xfadd7c),
                mint: rgb(0x8be4b6),
                shadow: rgb(0x3a3833),
                danger: rgb(0xd4291b),
                danger_soft: rgba(0xd4291b1a),
            }
        }
    }

    pub fn for_window(appearance: Appearance, window: &Window) -> Self {
        Self::new(match appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        })
    }
}

pub fn hard_shadow(color: Rgba, offset: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: color.into(),
        offset: point(px(offset), px(offset)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: false,
    }]
}
