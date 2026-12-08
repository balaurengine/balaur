//! A platform event and an answered player as the values a script reads.

use super::{
    ALIAS, CALL, ID, IDENTITY, KIND, PLAYER, PlatformEvent, Player, PushToken, REQUEST, URL, Value,
    id_value, k, kind,
};

/// The player a `signed_in` map names, `player` or its own `id` and `alias`.
pub(crate) fn answered_player(answer: &serde_json::Value) -> Option<Player> {
    let who = answer
        .get(PLAYER)
        .filter(|p| p.is_object())
        .unwrap_or(answer);
    let field = |key: &str| {
        who.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    Some(Player {
        id: field(ID)?,
        alias: field(ALIAS).unwrap_or_default(),
    })
}

pub(crate) fn player_value(player: &Player) -> Value {
    Value::Map(vec![
        (ID.into(), Value::Str(player.id.clone())),
        (ALIAS.into(), Value::Str(player.alias.clone())),
    ])
}

pub(crate) fn event_value(event: PlatformEvent) -> Value {
    let mut pairs = vec![(REQUEST.into(), id_value(event.request()))];
    match event {
        PlatformEvent::SignedIn { player, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::SIGNED_IN.into())));
            pairs.push((PLAYER.into(), player_value(&player)));
            pairs.push((ID.into(), Value::Str(player.id)));
            pairs.push((ALIAS.into(), Value::Str(player.alias)));
        }
        PlatformEvent::SignedOut { .. } => {
            pairs.push((KIND.into(), Value::Str(kind::SIGNED_OUT.into())));
        }
        PlatformEvent::Done { call, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::DONE.into())));
            pairs.push((CALL.into(), Value::Str(call)));
        }
        PlatformEvent::Scores { board, entries, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::SCORES.into())));
            pairs.push(("board".into(), Value::Str(board)));
            pairs.push((
                "entries".into(),
                Value::List(
                    entries
                        .into_iter()
                        .map(|entry| {
                            Value::Map(vec![
                                (PLAYER.into(), Value::Str(entry.player)),
                                (ALIAS.into(), Value::Str(entry.alias)),
                                ("rank".into(), Value::Int(entry.rank)),
                                ("score".into(), Value::Int(entry.score)),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
        PlatformEvent::Read { key, value, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::READ.into())));
            pairs.push(("key".into(), Value::Str(key)));
            pairs.push(("value".into(), value.map_or(Value::Nil, Value::text)));
        }
        PlatformEvent::Failed { message, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::ERROR.into())));
            pairs.push(("error".into(), Value::Str(message)));
        }
        PlatformEvent::Unsupported { call, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::UNSUPPORTED.into())));
            pairs.push((CALL.into(), Value::Str(call)));
        }
        PlatformEvent::WebSignIn { url, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::WEB_SIGN_IN.into())));
            pairs.push((URL.into(), Value::Str(url)));
        }
        PlatformEvent::Cancelled { .. } => {
            pairs.push((KIND.into(), Value::Str(kind::CANCELLED.into())));
        }
        PlatformEvent::Answer { answer, .. } => {
            if let Ok(Value::Map(fields)) = balaur_core::engine_api::from_json(&answer) {
                pairs.extend(fields.into_iter().filter(|(key, _)| key != REQUEST));
            }
        }
        PlatformEvent::Identity { proof, .. } => {
            pairs.push((KIND.into(), Value::Str(IDENTITY.into())));
            if let Ok(Value::Map(fields)) = balaur_core::engine_api::from_json(&proof) {
                pairs.extend(
                    fields
                        .into_iter()
                        .filter(|(key, _)| key != REQUEST && key != KIND),
                );
            }
        }
        device => device_value(device, &mut pairs),
    }
    Value::Map(pairs)
}

/// What the OS's answers and arrivals carry. Split from [`event_value`]
/// under `MAX_FN_LINES`.
fn device_value(event: PlatformEvent, pairs: &mut Vec<(String, Value)>) {
    let json =
        |data: &serde_json::Value| balaur_core::engine_api::from_json(data).unwrap_or(Value::Nil);
    match event {
        PlatformEvent::Notifications { allowed, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::NOTIFICATIONS.into())));
            pairs.push((k::ALLOWED.into(), Value::Bool(allowed)));
        }
        PlatformEvent::Scheduled { id, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::SCHEDULED.into())));
            pairs.push((ID.into(), Value::Str(id)));
        }
        PlatformEvent::NotificationOpened { id, data } => {
            pairs.push((KIND.into(), Value::Str(kind::NOTIFICATION_OPENED.into())));
            pairs.push((ID.into(), Value::Str(id)));
            pairs.push((k::DATA.into(), json(&data)));
        }
        PlatformEvent::NotificationReceived {
            id,
            title,
            body,
            data,
        } => {
            pairs.push((KIND.into(), Value::Str(kind::NOTIFICATION_RECEIVED.into())));
            pairs.push((ID.into(), Value::Str(id)));
            pairs.push((k::TITLE.into(), Value::Str(title)));
            pairs.push((k::BODY.into(), Value::Str(body)));
            pairs.push((k::DATA.into(), json(&data)));
        }
        PlatformEvent::Shared { target, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::SHARED.into())));
            pairs.push((k::TARGET.into(), Value::Str(target)));
        }
        PlatformEvent::Picked {
            bytes, media_type, ..
        } => {
            pairs.push((KIND.into(), Value::Str(kind::PICKED.into())));
            pairs.push((k::BYTES.into(), Value::Bytes(bytes)));
            pairs.push((k::TYPE.into(), Value::Str(media_type)));
        }
        PlatformEvent::UrlOpened { url } => {
            pairs.push((KIND.into(), Value::Str(kind::URL_OPENED.into())));
            pairs.push((URL.into(), Value::Str(url)));
        }
        push => push_value(push, pairs),
    }
}

/// What a push answer or arrival carries: a token's three fields as Gamend
/// takes them, or a push's own. Split from [`device_value`] under
/// `MAX_FN_LINES`.
fn push_value(event: PlatformEvent, pairs: &mut Vec<(String, Value)>) {
    let token_fields = |pairs: &mut Vec<(String, Value)>, token: PushToken| {
        pairs.push((k::TOKEN.into(), Value::Str(token.token)));
        pairs.push((k::PROVIDER.into(), Value::Str(token.provider)));
        pairs.push((k::PLATFORM.into(), Value::Str(token.platform)));
    };
    match event {
        PlatformEvent::PushRegistered { token, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::PUSH_REGISTERED.into())));
            token_fields(pairs, token);
        }
        PlatformEvent::PushTokenChanged { token } => {
            pairs.push((KIND.into(), Value::Str(kind::PUSH_TOKEN_CHANGED.into())));
            token_fields(pairs, token);
        }
        PlatformEvent::PushFailed { message, .. } => {
            pairs.push((KIND.into(), Value::Str(kind::PUSH_FAILED.into())));
            pairs.push((kind::ERROR.into(), Value::Str(message)));
        }
        PlatformEvent::PushReceived {
            id,
            title,
            body,
            data,
        } => {
            pairs.push((KIND.into(), Value::Str(kind::PUSH_RECEIVED.into())));
            pairs.push((ID.into(), Value::Str(id)));
            pairs.push((k::TITLE.into(), Value::Str(title)));
            pairs.push((k::BODY.into(), Value::Str(body)));
            let data = balaur_core::engine_api::from_json(&data).unwrap_or(Value::Nil);
            pairs.push((k::DATA.into(), data));
        }
        _ => {}
    }
}
