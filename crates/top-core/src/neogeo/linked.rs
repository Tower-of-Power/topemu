// SPDX-License-Identifier: MPL-2.0
//! A Neo Geo whose cartridge sits on a link cable (I-NG-LINK2, #1065,
//! ADR-0040 §2.7).
//!
//! [`LinkedNeoGeo`] owns the `System<NeoGeo>`, so a cabled machine cannot be
//! mixed with the standalone run loop or with single-machine state files. At
//! power-on it fits the communications microcontroller of the cartridge
//! ([`top_neogeo::comm`]) behind `$200000`/`$200001`, in place of the
//! [`CartLink`](super::CartLink) stub. Its checkpoint wraps the unchanged
//! single-machine image: the chunks and identities of the family stay as they
//! are, and a machine without a cable carries nothing but an empty field.
//!
//! The microcontroller has no line to the console: no interrupt and no wait
//! state. It therefore needs no place in the event calendar. It catches up when
//! the 68000 reaches into the window, before a slot switch or a reset, and at
//! every cut. Its cycle `c` stands at tick `c * period` and has run once that
//! tick is behind the machine.

use alloc::{boxed::Box, vec, vec::Vec};

use sha2::{Digest, Sha256};
use top_cart::neogeo::program_ngh;
use top_neogeo::{
    comm::{self, CommMcu, MASTER_PER_CYCLE},
    link_cable::LinkCable,
};
use top_state::{Form, Pod, Put, Slot, StateError, Stateful, Xxh64, xxh64};
use top_time::{NeoGeoTimebase, Time};

use super::{
    HOST_CAPACITY, Input, NeoGeo, NeoGeoConfig, NeoGeoDebugExt, NeoGeoDebugMemory, NeoGeoExt,
    NeoGeoMachine, memory::MAX_SLOTS, owner, state::validate_cut,
};
use crate::{Play, RunOutcome, SubmitError, System};

const MAGIC: &[u8; 8] = b"NGLINK\x01\0";

/// The cartridge's microcontroller on the bus of a linked machine.
pub(super) struct LinkPort {
    mcu: CommMcu,
    /// The cartridge slot that holds it.
    slot: usize,
    /// Ticks per E cycle.
    period: u64,
    /// Changes of the wire since the last cut, by tick.
    drives: Vec<(u64, bool)>,
}

impl LinkPort {
    /// Run the cycles before tick `at` with `active` as the selected slot.
    fn catch_up(&mut self, at: u64, active: usize) {
        let (period, drives) = (self.period, &mut self.drives);
        self.mcu
            .advance(at.div_ceil(period), active == self.slot, |cycle, high| {
                drives.push((cycle * period, high));
            });
    }
}

impl NeoGeoMachine {
    /// Bring the microcontroller to tick `at`, before the 68000 changes what it
    /// sees. Nothing happens without a cable.
    pub(super) fn sync_comm(&mut self, at: u64) {
        let active = self.controls.active_slot();
        if let Some(port) = self.comm.as_deref_mut() {
            port.catch_up(at, active);
        }
    }

    pub(super) fn reset_comm(&mut self, at: u64) {
        self.sync_comm(at);
        if let Some(port) = self.comm.as_deref_mut() {
            port.mcu.reset();
        }
    }

    /// Whether the microcontroller answers in the window instead of the stub.
    pub(super) fn comm_selected(&self) -> bool {
        self.comm
            .as_deref()
            .is_some_and(|port| port.slot == self.controls.active_slot())
    }

    /// The pins of the microcontroller at a window address, as they stood when it
    /// last caught up.
    pub(super) fn comm_byte(&self, addr: u32) -> Option<u8> {
        let port = self.comm.as_deref()?;
        Some(if addr & 1 == 0 {
            // D4 to D7 are not driven, so they float like open bus.
            port.mcu.status() | (self.open_lane(addr) & 0xf0)
        } else {
            port.mcu.answer()
        })
    }

    pub(super) fn write_comm(&mut self, at: u64, byte: u8) {
        self.sync_comm(at);
        if let Some(port) = self.comm.as_deref_mut() {
            port.mcu.write(byte);
        }
    }

    fn port(&self) -> &LinkPort {
        self.comm.as_deref().expect("a linked machine has its port")
    }

    fn port_mut(&mut self) -> &mut LinkPort {
        self.comm
            .as_deref_mut()
            .expect("a linked machine has its port")
    }
}

/// The one slot whose cartridge carries the modelled part: Riding Hero or
/// League Bowling. Thrash Rally has another one (S-NG-MVS quirk 27).
fn link_slot(config: &NeoGeoConfig) -> Option<usize> {
    let mut slots = (0..MAX_SLOTS).filter(|&slot| {
        config.cartridge_at(slot).is_some_and(|cart| {
            cart.link.is_linkable() && matches!(program_ngh(&cart.p), Some(0x0006 | 0x0019))
        })
    });
    slots.next().filter(|_| slots.next().is_none())
}

struct SliceWriter<'a>(&'a mut [u8]);

impl Put for SliceWriter<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, rest) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = rest;
    }
}

/// One Neo Geo attached to a link cable from power-on.
pub struct LinkedNeoGeo {
    system: System<NeoGeo>,
    recovery: Slot<NeoGeoMachine>,
    /// The Start and Select levels that the host last set, for both players.
    start_select: u8,
}

impl LinkedNeoGeo {
    /// Attach the cable at the power-on cut.
    ///
    /// # Errors
    /// Refuses a machine that has already run, is provisional or has inputs waiting:
    /// [`Self::set_pad`] tracks the Start and Select levels from the first one on.
    /// Also refuses one that does not hold exactly one Riding Hero or League
    /// Bowling cartridge.
    pub fn new(mut system: System<NeoGeo>) -> Result<Self, StateError> {
        system.state().canonical()?;
        let machine = system.machine();
        let slot = link_slot(&machine.config).ok_or(StateError::InvalidScalar)?;
        let waiting = machine.host.iter().any(Option::is_some);
        if system.cut().edge != 0 || machine.comm.is_some() || waiting {
            return Err(StateError::InvalidScalar);
        }
        let port = LinkPort {
            mcu: CommMcu::power_on(),
            slot,
            period: system.neogeo_grid().master() * MASTER_PER_CYCLE,
            drives: Vec::new(),
        };
        system
            .access(&owner::KEY)
            .drive(|machine| machine.comm = Some(Box::new(port)));
        Ok(Self {
            recovery: system.slot(),
            system,
            start_select: 0,
        })
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    /// The 64 KiB of work RAM at the cut. The `System` itself stays private: its
    /// own save methods would leave the microcontroller out.
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.system.neogeo_debug_memory(NeoGeoDebugMemory::Work)
    }

    /// The microcontroller, exactly at the cut.
    #[must_use]
    pub fn comm(&self) -> &CommMcu {
        &self.system.machine().port().mcu
    }

    #[must_use]
    pub fn timebase(&self) -> NeoGeoTimebase {
        self.system.neogeo_grid()
    }

    /// SHA-256 of the firmware and cartridges for the bench identity.
    #[must_use]
    pub fn media_digest(&self) -> [u8; 32] {
        let config = &self.system.machine().config;
        let mut hash = Sha256::new();
        for digest in config
            .firmware_digest
            .iter()
            .chain(config.region_digests.as_flattened())
        {
            hash.update(digest);
        }
        hash.finalize().into()
    }

    /// SHA-256 of everything else that the machine started from.
    #[must_use]
    pub fn options_digest(&self) -> [u8; 32] {
        Sha256::digest(self.system.state().configuration_fingerprint()).into()
    }

    /// Digest of the emulation law: behaviour epoch and state schema of the
    /// machine, and revision and state schema of what the link adds to it.
    #[must_use]
    pub fn law_digest(&self) -> [u8; 16] {
        let state = self.system.state();
        let mut comm_schema = Xxh64::new(0);
        CommMcu::describe(&mut comm_schema);
        let mut hash = Sha256::new();
        hash.update(MAGIC);
        hash.update(state.behaviour_epoch().to_be_bytes());
        hash.update(state.schema_digest().to_be_bytes());
        hash.update(comm::REVISION.to_be_bytes());
        hash.update(comm_schema.finish().to_be_bytes());
        hash.update(LinkCable::REVISION.to_be_bytes());
        let digest: [u8; 32] = hash.finalize().into();
        core::array::from_fn(|i| digest[i])
    }

    /// Set the pad of player 0 or 1 at the cut. `pressed` is as in
    /// [`Input::Pad`]; bit 0 of `start_select` is Start and bit 1 is Select.
    ///
    /// # Errors
    /// Refuses another port, and an input when the queue has no room for both
    /// changes. A refusal changes nothing.
    pub fn set_pad(&mut self, port: u8, pressed: u8, start_select: u8) -> Result<(), SubmitError> {
        if port > 1 {
            return Err(SubmitError::Invalid);
        }
        if self.system.machine().host[HOST_CAPACITY - 2].is_some() {
            return Err(SubmitError::Full);
        }
        let at = self.cut();
        let shift = port * 2;
        let both = (self.start_select & !(3 << shift)) | ((start_select & 3) << shift);
        self.system
            .submit_neogeo(at, Input::Pad { port, pressed })?;
        self.system.submit_neogeo(at, Input::StartSelect(both))?;
        self.start_select = both;
        Ok(())
    }

    /// Reset the machine at the cut. The cartridge resets with it.
    ///
    /// # Errors
    /// Refuses the input when the queue is full.
    pub fn reset(&mut self) -> Result<(), SubmitError> {
        let at = self.cut();
        self.system.submit_neogeo(at, Input::Reset)
    }

    /// The level that the other cartridges put on the wire, from the cut on.
    pub fn receive(&mut self, high: bool) {
        self.system
            .access(&owner::KEY)
            .drive(|machine| machine.port_mut().mcu.set_others(high));
    }

    /// Run with a stable wire to an exclusive target cut. Appends the changes of
    /// the own level in order of time, all before `target`: one is high, zero
    /// low.
    ///
    /// # Errors
    /// Refuses a bad cut or a provisional state, and then changes nothing.
    pub fn advance(
        &mut self,
        target: Time,
        drives: &mut Vec<(Time, u64)>,
    ) -> Result<(), StateError> {
        let before = *self.comm();
        let outcome = self.system.run_until(&mut Play, target, &mut self.recovery);
        if !matches!(outcome, RunOutcome::Reached(_)) {
            self.system.access(&owner::KEY).drive(|machine| {
                let port = machine.port_mut();
                port.mcu = before;
                port.drives.clear();
            });
            return Err(match outcome {
                RunOutcome::StateError(error) => error,
                _ => StateError::InvalidScalar,
            });
        }
        self.system.access(&owner::KEY).drive(|machine| {
            machine.sync_comm(target.edge);
            drives.extend(machine.port_mut().drives.drain(..).map(|(edge, high)| {
                let at = Time {
                    domain: target.domain,
                    edge,
                };
                (at, u64::from(high))
            }));
        });
        Ok(())
    }

    /// Hash of the whole linked machine at the cut.
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn digest(&mut self) -> Result<u64, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        let hash = self.system.state_hash(&mut scratch, &mut cache)?;
        let at = xxh64(hash, &self.cut().edge.to_be_bytes());
        let comm = top_state::scalar_hash([6, 0, 0, 1], *b"NGCM", self.comm());
        let with_comm = xxh64(at, &comm.to_be_bytes());
        Ok(xxh64(with_comm, &[self.start_select]))
    }

    /// Encode a bench checkpoint with the state of the microcontroller.
    ///
    /// # Errors
    /// Refuses a provisional cut.
    pub fn checkpoint(&self) -> Result<Vec<u8>, StateError> {
        let header = MAGIC.len() + 1 + CommMcu::WIRE_LEN;
        let mut bytes = vec![0; header + top_state::size_bound(self.system.state())];
        let mut writer = SliceWriter(&mut bytes[..header]);
        writer.put(MAGIC);
        writer.put(&[self.start_select]);
        self.comm().put(&mut writer);
        top_state::encode(
            self.system.state(),
            Form::Positional,
            &mut bytes[header..],
            &mut self.system.state_scratch(),
        )?;
        let sum = xxh64(0, &bytes);
        bytes.extend_from_slice(&sum.to_be_bytes());
        Ok(bytes)
    }

    /// Restore a bench checkpoint. Damage and a foreign machine are refused
    /// before any state changes.
    ///
    /// # Errors
    /// Returns [`StateError::Truncated`], [`StateError::Envelope`],
    /// [`StateError::InvalidScalar`], [`StateError::Identity`] or
    /// [`StateError::Layout`].
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let (body, sum) = bytes.split_last_chunk::<8>().ok_or(StateError::Truncated)?;
        if xxh64(0, body) != u64::from_be_bytes(*sum) {
            return Err(StateError::Envelope);
        }
        let rest = body.strip_prefix(MAGIC).ok_or(StateError::Envelope)?;
        let (&start_select, rest) = rest.split_first().ok_or(StateError::Truncated)?;
        let (mut wire, image) = rest
            .split_at_checked(CommMcu::WIRE_LEN)
            .ok_or(StateError::Truncated)?;
        let mut mcu = CommMcu::power_on();
        mcu.get(&mut wire)?;
        if start_select > 15
            || !mcu.valid()
            || image.len() != top_state::size_bound(self.system.state())
        {
            return Err(StateError::InvalidScalar);
        }
        let period = self.system.machine().port().period;
        let mut scratch = self.system.state_scratch();
        let mut access = self.system.access(&owner::KEY);
        access.replace_state(|state| {
            top_state::decode_checked(
                state,
                Form::Positional,
                image,
                &mut scratch,
                |scalars, config, cut| {
                    NeoGeoMachine::validate(scalars, config)?;
                    validate_cut(scalars, config, cut)?;
                    if mcu.clock() == cut.edge.div_ceil(period) {
                        Ok(())
                    } else {
                        Err(StateError::InvalidScalar)
                    }
                },
            )
        })?;
        access.drive(|machine| {
            let port = machine.port_mut();
            port.mcu = mcu;
            port.drives.clear();
        });
        self.start_select = start_select;
        Ok(())
    }
}
