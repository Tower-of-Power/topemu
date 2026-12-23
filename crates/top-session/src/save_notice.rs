// SPDX-License-Identifier: MPL-2.0
//! The message a session gives when it stops writing the cartridge save.

use top_host_api::{
    Effect, EffectKind, Message, MessageLevel, MessageTarget, MessageType, SourceId, Time,
};

/// A session that detached its save from the host says so with this effect.
/// The caller sends it once.
pub(crate) fn detached(time: Time) -> Effect {
    Effect {
        time,
        source: SourceId(0),
        ordinal: 0,
        kind: EffectKind::Message(Message {
            text: "The cartridge save is no longer written in this session. Progress is kept in savestates. Reopen the game to resume the saved file.".into(),
            duration_ms: 6_000,
            priority: 1,
            level: MessageLevel::Warn,
            target: MessageTarget::All,
            kind: MessageType::Notification,
            progress: -1,
        }),
    }
}
