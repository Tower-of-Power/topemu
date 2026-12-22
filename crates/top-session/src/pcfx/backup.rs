// SPDX-License-Identifier: MPL-2.0
use alloc::{format, vec::Vec};

use top_core::pcfx::PcfxSaveStore;
use top_host_api::{
    Effect, EffectKind, Message, MessageLevel, MessageTarget, MessageType, SourceId,
};

use super::PcfxSession;
use crate::WriteAck;

impl PcfxSession {
    /// Last acknowledged machine write generation of a fitted backup store.
    #[must_use]
    pub fn persisted_backup_generation(&self, store: PcfxSaveStore) -> Option<u64> {
        self.backups.persisted_generation(store)
    }

    /// Take an immutable confirmed image and its acknowledgement ID.
    pub fn take_backup_write(&mut self, store: PcfxSaveStore) -> Option<(u64, Vec<u8>)> {
        self.backups.offer(store)
    }

    /// Acknowledge one offer. Stale IDs leave the current offer untouched.
    pub fn acknowledge_backup_write(
        &mut self,
        store: PcfxSaveStore,
        id: u64,
        ack: WriteAck,
    ) -> bool {
        self.backups.acknowledge(store, id, ack)
    }

    /// Disable one shared writer for this session after a host storage failure
    /// at startup or a generation conflict.
    pub fn detach_backup(&mut self, store: PcfxSaveStore) {
        self.backups.detach(store);
    }

    /// Notify the frontend that a fitted store became private.
    pub fn take_backup_notice(&mut self) -> Option<Effect> {
        let name = match self.backups.take_notice()? {
            PcfxSaveStore::Internal => "PC-FX internal backup RAM",
            PcfxSaveStore::FxBmp => "PC-FX FX-BMP card",
        };
        Some(Effect {
            time: self.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: format!(
                    "{name} is private to this session. Its progress is kept in savestates."
                ),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }
}
