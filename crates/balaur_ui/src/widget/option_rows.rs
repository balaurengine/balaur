//! The rows a dropdown's list and a field's menu draw: each option with the
//! note under it, and a line that is none of them.

use egui::Color32;
use smol_str::SmolStr;

use crate::widget::theme::rich;

/// What a pass over a list of `options` met: the row the pointer is over,
/// and the row clicked.
pub(crate) struct OptionRows {
    pub(crate) hovered: Option<usize>,
    pub(crate) clicked: Option<usize>,
}

/// The face a list of options draws in: font, ink, whether egui slants it,
/// and the text's look.
pub(crate) type OptionFace<'a> = (
    &'a egui::FontId,
    Color32,
    bool,
    &'a crate::widget::text_look::TextLook,
);

/// A row for each of `options` in the widget's face, its note from `notes`
/// on a second line in the quiet ink, `lit` the ones drawn picked: a
/// dropdown's list, a field's menu.
pub(crate) fn option_rows(
    ui: &mut egui::Ui,
    (options, notes): (&[SmolStr], &[SmolStr]),
    (font, color, slant, look): OptionFace<'_>,
    lit: impl Fn(usize) -> bool,
) -> OptionRows {
    // A narrow box would wrap its rows early; they run as wide as they are.
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    let mut met = OptionRows {
        hovered: None,
        clicked: None,
    };
    let quiet = ui.visuals().weak_text_color();
    for (row, option) in options.iter().enumerate() {
        let label = rich(option.as_str(), font, color, slant, look);
        let label: egui::WidgetText = match notes.get(row).filter(|note| !note.is_empty()) {
            Some(note) => {
                let mut job = egui::text::LayoutJob::default();
                let style = ui.style();
                let fallback = || egui::FontSelection::Default;
                label.append_to(&mut job, style, fallback(), egui::Align::Min);
                rich(&format!("\n{note}"), font, quiet, slant, look).append_to(
                    &mut job,
                    style,
                    fallback(),
                    egui::Align::Min,
                );
                job.into()
            }
            None => label.into(),
        };
        let response = crate::widget::button::text_button(ui, label, Some(lit(row)));
        if response.hovered() {
            met.hovered = Some(row);
        }
        if response.clicked() {
            met.clicked = Some(row);
        }
    }
    met
}

/// A line among a list's rows that is none of them, in the quiet ink: a
/// field's `empty_note`.
pub(crate) fn note_row(ui: &mut egui::Ui, note: &str, (font, _, slant, look): OptionFace<'_>) {
    let quiet = ui.visuals().weak_text_color();
    let pad = ui.spacing().button_padding;
    egui::Frame::NONE
        .inner_margin(pad)
        .show(ui, |ui| ui.label(rich(note, font, quiet, slant, look)));
}
