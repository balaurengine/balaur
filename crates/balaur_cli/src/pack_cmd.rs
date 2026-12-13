use crate::vocabulary::words;
use anyhow::{Context, Result};
use balaur::{AppConfig, Pack};
use std::path::Path;

pub(super) fn seal(input: &Path, output: &Path) -> Result<()> {
    use balaur::pack::seal;
    let key = seal::parse_key(&std::env::var(seal::KEY_ENV)?)?;
    let mut pack = prepared(input)?;
    if let Some(tail) = balaur::pack_tail::Tail::of(&pack) {
        anyhow::ensure!(
            tail.file == balaur::standalone::BUNDLED_TAIL,
            "invalid tail path"
        );
        let path = output.with_file_name(&tail.file);
        publish(prepared(&input.with_file_name(tail.file))?, &path, &key)?;
        let encrypted = balaur::standalone::map_pack(&path)?;
        pack.assets.insert(
            balaur::pack_tail::SEALED_TAIL_HASH.into(),
            balaur::pack::content_hash((*encrypted).as_ref()).into_bytes(),
        );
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
    let head = Pack::decode_in_place(&balaur::standalone::map_pack(pack)?)?;
    // A pack in pieces has its tail beside it, on hand from the first frame.
    if let Some(tail) = balaur::pack_tail::Tail::of(&head) {
        let path = pack.with_file_name(&tail.file);
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        balaur::pack_tail::deliver(balaur::pack_tail::decode(
            &bytes,
            head.assets
                .get(balaur::pack_tail::SEALED_TAIL_HASH)
                .map(Vec::as_slice),
        )?);
    }
    let mut config = AppConfig::packed(head);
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
