//! `time`'s calendar: dates in UTC and the player's zone, and ISO 8601.

use balaur_script::Value::{Bool, Str};

use super::bs::{booted, field, one_script};

const DATES_BS: &str = r#"pub class Dates { node: Node, said: str, local_back: bool, ran: bool }

impl Dates {
    pub fn init() {
        let at = 1797172952.0;
        let d = time::utc_date(at);
        let back = time::from_date(d);
        let leap = time::utc_date(time::from_iso("2028-02-29").unwrap());
        let rolled = time::from_date(time::Date { year: 2026, month: 13, day: 1, weekday: 0, hour: 0, minute: 0, second: 0, offset: 0 });
        let zoned = time::from_iso("2026-12-13T15:42:32.5+01:00").unwrap();
        let bad = [time::from_iso("2026-02-30"), time::from_iso("2026-12-13T24:00:00Z"), time::from_iso("13 Dec 2026"), time::from_iso("2026-12-13T10:00:00Zx")];
        let nils = 0;
        for one in bad {
            if one == nil {
                nils += 1;
            }
        }
        self.said = "{d.year}-{d.month}-{d.day} {d.weekday} {d.hour}:{d.minute}:{d.second} {d.offset}|{back}|{time::iso(at)}|{leap.weekday} {leap.month}/{leap.day}|{time::iso(rolled)}|{zoned}|{nils}|{time::iso(-1.0)}";
        let here = time::date(at);
        self.local_back = here.offset == time::utc_offset(at) && time::from_date(here) == at;
        self.ran = true;
    }
}
"#;

#[test]
fn a_date_reads_and_writes_back_in_utc_in_the_players_zone_and_as_iso() {
    let dir = one_script("Dates", DATES_BS);
    let app = booted(dir.path());
    assert_eq!(
        field(&app, "Dates", "ran"),
        Some(Bool(true)),
        "the script ran"
    );
    assert_eq!(
        field(&app, "Dates", "said"),
        Some(Str(
            "2026-12-13 7 14:42:32 0|1797172952.0|2026-12-13T14:42:32Z|2 2/29|2027-01-01T00:00:00Z|1797172952.5|4|1969-12-31T23:59:59Z"
                .into()
        ))
    );
    assert_eq!(field(&app, "Dates", "local_back"), Some(Bool(true)));
}
