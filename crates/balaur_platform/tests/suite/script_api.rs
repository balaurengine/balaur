//! The platform bindings called the way a game calls them: from a script,
//! through `balaur::standard_app` — the same wiring a shipped game boots.
//!
//! No store answers here, which is the case worth proving: a script written
//! against `platform.*` has to keep running on a machine that has none. On a
//! Mac the build carries Apple's, and a test binary, which has no bundle id,
//! is one Game Center does not know.

use balaur_testkit::run_until;

/// What `platform.backend` names: Apple's store on Apple, none elsewhere.
const STORE: &str = if cfg!(target_vendor = "apple") {
    "apple"
} else {
    "none"
};

#[test]
fn a_script_awaits_one_call_after_another() {
    run_until(
        r#"
pub class Scenario { node: Node }
impl Scenario {
    pub async fn init() {
        let store = platform::backend();
        let r = await task::wait(platform::sign_in());
        let kind = r["kind"];
        log::info("platform-await {store} {kind}");
        let e = await task::wait(platform::unlock("first_blood"));
        let kind = e["kind"];
        let call = e["call"];
        log::info("platform-second {kind} {call}");
    }
}
"#,
        &[
            format!("platform-await {STORE} unsupported").as_str(),
            "platform-second unsupported unlock",
        ],
    );
}

#[test]
fn a_script_reads_the_player_before_a_sign_in_has_landed() {
    run_until(
        r#"
pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let store: str = platform::backend();
        let player: platform::Player? = platform::player();
        log::info("platform-empty {store} {player == nil}");
    }
}
"#,
        &[format!("platform-empty {STORE} true").as_str()],
    );
}

#[test]
fn every_call_answers_an_id_to_await_and_a_row_reads_as_its_record() {
    run_until(
        r#"
pub class Scenario { node: Node }
impl Scenario {
    pub async fn init() {
        let options = platform::ScoresOptions { count: 5, start: 1, scope: "friends", period: "week" };
        let presence = await task::wait(platform::set_presence("in the caves"));
        let progress = await task::wait(platform::progress("first_blood", 50.0));
        let score = await task::wait(platform::submit_score("arena", 12));
        let some = await task::wait(platform::scores("arena", options));
        let read = await task::wait(platform::cloud_read("slot"));
        let write = await task::wait(platform::cloud_write("slot", "saved"));
        let said: [any] = [presence, progress, score, some, read, write];
        for answer in said {
            log::info("platform-call {answer["call"].text()} {answer["kind"].text()}");
        }
        let rows: any = [{ "player": "p", "alias": "ada", "rank": 1, "score": 9 }];
        let scores: [platform::Score] = rows;
        log::info("platform-row {scores[0].alias} {scores[0].rank}");
    }
}
"#,
        &[
            "platform-call set_presence unsupported",
            "platform-call progress unsupported",
            "platform-call submit_score unsupported",
            "platform-call scores unsupported",
            "platform-call cloud_read unsupported",
            "platform-call cloud_write unsupported",
            "platform-row ada 1",
        ],
    );
}

#[test]
fn a_script_buys_through_the_portable_verbs_and_reads_their_records() {
    run_until(
        r#"
pub class Scenario { node: Node }
impl Scenario {
    pub async fn init() {
        let finish = platform::FinishPurchaseOptions { consume: true };
        let products = await task::wait(platform::products(["gold"]));
        let bought = await task::wait(platform::purchase("gold"));
        let finished = await task::wait(platform::finish_purchase("t1", finish));
        let restored = await task::wait(platform::restore_purchases());
        let owned = await task::wait(platform::entitlements());
        let unfinished = await task::wait(platform::unfinished_purchases());
        let said: [any] = [products, bought, finished, restored, owned, unfinished];
        for answer in said {
            log::info("platform-buy {answer["call"].text()} {answer["kind"].text()}");
        }
        let rows: any = [{ "id": "t1", "product": "gold", "purchased_at": 1.0, "quantity": 1, "revoked": false, "token": "jws", "verified": true }];
        let items: [platform::Transaction] = rows;
        log::info("platform-owned {items[0].product} {items[0].token}");
        log::info("platform-purchases {platform::is_available(platform::SERVICE_PURCHASES)} {platform::is_available(platform::SERVICE_STORE)}");
    }
}
"#,
        &[
            "platform-buy products unsupported",
            "platform-buy purchase unsupported",
            "platform-buy finish_purchase unsupported",
            "platform-buy restore_purchases unsupported",
            "platform-buy entitlements unsupported",
            "platform-buy unfinished_purchases unsupported",
            "platform-owned gold jws",
            "platform-purchases false false",
        ],
    );
}
