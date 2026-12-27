// SPDX-License-Identifier: MPL-2.0
//! Snapshot the session's retained Maple and drive histories (DBG-05).
//! The board records the words at dispatch, before a later DMA or the
//! program can overwrite their buffers. See `top_dc::traffic` for timing.

use top_core::dc::{
    MapleHeader,
    traffic::{DriveCommand, Log, MapleEvent, MapleTransfer, Submission},
};
use top_host_api::{
    DC_MAX_LOG_ENTRIES, DcGdCommand, DcGdEvent, DcLog, DcMapleEvent, DcMapleHeader,
    DcMapleTransfer, DebugError, Time,
};

pub(super) fn configure<T>(log: &mut Log<T>, capacity: Option<usize>) -> Result<(), DebugError> {
    if capacity.is_some_and(|n| !(1..=DC_MAX_LOG_ENTRIES).contains(&n)) {
        return Err(DebugError::InvalidTarget);
    }
    log.reset(capacity.unwrap_or(0));
    Ok(())
}

pub(super) fn clear<T>(log: &mut Log<T>) -> Result<(), DebugError> {
    if log.capacity() == 0 {
        return Err(DebugError::Unavailable);
    }
    log.reset(log.capacity());
    Ok(())
}

pub(super) fn view<T, U>(log: &Log<T>, convert: impl Fn(&T) -> U) -> Option<DcLog<U>> {
    (log.capacity() != 0).then(|| DcLog {
        capacity: log.capacity(),
        dropped: log.dropped(),
        entries: log.entries().map(convert).collect(),
    })
}

fn header(raw: u32) -> DcMapleHeader {
    let h = MapleHeader::from_word(raw);
    DcMapleHeader {
        command: h.command,
        recipient: h.recipient.0,
        sender: h.sender.0,
        words: h.words,
    }
}

pub(super) fn maple(event: &MapleEvent) -> DcMapleEvent {
    let transfer = match &event.transfer {
        MapleTransfer::Request {
            header: raw,
            words,
            payload,
        } => DcMapleTransfer::Request {
            header: header(*raw),
            words: *words,
            payload: payload.as_deref().map(<[u32]>::to_vec),
        },
        MapleTransfer::Reply {
            header: raw,
            payload,
        } => DcMapleTransfer::Reply {
            header: header(*raw),
            payload: payload.to_vec(),
        },
        MapleTransfer::Timeout => DcMapleTransfer::Timeout,
    };
    DcMapleEvent {
        at: Time::dc(event.tick),
        port: event.port,
        address: event.address,
        reply: event.reply,
        transfer,
    }
}

pub(super) fn gdrom(event: &DriveCommand) -> DcGdEvent {
    DcGdEvent {
        at: Time::dc(event.tick),
        command: match event.command {
            Submission::Ata { opcode, accepted } => DcGdCommand::Ata { opcode, accepted },
            Submission::Packet(bytes) => DcGdCommand::Packet(bytes),
        },
        status: event.status,
        features: event.features,
        sector_count: event.sector_count,
        byte_count: event.byte_count,
    }
}
