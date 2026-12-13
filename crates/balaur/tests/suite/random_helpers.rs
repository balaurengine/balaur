//! `random::order` and `random::weighted`, drawn from the engine stream.

use balaur_script::Value::{Bool, Int};

use super::bs::{booted, field, one_script};

const DEALER_BS: &str = r"pub class Dealer { node: Node, whole: bool, same: bool, moved: bool, skipped: bool, none: int, heavy: int, ran: bool }

impl Dealer {
    pub fn init() {
        random::seed(7);
        let first = random::order(10);
        random::seed(7);
        let again = random::order(10);
        self.same = first == again;
        let seen: [bool] = [false, false, false, false, false, false, false, false, false, false];
        for index in first {
            seen[index] = true;
        }
        let all = true;
        for one in seen {
            all = all && one;
        }
        self.whole = first.len() == 10 && all;
        self.moved = first != [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        self.skipped = true;
        let draws = 0;
        while draws < 200 {
            draws += 1;
            let picked = random::weighted([0.0, 1.0, -2.0, 3.0]);
            if picked != 1 && picked != 3 {
                self.skipped = false;
            }
            if picked == 3 {
                self.heavy += 1;
            }
        }
        self.none = random::weighted([0.0, -1.0]);
        self.ran = true;
    }
}
";

#[test]
fn an_order_holds_every_index_once_and_repeats_from_the_same_seed() {
    let dir = one_script("Dealer", DEALER_BS);
    let app = booted(dir.path());
    assert_eq!(
        field(&app, "Dealer", "ran"),
        Some(Bool(true)),
        "the script ran"
    );
    assert_eq!(field(&app, "Dealer", "whole"), Some(Bool(true)));
    assert_eq!(field(&app, "Dealer", "same"), Some(Bool(true)));
    assert_eq!(field(&app, "Dealer", "moved"), Some(Bool(true)));
}

#[test]
fn a_weighted_pick_draws_only_weights_above_zero_and_by_their_share() {
    let dir = one_script("Dealer", DEALER_BS);
    let app = booted(dir.path());
    assert_eq!(field(&app, "Dealer", "skipped"), Some(Bool(true)));
    assert_eq!(field(&app, "Dealer", "none"), Some(Int(-1)));
    let Some(Int(heavy)) = field(&app, "Dealer", "heavy") else {
        panic!("a count");
    };
    // Three in four of 200 draws: far outside this is a broken weighting.
    assert!((120..=180).contains(&heavy), "{heavy} of 200");
}
