//! Bind a custom runtime to its project's export key.

use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::{env, fs, path::PathBuf};

fn main() {
    balaur_cfg::emit();
    println!("cargo:rerun-if-env-changed=BALAUR_PACK_KEY");
    println!("cargo:rerun-if-env-changed=BALAUR_TEMPLATE_LAYOUT");
    let code = match env::var_os("BALAUR_PACK_KEY") {
        None if std::env::var_os("BALAUR_TEMPLATE_LAYOUT").is_some() => stock(),
        None => "pub fn key() -> Option<Key> { None }".to_owned(),
        Some(text) => {
            let text = text.to_str().expect("invalid pack key").trim();
            assert!(
                text.len() == 128 && text.bytes().all(|b| b.is_ascii_hexdigit()),
                "pack key needs 128 hex digits"
            );
            let key: Vec<_> = (0..128)
                .step_by(2)
                .map(|i| {
                    u8::from_str_radix(&text[i..i + 2], 16).expect("key digits were validated")
                })
                .collect();
            let mut mask = [0u8; 64];
            getrandom::fill(&mut mask).expect("generating template mask");
            let masked: Vec<_> = key.iter().zip(mask).map(|(a, b)| a ^ b).collect();
            let fingerprint =
                Sha256::digest(&key)
                    .iter()
                    .fold(String::from("BALAUR-SEALED-1-"), |mut hex, b| {
                        let _ = write!(hex, "{b:02x}");
                        hex
                    });
            format!(
                "pub fn key()->Option<Key>{{std::hint::black_box(b\"{fingerprint}\");let mask=std::hint::black_box({mask:?});let masked:Key=std::hint::black_box({masked:?});Some(std::array::from_fn(|i|mask[i]^masked[i]))}}"
            )
        }
    };
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"))
            .join("template_key.rs"),
        code,
    )
    .expect("writing template key provider");
}

fn stock() -> String {
    let path =
        PathBuf::from(env::var_os("BALAUR_TEMPLATE_LAYOUT").expect("stock template layout path"));
    println!("cargo:rerun-if-changed={}", path.display());
    let data = fs::read(path).expect("reading runtime layout");
    let (a, b) = data.split_at(64);
    assert_eq!(b.len(), 64);
    let digest = Sha256::digest(a).to_vec();
    format!(
        r"
#[repr(align(128))]
struct Region<const N: usize>([u8;N]);
static LEFT: Region<64> = Region({a:?});
static RIGHT: Region<64> = Region({b:?});
static CHECK: Region<32> = Region({digest:?});
pub fn key() -> Option<Key> {{
    use sha2::{{Digest, Sha256}};
    let left = std::hint::black_box(&LEFT).0;
    let right = std::hint::black_box(&RIGHT).0;
    let expected = std::hint::black_box(&CHECK).0;
    if Sha256::digest(left)[..] == expected {{ return None; }}
    let key: Key = std::array::from_fn(|i| left[i]^right[i]);
    (Sha256::digest(key)[..] == expected).then_some(key)
}}"
    )
}
