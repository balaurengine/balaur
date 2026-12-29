//! A widget's icons by name: `icon = "plus"` draws the glyph the theme's icon
//! font calls `plus`, read from the font's own glyph names, so a scene says
//! which icon it shows rather than carrying a private-use character.

use std::rc::Rc;

use balaur_core::Engine;
use smol_str::SmolStr;

use crate::vocabulary::tokens as t;
use crate::widget::arena::Look;
use crate::widget::theme::WidgetTheme;

/// The glyph names of the icon font a look draws its icons in.
pub(crate) struct Icons {
    names: Rc<balaur_text::GlyphNames>,
    font: SmolStr,
}

impl Icons {
    pub(crate) fn of(eng: &Engine, look: &Look) -> Self {
        Self {
            names: balaur_text::glyph_names(eng, look.project, &look.icon_font),
            font: look.icon_font.clone(),
        }
    }

    /// The glyph `name` names, as the text that draws it. A name the font
    /// has no glyph for warns once and draws nothing; empty is no icon.
    pub(crate) fn glyph(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        let found = self.names.get(name);
        if found.is_none()
            && balaur_core::logbuf::first_time("icon", &format!("{}:{name}", self.font))
        {
            tracing::warn!(
                "icon '{name}': the icon font '{}' has no glyph by that name",
                self.font
            );
        }
        found.map(String::from)
    }
}

/// The family a theme's icons draw in: its `[fonts]` `icon`, else its
/// default.
pub(crate) fn icon_family(
    theme: &WidgetTheme,
    project: balaur_text::FontProject,
) -> egui::FontFamily {
    crate::theme::weighted(project, icon_font(theme), 400.0, false)
}

/// The font a theme's icons are drawn in and named by: its `icon` font, or
/// its default.
pub(crate) fn icon_font(theme: &WidgetTheme) -> &str {
    let icon = theme.font(t::FONT_ICON);
    if icon.is_empty() {
        theme.font(t::FONT_DEFAULT)
    } else {
        icon
    }
}
