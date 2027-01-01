//! Game Center: who is playing, achievements, leaderboards, and the four
//! items a server checks a player with.
//!
//! Calls are made from the frame loop, which is the main thread — GameKit
//! presents its own sheets and expects that. Completions come back on
//! whatever queue GameKit chose, so each block owns its own `Sender` clone
//! and the frame loop never reads one from two threads.

use std::sync::mpsc::Sender;

use balaur_platform::{Call, Period, PlatformEvent, Player, Scope, Score};
use block2::RcBlock;
use core::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSError, NSNotification, NSNotificationCenter, NSRange, NSString, NSURL,
};
use objc2_game_kit::{
    GKAchievement, GKLeaderboard, GKLeaderboardEntry, GKLeaderboardPlayerScope,
    GKLeaderboardTimeScope, GKLocalPlayer, GKPlayerAuthenticationDidChangeNotificationName,
};

use crate::queue::Waiters;
use crate::{AppleCall, AppleEvent};

pub(crate) fn platform_call(request: u64, call: &Call, report: &Sender<PlatformEvent>) {
    // Game Center and iCloud know a game by its bundle id; with none (a test
    // binary, a run from the shell) GameKit fails. The sign-in sheet needs none.
    if !matches!(call, Call::WebSignIn { .. }) && !bundled() {
        let _ = report.send(PlatformEvent::Unsupported {
            request,
            call: call.name().to_string(),
        });
        return;
    }
    // A Mac signed for a download has neither Game Center nor the store's
    // purchases: `unsupported`, so a game falls back to its own.
    if !crate::entitlement::serves(call) {
        let _ = report.send(PlatformEvent::Unsupported {
            request,
            call: call.name().to_string(),
        });
        return;
    }
    match call {
        Call::SignIn => sign_in(request, report),
        Call::Unlock { achievement } => report_achievement(request, achievement, 100.0, report),
        Call::Progress {
            achievement,
            percent,
        } => report_achievement(request, achievement, *percent, report),
        Call::SubmitScore { board, score } => submit_score(request, board, *score, report),
        Call::Scores {
            board,
            count,
            scope,
            period,
            start,
        } => scores(request, board, *count, *scope, *period, *start, report),
        Call::CloudRead { key } => crate::icloud::read(request, key, report),
        Call::CloudWrite { key, value } => crate::icloud::write(request, key, value, report),
        Call::Products { .. }
        | Call::Purchase { .. }
        | Call::FinishPurchase { .. }
        | Call::RestorePurchases
        | Call::Entitlements
        | Call::UnfinishedPurchases => crate::storekit::call(request, call, report),
        // Game Center has no presence, and answering `done` to a call that
        // did nothing is worse than saying so. Its proof of a player is
        // `apple.identity`'s four items, not one the portable verb carries.
        Call::SetPresence { .. } | Call::Identity => {
            let _ = report.send(PlatformEvent::Unsupported {
                request,
                call: call.name().to_string(),
            });
        }
        Call::WebSignIn { url, scheme } => {
            crate::websignin::open(request, url, scheme.as_deref(), report);
        }
    }
}

pub(crate) fn apple_call(request: u64, call: &AppleCall, report: &Sender<AppleEvent>) {
    match call {
        AppleCall::Identity => identity(request, report),
        AppleCall::SignIn => crate::signin::sign_in(request, report),
        AppleCall::CredentialState { user } => {
            crate::signin::credential_state(request, user, report);
        }
        AppleCall::Dashboard { state } => crate::ui::show_dashboard(request, *state, report),
    }
}

/// The `sign_in` calls GameKit's handler has not answered. Setting a handler
/// replaces the one before, so the answer the last one hears is every
/// waiting call's.
static SIGNING_IN: Waiters = Waiters::new();

/// Sign the local player in. With nobody signed in, GameKit hands the handler
/// its sign-in sheet, which goes up over the game: the root view controller's
/// topmost on iOS, the key window on a Mac. The handler is called again once
/// the player signs in or closes the sheet, and that is the answer.
fn sign_in(request: u64, report: &Sender<PlatformEvent>) {
    watch_authentication();
    let player = unsafe { GKLocalPlayer::localPlayer() };
    if unsafe { player.isAuthenticated() } {
        let _ = report.send(signed_in(request, &player));
        return;
    }
    SIGNING_IN.wait(request, report);
    let handler = RcBlock::new(move |sheet: *mut AnyObject, error: *mut NSError| {
        let player = unsafe { GKLocalPlayer::localPlayer() };
        let failed = |message: String| {
            move |request| PlatformEvent::Failed {
                request,
                message: message.clone(),
            }
        };
        if unsafe { player.isAuthenticated() } {
            SIGNING_IN.answer(|request| signed_in(request, &player));
        } else if let Some(error) = unsafe { error.as_ref() } {
            SIGNING_IN.answer(failed(describe(error)));
        } else if sheet.is_null() {
            SIGNING_IN.answer(failed("Game Center has no signed-in player".into()));
        } else if !crate::ui::present(sheet) {
            SIGNING_IN.answer(failed(
                "no window to present Game Center's sign-in sheet over".into(),
            ));
        }
        // Otherwise the sheet is up, and the player's answer is GameKit's
        // next call of this handler.
    });
    // Raw, because the typed binding takes the platform's own view-controller
    // type and so needs AppKit on macOS and UIKit on iOS; the block's ABI is
    // the same either way and the controller is not used.
    unsafe {
        let _: () = msg_send![&player, setAuthenticateHandler: &*handler];
    }
}

/// Hear about the player signing in or out while the game runs — in the OS's
/// own settings, or on another device. Installed on the first sign-in, so a
/// game that never asks never listens.
///
/// The answers arrive under request 0, which no call is ever given:
/// `Engine::next_token` starts at 1.
fn watch_authentication() {
    if WATCHING.replace(true) {
        return;
    }
    let changed = RcBlock::new(move |_note: NonNull<NSNotification>| {
        let player = unsafe { GKLocalPlayer::localPlayer() };
        let event = if unsafe { player.isAuthenticated() } {
            signed_in(0, &player)
        } else {
            PlatformEvent::SignedOut { request: 0 }
        };
        crate::queue::push_store(event);
    });
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(GKPlayerAuthenticationDidChangeNotificationName),
            None,
            None,
            &changed,
        )
    };
    OBSERVER.with_borrow_mut(|held| *held = Some(token));
}

/// Hear about invites the player accepts and matches they ask Game Center
/// for, through a listener on the local player. Installed on the first ask.
pub(crate) fn watch_invites() -> bool {
    if INVITES.with_borrow(Option::is_some) {
        return true;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let listener = Invites::new(mtm);
    unsafe {
        let player = GKLocalPlayer::localPlayer();
        let _: () = msg_send![&player, registerListener: &*listener];
    }
    INVITES.with_borrow_mut(|held| *held = Some(listener));
    true
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class does
    // not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BalaurInviteListener"]
    struct Invites;

    unsafe impl NSObjectProtocol for Invites {}

    impl Invites {
        /// `GKInviteEventListener`, declared informally: GameKit sends a
        /// listener only the selectors it answers.
        #[unsafe(method(player:didAcceptInvite:))]
        fn accepted(&self, _player: *mut AnyObject, invite: *mut AnyObject) {
            let sender: *mut AnyObject = unsafe { invite.as_ref() }
                .map_or(std::ptr::null_mut(), |invite| unsafe { msg_send![invite, sender] });
            let (player, name) = who(sender);
            crate::queue::push_apple(AppleEvent::InviteAccepted { player, name });
        }

        #[unsafe(method(player:didRequestMatchWithRecipients:))]
        fn requested(&self, _player: *mut AnyObject, recipients: *mut NSArray<AnyObject>) {
            let players = unsafe { recipients.as_ref() }.map_or_else(Vec::new, |list| {
                (0..list.count())
                    .map(|at| who(Retained::as_ptr(&list.objectAtIndex(at)).cast_mut()).0)
                    .collect()
            });
            crate::queue::push_apple(AppleEvent::MatchRequested { players });
        }
    }
);

impl Invites {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

/// A Game Center player's id and the name they show.
fn who(player: *mut AnyObject) -> (String, String) {
    let Some(player) = (unsafe { player.as_ref() }) else {
        return (String::new(), String::new());
    };
    let text = |value: Option<Retained<NSString>>| value.map(|v| v.to_string()).unwrap_or_default();
    (
        text(unsafe { msg_send![player, gamePlayerID] }),
        text(unsafe { msg_send![player, displayName] }),
    )
}

thread_local! {
    static WATCHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INVITES: std::cell::RefCell<Option<Retained<Invites>>> =
        const { std::cell::RefCell::new(None) };
    /// The notification centre keeps its own reference; this one is ours, so
    /// the observation can be named and, one day, removed.
    static OBSERVER: std::cell::RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
        const { std::cell::RefCell::new(None) };
}

fn signed_in(request: u64, player: &GKLocalPlayer) -> PlatformEvent {
    PlatformEvent::SignedIn {
        request,
        player: Player {
            id: unsafe { player.gamePlayerID() }.to_string(),
            alias: unsafe { player.alias() }.to_string(),
        },
    }
}

fn report_achievement(request: u64, id: &str, percent: f64, report: &Sender<PlatformEvent>) {
    let call = if percent >= 100.0 {
        "unlock"
    } else {
        "progress"
    };
    let achievement = unsafe {
        GKAchievement::initWithIdentifier(GKAchievement::alloc(), &NSString::from_str(id))
    };
    unsafe {
        achievement.setPercentComplete(percent.clamp(0.0, 100.0));
        achievement.setShowsCompletionBanner(true);
    }
    let list = NSArray::from_retained_slice(&[achievement]);
    let report = report.clone();
    let done = RcBlock::new(move |error: *mut NSError| {
        let _ = report.send(finished(request, call, error));
    });
    unsafe {
        GKAchievement::reportAchievements_withCompletionHandler(&list, Some(&done));
    }
}

fn submit_score(request: u64, board: &str, score: i64, report: &Sender<PlatformEvent>) {
    let player = unsafe { GKLocalPlayer::localPlayer() };
    let boards = NSArray::from_retained_slice(&[NSString::from_str(board)]);
    let report = report.clone();
    let done = RcBlock::new(move |error: *mut NSError| {
        let _ = report.send(finished(request, "submit_score", error));
    });
    unsafe {
        GKLeaderboard::submitScore_context_player_leaderboardIDs_completionHandler(
            isize::try_from(score).unwrap_or(isize::MAX),
            0,
            &player,
            &boards,
            &done,
        );
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "a leaderboard read is this many knobs"
)]
fn scores(
    request: u64,
    board: &str,
    count: u32,
    scope: Scope,
    period: Period,
    start: u32,
    report: &Sender<PlatformEvent>,
) {
    let ids = NSArray::from_retained_slice(&[NSString::from_str(board)]);
    let report = report.clone();
    let wanted = board.to_string();
    let loaded = RcBlock::new(
        move |boards: *mut NSArray<GKLeaderboard>, error: *mut NSError| {
            if let Some(error) = unsafe { error.as_ref() } {
                let _ = report.send(PlatformEvent::Failed {
                    request,
                    message: describe(error),
                });
                return;
            }
            let found = unsafe { boards.as_ref() }.and_then(NSArray::firstObject);
            let Some(board) = found else {
                let _ = report.send(PlatformEvent::Failed {
                    request,
                    message: format!("no leaderboard {wanted}"),
                });
                return;
            };
            let report = report.clone();
            let wanted = wanted.clone();
            let entries = RcBlock::new(
                move |_local: *mut GKLeaderboardEntry,
                      rows: *mut NSArray<GKLeaderboardEntry>,
                      _total: isize,
                      error: *mut NSError| {
                    let event = if let Some(error) = unsafe { error.as_ref() } {
                        PlatformEvent::Failed {
                            request,
                            message: describe(error),
                        }
                    } else {
                        PlatformEvent::Scores {
                            request,
                            board: wanted.clone(),
                            entries: unsafe { rows.as_ref() }
                                .map(read_entries)
                                .unwrap_or_default(),
                        }
                    };
                    let _ = report.send(event);
                },
            );
            unsafe {
                board.loadEntriesForPlayerScope_timeScope_range_completionHandler(
                    match scope {
                        Scope::Friends => GKLeaderboardPlayerScope::FriendsOnly,
                        Scope::Global => GKLeaderboardPlayerScope::Global,
                    },
                    match period {
                        Period::Today => GKLeaderboardTimeScope::Today,
                        Period::Week => GKLeaderboardTimeScope::Week,
                        Period::AllTime => GKLeaderboardTimeScope::AllTime,
                    },
                    // Ranks start at 1, and GameKit refuses a range of none.
                    NSRange::new(start.max(1) as usize, count.max(1) as usize),
                    &entries,
                );
            }
        },
    );
    unsafe {
        GKLeaderboard::loadLeaderboardsWithIDs_completionHandler(Some(&ids), &loaded);
    }
}

fn read_entries(rows: &NSArray<GKLeaderboardEntry>) -> Vec<Score> {
    // By index rather than `iter`, which needs the NSEnumerator feature for
    // nothing this loop cannot do.
    (0..rows.count())
        .map(|at| {
            let entry = rows.objectAtIndex(at);
            let player = unsafe { entry.player() };
            Score {
                player: unsafe { player.gamePlayerID() }.to_string(),
                alias: unsafe { player.alias() }.to_string(),
                rank: unsafe { entry.rank() } as i64,
                score: unsafe { entry.score() } as i64,
            }
        })
        .collect()
}

fn identity(request: u64, report: &Sender<AppleEvent>) {
    let player = unsafe { GKLocalPlayer::localPlayer() };
    if !unsafe { player.isAuthenticated() } {
        let _ = report.send(AppleEvent::Failed {
            request,
            message: "Game Center has no signed-in player to vouch for".into(),
        });
        return;
    }
    let id = unsafe { player.gamePlayerID() }.to_string();
    let report = report.clone();
    let fetched = RcBlock::new(
        move |url: *mut NSURL,
              signature: *mut objc2_foundation::NSData,
              salt: *mut objc2_foundation::NSData,
              timestamp: u64,
              error: *mut NSError| {
            let event = if let Some(error) = unsafe { error.as_ref() } {
                AppleEvent::Failed {
                    request,
                    message: describe(error),
                }
            } else {
                AppleEvent::Identity {
                    request,
                    player: id.clone(),
                    url: unsafe { url.as_ref() }
                        .and_then(NSURL::absoluteString)
                        .map(|url| url.to_string())
                        .unwrap_or_default(),
                    // Base64 rather than bytes: what these are for is a JSON
                    // post to the server that checks them.
                    signature: base64(signature),
                    salt: base64(salt),
                    timestamp,
                }
            };
            let _ = report.send(event);
        },
    );
    unsafe {
        player.fetchItemsForIdentityVerificationSignature(Some(&fetched));
    }
}

fn base64(data: *mut objc2_foundation::NSData) -> String {
    unsafe { data.as_ref() }.map_or_else(String::new, |data| {
        data.base64EncodedStringWithOptions(objc2_foundation::NSDataBase64EncodingOptions(0))
            .to_string()
    })
}

fn finished(request: u64, call: &'static str, error: *mut NSError) -> PlatformEvent {
    unsafe { error.as_ref() }.map_or_else(
        || PlatformEvent::Done {
            request,
            call: call.to_string(),
        },
        |error| PlatformEvent::Failed {
            request,
            message: describe(error),
        },
    )
}

fn describe(error: &NSError) -> String {
    error.localizedDescription().to_string()
}

/// Whether this process runs from an app bundle with an identifier, which
/// Game Center and iCloud need.
pub(crate) fn bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}
