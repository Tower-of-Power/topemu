// SPDX-License-Identifier: MPL-2.0
use super::{Pending, Running};
use std::sync::{
    Arc, Weak,
    mpsc::{Receiver, TryRecvError},
};
use top_host_api::observe::ObservationPacket;

#[derive(Default)]
pub(super) struct Reader {
    pending: Option<Receiver<Option<top_runtime::EventPacket>>>,
    packet: Option<top_runtime::EventPacket>,
}

impl Reader {
    pub(super) fn latest(&self) -> Option<Arc<ObservationPacket>> {
        self.packet.as_ref().and_then(Weak::upgrade)
    }
}

pub(super) fn unavailable(game: &Running, integrity: bool) -> Option<&'static str> {
    if integrity {
        Some("Capture suspended in integrity mode.")
    } else if game.ngcd {
        Some("Event viewer unavailable for Neo Geo CD sessions.")
    } else if game
        .cd
        .as_ref()
        .is_some_and(|cd| cd.reading.kind != top_ui::shell::DiscKind::Fds)
    {
        Some("Event viewer unavailable for Mega CD sessions")
    } else if game.is_pbc() {
        Some("Event viewer unavailable for the Power Base Converter.")
    } else if game.family != top_content::Family::MegaDrive {
        Some("Event viewer requires a Mega Drive session")
    } else {
        None
    }
}

pub(super) fn refresh(game: &mut Running, open: bool, status: &top_runtime::Status) -> bool {
    let capture = open && unavailable(game, status.integrity).is_none();
    if capture != game.event_feed.is_some() {
        let Ok(tag) = game.core.send(top_runtime::Command::CaptureEvents(
            capture.then_some(game.id.0),
        )) else {
            return false;
        };
        game.pending.insert(tag, Pending::Events);
        game.event_feed = capture.then(Reader::default);
        return true;
    }
    let Some(feed) = &mut game.event_feed else {
        return false;
    };
    if let Some(reader) = &feed.pending {
        match reader.try_recv() {
            Ok(packet) => {
                feed.packet = packet;
                feed.pending = None;
                return true;
            }
            Err(TryRecvError::Disconnected) => {}
            Err(TryRecvError::Empty) => return false,
        }
        feed.pending = None;
    }
    let current = feed.latest().map(|p| {
        let h = &p.header;
        (h.epoch, h.generation, h.revision)
    });
    if status
        .event_version
        .is_some_and(|v| v.2 > 0 && Some(v) != current)
    {
        feed.pending = game.core.runtime.read_events().ok();
    }
    false
}
