// SPDX-License-Identifier: MPL-2.0
//! Saved state and launch identity for the Mattel `HyperScan` K4386
//! (ADR-0083 §3).

use alloc::sync::Arc;
use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_disc::{CdMedia, DiscSet, DiscType};
use top_hyperscan::{BoardState, CDDA_BYTES, DriveState, HyperScan};
use top_score7::CACHE_BYTES;
use top_spg290::{CD_STAGED_BYTES, PPU_FRAME_BYTES, PPU_RAM_BYTES};
use top_state::{
    MachineIdentity, MemBlock, PAGE, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Identity, IdentityField, Medium, PowerOn, Schema, Visitor},
};
use top_time::{HyperScanTimebase, Time};

use crate::{BEHAVIOUR_EPOCH, BOARD_PATH, CPU_PATH, DRIVE_PATH, MACHINE_TAG, Machine, SOC_PATH};

const WIRING: &[u8] =
    b"HSCN K4386 SPG290A/Score7, 16 MiB SDRAM, CD servo, RGB888 TV, 48 kHz PCM v1";
const BOARD_TAG: [u8; 4] = *b"HSBD";
const CPU_TAG: [u8; 4] = *b"SCR7";
const SOC_TAG: [u8; 4] = *b"SPG2";
const DRIVE_TAG: [u8; 4] = *b"HSCD";
const VERSION: u16 = 1;

fn disc_medium(disc: &CdMedia) -> Medium {
    let mut hash = Sha256::new();
    hash.update(b"HyperScan disc");
    hash.update(disc.media_digest());
    let kind = disc.lead_in().disc_type.map(DiscType::to_byte);
    hash.update([u8::from(kind.is_some()), kind.unwrap_or(0)]);
    hash.update((disc.tracks().len() as u64).to_be_bytes());
    for (index, track) in disc.tracks().iter().enumerate() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        let control = disc.control(index);
        hash.update([
            u8::from(track.data),
            u8::from(control.is_some()),
            control.unwrap_or(0),
        ]);
    }
    if let Some(layout) = disc.layout() {
        hash.update(layout.identity_bytes());
    }
    Medium {
        hash: hash.finalize().into(),
        len: u64::from(disc.lead_out()),
    }
}

/// Immutable launch identity bound into every savestate.
#[derive(Clone)]
pub struct Parameters {
    power: PowerOn,
    disc_count: usize,
    tables: u64,
    /// Manifest in wire order: parallel ROM, optional internal ROM (zero-length
    /// sentinel when absent), then every disc in `DiscSet` (or one zero-length
    /// sentinel when empty).
    media: Arc<[Medium]>,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(
        parallel_rom: &[u8],
        internal_rom: Option<&[u8]>,
        discs: &DiscSet,
        power: PowerOn,
    ) -> Self {
        let tables = Machine::resource_table().fingerprint();
        let mut media = Vec::with_capacity(2 + discs.discs().len().max(1));
        media.push(Medium {
            hash: Sha256::digest(parallel_rom).into(),
            len: parallel_rom.len() as u64,
        });
        if let Some(irom) = internal_rom {
            media.push(Medium {
                hash: Sha256::digest(irom).into(),
                len: irom.len() as u64,
            });
        } else {
            media.push(Medium {
                hash: [0; 32],
                len: 0,
            });
        }
        if discs.is_empty() {
            media.push(Medium {
                hash: [0; 32],
                len: 0,
            });
        } else {
            media.extend(discs.discs().iter().map(disc_medium));
        }

        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(HyperScanTimebase::REVISION.to_be_bytes());
        hash.update(HyperScanTimebase::TICKS_PER_SECOND.to_be_bytes());
        hash.update(tables.to_be_bytes());
        hash.update([power.profile as u8]);
        hash.update(power.seed.to_be_bytes());
        for m in &media {
            hash.update(m.hash);
            hash.update(m.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            power,
            disc_count: discs.discs().len(),
            tables,
            media: media.into(),
            fingerprint,
        }
    }

    pub(crate) fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.power,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "timebase",
                    bytes: &HyperScanTimebase::REVISION.to_be_bytes(),
                },
                IdentityField {
                    name: "rate",
                    bytes: &HyperScanTimebase::TICKS_PER_SECOND.to_be_bytes(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }
}

/// Complete scalar state of one `HyperScan` machine (`HSBD`, `SCR7`, `SPG2`,
/// `HSCD`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: BoardState,
    #[id(2)]
    pub cpu: top_score7::Snapshot,
    #[id(3)]
    pub soc: top_spg290::Snapshot,
    #[id(4)]
    pub drive: DriveState,
}

macro_rules! units {
    ($visit:ident) => {
        $visit!(board, BoardState, BOARD_PATH, BOARD_TAG);
        $visit!(cpu, top_score7::Snapshot, CPU_PATH, CPU_TAG);
        $visit!(soc, top_spg290::Snapshot, SOC_PATH, SOC_TAG);
        $visit!(drive, DriveState, DRIVE_PATH, DRIVE_TAG);
    };
}

fn sync_slice(block: &mut MemBlock, src: &[u8]) {
    debug_assert_eq!(block.len(), src.len());
    for page_idx in 0..src.len().div_ceil(PAGE) {
        let start = page_idx * PAGE;
        let end = (start + PAGE).min(src.len());
        if &block.bytes()[start..end] != &src[start..end] {
            let ok = block.write(start, &src[start..end]);
            debug_assert!(ok);
        }
    }
}

impl Machine {
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// SHA-256 and length of each manifest entry in wire order.
    #[must_use]
    pub fn media(&self) -> &[Medium] {
        &self.params.media
    }

    #[must_use]
    pub fn scalars(&self) -> Scalars {
        Scalars {
            board: self.board.board_state(),
            cpu: self.board.cpu().snapshot(),
            soc: self.board.soc.snapshot(),
            drive: self.board.drive_state(),
        }
    }

    /// Synchronize internal chip RAMs into their dedicated volatile
    /// [`MemBlock`]s, stamping only pages whose bytes actually changed.
    pub(crate) fn sync_internal_blocks(&mut self) {
        let mut cache = [0_u8; CACHE_BYTES];
        self.board.cpu().write_icache_ram(&mut cache);
        sync_slice(&mut self.icache, &cache);
        self.board.cpu().write_dcache_ram(&mut cache);
        sync_slice(&mut self.dcache, &cache);

        let mut ppu_ram = [0_u8; PPU_RAM_BYTES];
        self.board.soc.write_ppu_ram(&mut ppu_ram);
        sync_slice(&mut self.ppu_ram, &ppu_ram);

        let mut ppu_frame = [0_u8; PPU_FRAME_BYTES];
        self.board.soc.write_ppu_frame_ram(&mut ppu_frame);
        sync_slice(&mut self.ppu_frame, &ppu_frame);

        if !(self.board.soc.cd_dsp_is_empty() && self.cd_dsp_ram.committed_pages() == 0) {
            let mut page_buf = [0_u8; PAGE];
            for page_idx in 0..64 {
                self.board.soc.write_cd_dsp_page(page_idx, &mut page_buf);
                let start = page_idx * PAGE;
                if &self.cd_dsp_ram.bytes()[start..start + PAGE] != &page_buf[..] {
                    let ok = self.cd_dsp_ram.write(start, &page_buf);
                    debug_assert!(ok);
                }
            }
        }

        let mut cd_staged = [0_u8; CD_STAGED_BYTES];
        self.board.soc.write_cd_staged_ram(&mut cd_staged);
        sync_slice(&mut self.cd_staged, &cd_staged);

        let mut cdda = [0_u8; CDDA_BYTES];
        self.board.write_cdda_buf(&mut cdda);
        sync_slice(&mut self.cdda_buf, &cdda);
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_TAG;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.board = HyperScan::from_state(
            &s.board,
            &s.cpu,
            &s.soc,
            &s.drive,
            &self.discs,
            self.icache.bytes(),
            self.dcache.bytes(),
            self.ppu_ram.bytes(),
            self.ppu_frame.bytes(),
            self.cd_dsp_ram.bytes(),
            self.cd_staged.bytes(),
            self.cdda_buf.bytes(),
        )
        .expect("validated HyperScan state");
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        if !HyperScanTimebase.is_live(Time::hyperscan(s.board.now)) {
            return Err(StateError::InvalidScalar);
        }
        HyperScan::validate_state(&s.board, &s.cpu, &s.soc, &s.drive, params.disc_count)
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        if cut != Time::hyperscan(s.board.now) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, params)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.sdram);
        f(&self.icache);
        f(&self.dcache);
        f(&self.ppu_ram);
        f(&self.ppu_frame);
        f(&self.cd_dsp_ram);
        f(&self.cd_staged);
        f(&self.cdda_buf);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.sdram);
        f(&mut self.icache);
        f(&mut self.dcache);
        f(&mut self.ppu_ram);
        f(&mut self.ppu_frame);
        f(&mut self.cd_dsp_ram);
        f(&mut self.cd_staged);
        f(&mut self.cdda_buf);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                w.put(&$path);
                w.put(&$tag);
                VERSION.put(w);
                <$ty>::describe(w);
            };
        }
        units!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        VERSION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        units!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: VERSION,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        units!(visit);
        Ok(())
    }
}
