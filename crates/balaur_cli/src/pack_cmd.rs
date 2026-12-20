use crate::vocabulary::words;
use anyhow::Result;
use balaur::{AppConfig, Pack};
use std::path::Path;

/// Seal the pack at `input` into `output`, and with it each named pack it
/// marks: those are read beside `input` and written beside `output`, the
/// plain ones copied as they are.
pub(super) fn seal(input: &Path, output: &Path) -> Result<()> {
    use balaur::pack::seal;
    let key = seal::parse_key(&std::env::var(seal::KEY_ENV)?)?;
    let mut pack = prepared(input)?;
    let mut list = balaur::packs::NamedPacks::of(&pack)?;
    for named in &mut list.packs {
        let (from, to) = (
            input.with_file_name(&named.file),
            output.with_file_name(&named.file),
        );
        let part = prepared(&from)?;
        anyhow::ensure!(
            part.digest() == named.digest,
            "{} is not from the export {} is",
            from.display(),
            input.display()
        );
        if named.sealed {
            publish(part, &to, &key)?;
            let sealed = balaur::standalone::map_pack(&to)?;
            named.digest = Pack::decode_sealed_in_place(&sealed, &key)?.digest();
        } else if from != to {
            balaur::whole::write_cached(&to, (*balaur::standalone::map_pack(&from)?).as_ref())?;
        }
    }
    if !list.packs.is_empty() {
        pack.assets
            .insert(balaur::packs::PACKS.into(), list.written()?);
    }
    publish(pack, output, &key)
}

fn prepared(path: &Path) -> Result<Pack> {
    let source = balaur::standalone::map_pack(path)?;
    anyhow::ensure!(
        !(*source).as_ref().starts_with(balaur::pack::seal::MAGIC),
        "already sealed"
    );
    Pack::decode_in_place(&source)
}

fn publish(pack: Pack, output: &Path, key: &balaur::pack::seal::Key) -> Result<()> {
    let mut file = balaur::whole::Whole::create(output)?;
    pack.write_sealed(key, &mut file)?;
    drop(pack);
    Pack::verify_sealed(&balaur::standalone::map_pack(file.partial())?, key)?;
    file.finish_cached()?;
    Ok(())
}

/// `balaur play`: an export pack, windowed, or headless for a frame budget.
pub(super) fn play(pack: &Path, frames: Option<u64>) -> Result<()> {
    let default = Pack::decode_in_place(&balaur::standalone::map_pack(pack)?)?;
    let beside = pack.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
    let mut config = AppConfig::packed(default).with_packs(balaur::packs::beside(beside));
    // Beside the pack: this executable is the CLI, not the game.
    config.extensions = Some(pack.with_file_name(balaur::standalone::EXTENSIONS_DIR));
    let mut app = balaur::standard_app(config)?;
    balaur::seed_device(&app);
    // A frame budget plays with no window, so it opens no sound device.
    if frames.is_some() {
        super::without_sound_device(&app);
    }
    app.load_project()?;
    if let Some(frames) = frames {
        for _ in 0..frames {
            app.tick(balaur::fixed_dt());
        }
        return Ok(());
    }
    let title = app
        .manifest()
        .map_or_else(|| words::general::BALAUR.to_string(), |m| m.name.clone());
    balaur::run(app, &title)
}
