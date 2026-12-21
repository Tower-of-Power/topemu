// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_core::nes::FdsBoard;

use super::NesSession;
use crate::WriteAck;

/// Battery RAM or a base-bound FDS delta staged from a confirmed field.
pub struct NesSaveWrite {
    id: u64,
    bytes: Vec<u8>,
}

impl NesSaveWrite {
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

struct DiskSave {
    serial: u64,
    detached: bool,
}

pub(super) struct Saves {
    disk: Option<DiskSave>,
    opening: Option<Vec<u8>>,
    pub(super) confirmed: Option<Vec<u8>>,
    queued: Option<NesSaveWrite>,
    in_flight: Option<NesSaveWrite>,
    next_id: u64,
}

impl Saves {
    pub(super) fn new(initial: Option<&[u8]>) -> Self {
        let confirmed = initial.map(<[u8]>::to_vec);
        Self {
            disk: None,
            opening: confirmed.clone(),
            confirmed,
            queued: None,
            in_flight: None,
            next_id: 0,
        }
    }

    pub(super) fn with_disk(board: &FdsBoard, at_boot: bool) -> Self {
        let mut saves = Self::new(None);
        saves.disk = Some(DiskSave {
            serial: board.write_serial(),
            detached: !at_boot,
        });
        if at_boot {
            saves.confirmed = board.export_delta();
        }
        saves
    }

    pub(super) fn reset_disk(&mut self, board: Option<&FdsBoard>) {
        if let Some((disk, board)) = self.disk.as_mut().zip(board) {
            disk.serial = board.write_serial();
            disk.detached = board.export_delta() != self.confirmed;
        }
    }

    pub(super) fn finish_disk(&mut self, board: Option<&FdsBoard>, confirmed: bool) {
        let Some((disk, board)) = self.disk.as_mut().zip(board) else {
            return;
        };
        let serial = board.write_serial();
        if disk.detached || serial == disk.serial {
            return;
        }
        disk.serial = serial;
        let delta = board.export_delta();
        if delta == self.confirmed {
            return;
        }
        if !confirmed {
            // A later retained write must not carry changes from an observed field.
            disk.detached = true;
        } else if let Some(bytes) = delta {
            self.confirmed = Some(bytes.clone());
            self.enqueue(bytes);
        }
    }

    fn enqueue(&mut self, bytes: Vec<u8>) {
        self.next_id = self.next_id.wrapping_add(1);
        self.queued = Some(NesSaveWrite {
            id: self.next_id,
            bytes,
        });
    }

    pub(super) fn reset_field(&mut self, bytes: Option<&[u8]>) {
        if let Some((opening, bytes)) = self.opening.as_mut().zip(bytes) {
            opening.copy_from_slice(bytes);
        }
    }

    pub(super) fn finish_field(&mut self, bytes: Option<&[u8]>, confirm: bool) {
        if let Some((confirmed, (opening, bytes))) = self
            .confirmed
            .as_mut()
            .zip(self.opening.as_mut().zip(bytes))
        {
            if confirm {
                // Commit only bytes changed by this field. A restored or
                // observed field's baseline has no durable-write authority.
                let mut changed = false;
                for (durable, (&before, &after)) in
                    confirmed.iter_mut().zip(opening.iter().zip(bytes))
                {
                    if before != after && *durable != after {
                        *durable = after;
                        changed = true;
                    }
                }
                if changed {
                    self.next_id = self.next_id.wrapping_add(1);
                    self.queued = Some(NesSaveWrite {
                        id: self.next_id,
                        bytes: confirmed.clone(),
                    });
                }
            }
            opening.copy_from_slice(bytes);
        }
    }
}

impl NesSession {
    /// The latest confirmed raw battery RAM or base-bound FDS delta.
    #[must_use]
    pub fn confirmed_save(&self) -> Option<&[u8]> {
        self.saves.confirmed.as_deref()
    }

    /// Whether a restored or debugger-executed FDS timeline has diverged from
    /// the confirmed sidecar. A fresh session at the durable image reattaches it.
    #[must_use]
    pub fn fds_save_detached(&self) -> bool {
        self.saves.disk.as_ref().is_some_and(|disk| disk.detached)
    }

    /// Offer a confirmed write while tracking its acknowledgement.
    pub fn take_save_write(&mut self) -> Option<NesSaveWrite> {
        if self.saves.in_flight.is_some() {
            return None;
        }
        let write = self.saves.queued.take()?;
        self.saves.in_flight = Some(NesSaveWrite {
            id: write.id,
            bytes: write.bytes.clone(),
        });
        Some(write)
    }

    /// Acknowledge the offered write, requeueing an incomplete write unless a
    /// newer confirmed image already supersedes it.
    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        if self
            .saves
            .in_flight
            .as_ref()
            .is_none_or(|write| write.id != id)
        {
            return false;
        }
        let write = self.saves.in_flight.take();
        if ack == WriteAck::Incomplete && self.saves.queued.is_none() {
            self.saves.queued = write;
        }
        true
    }
}
