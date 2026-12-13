//! The parsers that read bytes somebody else wrote, against bytes nobody wrote.
//!
//! A pack arrives with a downloaded game, and a scene is a file on disk. None of them is
//! the engine's own output once a project leaves the machine that built it,
//! so each has to answer a corrupted input with an error rather than a panic.
//!
//! Not a fuzzer: `cargo fuzz` wants a nightly toolchain and this workspace is
//! pinned to stable. The mutations are a fixed-seed walk over a valid input,
//! so a failure here reproduces from the seed and the case number alone.

use balaur_core::{App, AppConfig, Pack};

#[path = "../support/corrupt.rs"]
mod corrupt;
use corrupt::corruptions;

fn a_pack() -> Pack {
    let mut pack = Pack {
        manifest: String::from("[application]\nname = \"robust\"\n"),
        ..Pack::default()
    };
    pack.scenes.insert(
        String::from("main.toml"),
        String::from("[[nodes]]\nid = \"n\"\nname = \"Root\"\n"),
    );
    pack.scripts
        .insert(String::from("s.bs"), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    pack.assets
        .insert(String::from("art/a.png"), vec![0x89, b'P', b'N', b'G']);
    pack
}

#[test]
fn a_corrupted_pack_is_an_error_and_never_a_panic() {
    let valid = a_pack().encode();
    assert!(
        Pack::decode(&valid).is_ok(),
        "the corpus itself must decode"
    );
    // Past the magic and the length header, which is where a corruption has
    // to land to test anything: a count of nothing would mean every case was
    // turned away at the first five bytes.
    let mut decoded_anyway = 0;
    for (case, bytes) in corruptions(&valid, 2000).into_iter().enumerate() {
        // The contract is "no panic": a pack that still decodes after a
        // flipped byte is fine, and one that refuses is the point.
        let Ok(decoded) = std::panic::catch_unwind(|| Pack::decode(&bytes)) else {
            panic!(
                "case {case}: Pack::decode panicked on {} bytes",
                bytes.len()
            )
        };
        if decoded.is_ok() {
            decoded_anyway += 1;
        }
    }
    assert!(
        decoded_anyway > 10,
        "only {decoded_anyway} corrupted packs got past the header, so the \
         entries themselves were barely read"
    );
}

#[test]
fn a_pack_read_in_place_serves_what_it_packed_and_refuses_a_flipped_byte_on_read() {
    let valid = a_pack().encode();
    let source: balaur_core::PackBytes = std::sync::Arc::new(valid.clone());
    let mut pack = Pack::decode_in_place(&source).unwrap();
    assert!(
        pack.assets.is_empty(),
        "the game's assets stay where they lie"
    );
    assert_eq!(
        pack.encode(),
        valid,
        "a pack read in place encodes as it was"
    );
    let files = pack.take_files();
    let png = files.get("art/a.png").expect("the asset is served");
    assert_eq!(png.verified("art/a.png").unwrap(), [0x89, b'P', b'N', b'G']);

    // Decoding reads no asset, so a flipped byte surfaces on the first read.
    let mut flipped = valid;
    let at = flipped
        .windows(4)
        .position(|w| w == [0x89, b'P', b'N', b'G'])
        .unwrap();
    flipped[at + 1] ^= 1;
    let source: balaur_core::PackBytes = std::sync::Arc::new(flipped);
    let files = Pack::decode_in_place(&source).unwrap().take_files();
    assert!(files["art/a.png"].verified("art/a.png").is_err());
    assert!(Pack::decode((*source).as_ref()).is_err());
}

// A scene names components, properties and parents, and a corrupted one
// names things that are not there. It has to report that, not fall over.
#[test]
fn a_corrupted_scene_is_an_error_and_never_a_panic() {
    let valid = br#"
[[nodes]]
id = "root"
name = "Root"
[nodes.transform]
position = [1.0, 2.0, 3.0]

[[nodes]]
id = "child"
name = "Child"
parent = "root"
[nodes.transform]
scale = [2.0, 2.0, 2.0]
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).unwrap();
    let root = app.engine.root();
    assert!(
        balaur_core::project::instantiate_scene(
            &app.engine,
            std::str::from_utf8(valid).unwrap(),
            root,
            false,
        )
        .is_ok(),
        "the corpus itself must instantiate"
    );

    // A corruption that stops the document parsing never reaches the scene
    // reader, so the count of those that do is what says this tested it.
    let mut past_the_parse = 0;
    for (case, bytes) in corruptions(valid, 1500).into_iter().enumerate() {
        // Only the ones that are still text: a scene is a TOML document, and
        // bytes that are not UTF-8 never reach the reader.
        let Ok(source) = std::str::from_utf8(&bytes) else {
            continue;
        };
        if toml::from_str::<toml::Value>(source).is_ok() {
            past_the_parse += 1;
        }
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            balaur_core::project::instantiate_scene(&app.engine, source, root, false)
        }));
        assert!(
            built.is_ok(),
            "case {case}: instantiate_scene panicked on {} bytes",
            bytes.len()
        );
    }
    assert!(
        past_the_parse > 100,
        "only {past_the_parse} corruptions parsed as TOML, so the scene reader \
         itself was barely exercised"
    );
}

#[test]
fn sealed_packs_reproduce_and_hide_the_index_and_assets() {
    let pack = a_pack();
    let key = [39; 64];
    let bytes = pack.encode_sealed(&key).unwrap();
    assert_eq!(bytes, pack.encode_sealed(&key).unwrap());
    for secret in [
        b"art/a.png".as_slice(),
        b"main.toml",
        b"robust",
        &[0x89, b'P', b'N', b'G'],
        &key,
    ] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret));
    }
    let decoded = Pack::decode_sealed(&bytes, &key).unwrap();
    assert_eq!(decoded.encode(), pack.encode());
    assert!(Pack::decode_sealed(&bytes, &[38; 64]).is_err());
    let mut corrupt = bytes.clone();
    corrupt[10] ^= 1;
    assert!(Pack::decode_sealed(&corrupt, &key).is_err());
    let mut corrupt = bytes;
    *corrupt.last_mut().unwrap() ^= 1;
    let source: balaur_core::PackBytes = std::sync::Arc::new(corrupt);
    let mut decoded = Pack::decode_sealed_in_place(&source, &key).unwrap();
    assert!(
        decoded.take_files()["art/a.png"]
            .verified("art/a.png")
            .is_err()
    );
}

#[test]
fn streamed_sealing_verifies_every_body_before_publication() {
    let mut pack = a_pack();
    pack.assets.insert("empty".into(), Vec::new());
    pack.assets.insert("last".into(), vec![91; 65536]);
    let key = [27; 64];
    let source: balaur_core::PackBytes = std::sync::Arc::new(pack.encode());
    let mapped = Pack::decode_in_place(&source).unwrap();
    let mut out = std::io::Cursor::new(Vec::new());
    mapped.write_sealed(&key, &mut out).unwrap();
    assert_eq!(out.position(), out.get_ref().len() as u64);
    let mut bytes = out.into_inner();
    assert_eq!(
        Pack::decode_sealed(&bytes, &key).unwrap().encode(),
        pack.encode()
    );
    let valid: balaur_core::PackBytes = std::sync::Arc::new(bytes.clone());
    Pack::verify_sealed(&valid, &key).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    let bad: balaur_core::PackBytes = std::sync::Arc::new(bytes);
    assert!(Pack::verify_sealed(&bad, &key).is_err());
}

#[test]
fn sealed_index_rejects_an_older_revision_of_the_same_asset() {
    let mut pack = a_pack();
    let key = [39; 64];
    let first = pack.encode_sealed(&key).unwrap();
    pack.assets.get_mut("art/a.png").unwrap()[0] ^= 1;
    let mut next = pack.encode_sealed(&key).unwrap();
    let at = next.len() - 20;
    next[at..].copy_from_slice(&first[at..]);
    assert!(Pack::decode_sealed(&next, &key).is_err());
}

#[test]
fn sealed_cipher_matches_the_rfc_5297_deterministic_vector() {
    use aes_siv::{KeyInit, siv::Aes128Siv};
    fn hex(input: &str) -> Vec<u8> {
        (0..input.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&input[i..i + 2], 16).unwrap())
            .collect()
    }
    let key = hex("fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
    let cipher = Aes128Siv::new_from_slice(&key)
        .unwrap()
        .encrypt(
            [hex("101112131415161718191a1b1c1d1e1f2021222324252627")],
            &hex("112233445566778899aabbccddee"),
        )
        .unwrap();
    assert_eq!(
        cipher,
        hex("85632d07c6e8f37f950acd320a2ecc9340c02b9690c4dc04daef7f6afe5c")
    );
}

#[test]
fn sealed_assets_keep_their_bytes_across_exports_until_they_change_path_or_content() {
    let mut pack = a_pack();
    let key = [39; 64];
    pack.assets.insert("art/b.png".into(), vec![7; 5]);
    let first = pack.encode_sealed(&key).unwrap();
    pack.assets.get_mut("art/a.png").unwrap()[0] ^= 1;
    let revised = pack.encode_sealed(&key).unwrap();
    let body = |bytes: Vec<u8>, path: &str| {
        let source: balaur_core::PackBytes = std::sync::Arc::new(bytes);
        let pack = Pack::decode_sealed_in_place(&source, &key).unwrap();
        pack.mapped[path].bytes().to_vec()
    };
    assert_ne!(
        body(first.clone(), "art/a.png"),
        body(revised.clone(), "art/a.png")
    );
    let unchanged = body(first, "art/b.png");
    assert_eq!(unchanged, body(revised, "art/b.png"));
    let asset = pack.assets.remove("art/b.png").unwrap();
    pack.assets.insert("art/c.png".into(), asset);
    assert_ne!(
        unchanged,
        body(pack.encode_sealed(&key).unwrap(), "art/c.png")
    );
}
