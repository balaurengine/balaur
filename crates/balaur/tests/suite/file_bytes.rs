//! `fs::read_bytes` and `fs::write_bytes`, and `append` on a write.

use balaur_script::Value::{Bool, Int, Str};

use super::bs::{booted, field, one_script};

const SAVER_BS: &str = r#"pub class Saver { node: Node, back: [int], added: str, missing: bool, size: int, ran: bool }

impl Saver {
    pub fn init() {
        let data = encoding::pack([0, 255, 16, 128]);
        fs::write_bytes("saves/raw.bin", data, nil);
        fs::write_bytes("saves/raw.bin", encoding::pack([7]), fs::WriteOptions { append: true });
        self.back = fs::read_bytes("saves/raw.bin").unwrap().to_list();
        fs::write("saves/log.txt", "a", nil);
        fs::write("saves/log.txt", "b", fs::WriteOptions { append: true, cached: true });
        self.added = fs::read("saves/log.txt").or("");
        self.missing = fs::read_bytes("saves/none.bin") == nil;
        self.node.call("later", 0);
    }

    pub async fn later(_unused: int) {
        await task::wait(fs::write_bytes_async("saves/later.bin", encoding::pack([1, 2, 3]), nil));
        let read = await task::wait(fs::read_bytes_async("saves/later.bin"));
        self.size = read.as_bytes().len();
        self.ran = true;
    }
}
"#;

#[test]
fn bytes_written_read_back_as_they_are_and_an_append_adds_to_the_end() {
    let dir = one_script("Saver", SAVER_BS);
    let mut app = booted(dir.path());
    for _ in 0..2000 {
        if field(&app, "Saver", "ran") == Some(Bool(true)) {
            break;
        }
        app.tick(1.0 / 60.0);
        // The async half's file work runs on a worker.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        field(&app, "Saver", "ran"),
        Some(Bool(true)),
        "the async half never finished"
    );
    assert_eq!(
        field(&app, "Saver", "back"),
        Some(balaur_script::Value::List(
            [0, 255, 16, 128, 7].map(Int).to_vec()
        ))
    );
    assert_eq!(field(&app, "Saver", "added"), Some(Str("ab".into())));
    assert_eq!(field(&app, "Saver", "missing"), Some(Bool(true)));
    assert_eq!(field(&app, "Saver", "size"), Some(Int(3)));
    assert_eq!(
        std::fs::read(dir.path().join("saves/raw.bin")).unwrap(),
        [0, 255, 16, 128, 7]
    );
}
