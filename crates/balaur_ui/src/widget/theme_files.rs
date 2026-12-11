//! The themes scenes name, by reference.

use super::theme::WidgetTheme;
use balaur_core::Engine;
use std::rc::Rc;

/// The theme in force for a widget: its own, or the nearest ancestor's.
///
/// Resolved once per frame per root rather than per widget, because a screen
/// has one look and walking up the tree for every button to find it out would
/// be work with a known answer.
pub(crate) fn theme_of(
    eng: &Engine,
    reference: &str,
    inherited: &Rc<WidgetTheme>,
) -> Rc<WidgetTheme> {
    if reference.is_empty() {
        return inherited.clone();
    }
    let generation = balaur_core::assets::generation(eng);
    let root = eng.try_resource::<balaur_core::project::ContentRoot>();
    let themes = eng.try_resource::<Themes>().unwrap_or_else(|| {
        eng.insert_resource(Themes::default());
        eng.resource::<Themes>()
    });
    let found = {
        let mut themes = themes.borrow_mut();
        let same_root = match &root {
            Some(root) => themes.root.as_ref() == Some(&root.borrow().0),
            None => themes.root.is_none(),
        };
        if themes.generation != generation || !same_root {
            themes.generation = generation;
            // copy: the cache keeps its own root.
            themes.root = root.as_ref().map(|root| root.borrow().0.clone());
            themes.by_reference.clear();
        }
        themes.by_reference.get(reference).cloned()
    };
    if let Some(theme) = found {
        return theme;
    }
    match balaur_core::assets::load_typed::<WidgetTheme>(eng, reference) {
        Ok(theme) => {
            themes
                .borrow_mut()
                .by_reference
                .insert(reference.to_owned(), theme.clone());
            theme
        }
        Err(err) => {
            // A missing theme is a typo in a scene file: said once per reference.
            if balaur_core::logbuf::first_time("widget theme", reference) {
                tracing::warn!("widget theme '{reference}': {err:#}");
            }
            inherited.clone()
        }
    }
}

/// The themes named so far: a pass asks for a root's theme once per widget
/// under it, and an asset's load builds its path each time.
#[derive(Default)]
struct Themes {
    generation: u64,
    root: Option<std::path::PathBuf>,
    by_reference: rustc_hash::FxHashMap<String, Rc<WidgetTheme>>,
}

thread_local! {
    /// The empty theme, made once. A theme remembers the styles it has
    /// resolved, so one built fresh every frame remembers nothing.
    static BARE: Rc<WidgetTheme> = Rc::new(WidgetTheme::default());
}

/// The theme a root starts from, before it names one of its own: the
/// project's `ui/theme`, or the built-in look.
pub(crate) fn theme_root(eng: &Engine) -> Rc<WidgetTheme> {
    let bare = BARE.with(Rc::clone);
    theme_of(eng, &crate::theme::for_widgets(eng), &bare)
}

/// The theme the played content starts from where it is another project's:
/// that project's own `[ui] theme`, or the built-in look, never the host's.
pub(crate) fn content_theme_root(eng: &Engine) -> Option<Rc<WidgetTheme>> {
    let reference = crate::theme::of_content(eng)?;
    let bare = BARE.with(Rc::clone);
    Some(theme_of(eng, &reference, &bare))
}
