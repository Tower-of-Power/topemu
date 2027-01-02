// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::num::NonZeroU64;
use top_time::Time;

use crate::memory::origin;
use crate::xxh64::{Xxh64, xxh64};
use crate::{
    ChunkId, Get, MemBlock, MemClass, MemId, Pod, Put, ScalarState, StateError, Stateful, zeros,
};

include!(concat!(env!("OUT_DIR"), "/schemas.rs"));
const WIRE: u16 = 1;
const HEADER: usize = 4 + 2 + 4 + 4 + 8 + 16 + Time::WIRE_LEN;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lineage {
    instance: u64,
    epoch: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    lineage: Lineage,
    synced: u64,
}

impl Cursor {
    fn matches(self, lineage: Lineage) -> bool {
        self.lineage.instance != 0 && self.lineage == lineage
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pending(Cursor);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageImportError {
    MissingBlock,
    InvalidPage,
    InvalidLength,
    Provisional,
}

/// What a state must share with a machine beyond the layout the machine
/// describes itself (ADR-0003 §3.1, §5.1). The composition supplies it once,
/// when the machine is built.
#[derive(Clone, Copy, Debug)]
pub struct MachineIdentity<'a> {
    /// The 128-bit identity fingerprint. It covers the base image of every
    /// `MediaBacked` block.
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    /// Fingerprint of the composition's tables. Part of the schema digest.
    pub tables: u64,
    /// Continuation digests of every CPU, in path order (ADR-0003 §6.2).
    pub continuations: &'a [u64],
    pub host_event_capacity: u16,
}

pub struct Synced<S: Stateful> {
    pub sys: S,
    lineage: Lineage,
    counter: u64,
    identity: [u8; 16],
    behaviour_epoch: u32,
    schema: u64,
    len: usize,
    cut: Time,
    provisional: bool,
}

impl<S: Stateful> Synced<S> {
    /// Binds a constructed system to one history. `instance` is unique among
    /// the live machines of this library image (ADR-0003 §4).
    ///
    /// # Errors
    /// Rejects blocks that are not in ascending `(path, key)` order, a zero
    /// key, a `MediaBacked` block without its base, and layouts larger than
    /// the wire limit. Both traversals must yield exactly the same IDs.
    pub fn new(
        mut sys: S,
        instance: NonZeroU64,
        identity: &MachineIdentity<'_>,
    ) -> Result<Self, StateError> {
        let mut schema = Xxh64::new(0);
        WIRE.put(&mut schema);
        sys.describe_positional(&mut schema);
        // Cache the entire fixed layout. A variable section is measured at each cut.
        let mut len = HEADER
            .checked_add(if S::Scalars::FIXED_LEN.is_some() {
                sys.positional_scalar_len()
            } else {
                0
            })
            .ok_or(StateError::Layout);
        let mut ids = Vec::new();
        sys.blocks(|block| {
            let id = block.id();
            if id.key == 0 || ids.last().is_some_and(|&prior| prior >= id) {
                len = Err(StateError::Layout);
            }
            ids.push(id);
            schema.put(&id.path);
            schema.put(&[id.key, block.class() as u8]);
            (block.len() as u64).put(&mut schema);
            len = len.and_then(|total| {
                total
                    .checked_add(block.wire_len()?)
                    .ok_or(StateError::Layout)
            });
        });
        let len = len?;
        u32::try_from(len).map_err(|_| StateError::Layout)?;
        for digest in identity.continuations {
            digest.put(&mut schema);
        }
        identity.host_event_capacity.put(&mut schema);
        identity.tables.put(&mut schema);

        let mut expected = ids.into_iter();
        let mut matched = true;
        sys.blocks_mut(|block| {
            matched &= expected.next() == Some(block.id());
            block.rebase_stamps();
            block.sync = 1;
        });
        if !matched || expected.next().is_some() {
            return Err(StateError::Layout);
        }
        Ok(Self {
            sys,
            lineage: Lineage {
                instance: instance.get(),
                epoch: 0,
            },
            counter: 1,
            identity: identity.fingerprint,
            behaviour_epoch: identity.behaviour_epoch,
            schema: schema.finish(),
            len,
            cut: Time::default(),
            provisional: false,
        })
    }

    #[must_use]
    pub const fn identity_fingerprint(&self) -> [u8; 16] {
        self.identity
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.behaviour_epoch
    }

    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.schema
    }

    /// Enter a scheduler probe pass. No snapshot or hash may escape this pass.
    pub fn begin_provisional(&mut self) {
        self.provisional = true;
    }

    /// # Errors
    /// Reports an instance that must be restored before it can run.
    pub fn canonical(&self) -> Result<(), StateError> {
        if self.provisional {
            Err(StateError::Provisional)
        } else {
            Ok(())
        }
    }

    /// Publish a canonical cut after every device has reached it.
    pub fn set_cut(&mut self, cut: Time) {
        self.provisional = false;
        self.cut = cut;
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.cut
    }

    /// Machine identity checked by the portable state reader.
    #[must_use]
    pub const fn configuration_fingerprint(&self) -> [u8; 16] {
        self.identity
    }

    /// Identifies the running instance, independently of its loaded data.
    #[must_use]
    pub const fn instance(&self) -> u64 {
        self.lineage.instance
    }

    /// Import one exposed block's page at the current cut. Returns whether
    /// the page changed, for the caller's integrity bookkeeping.
    ///
    /// # Errors
    /// Refuses a provisional cut, a missing page or a length that differs
    /// from the page's actual size.
    pub fn import_page(
        &mut self,
        id: MemId,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        self.canonical().map_err(|_| PageImportError::Provisional)?;
        let mut changed = Err(PageImportError::MissingBlock);
        self.sys.blocks(|block| {
            if block.id() == id {
                changed = match block.bytes().chunks(PAGE).nth(page) {
                    None => Err(PageImportError::InvalidPage),
                    Some(current) if bytes.len() != current.len() => {
                        Err(PageImportError::InvalidLength)
                    }
                    Some(current) => Ok(bytes != current),
                };
            }
        });
        if !changed? {
            return Ok(false);
        }
        self.advance();
        self.sys.blocks_mut(|block| {
            if block.id() == id {
                let written = block.write(page * PAGE, bytes);
                debug_assert!(written, "validated page");
            }
        });
        self.advance();
        Ok(true)
    }

    fn advance(&mut self) -> Cursor {
        if let Some(next) = self.counter.checked_add(1) {
            self.counter = next;
        } else {
            if let Some(epoch) = self.lineage.epoch.checked_add(1) {
                self.lineage.epoch = epoch;
            } else {
                // Exhausted all epochs for this instance. Disable incremental
                // matches instead of ever reusing a live consumer's lineage.
                self.lineage = Lineage::default();
            }
            self.counter = 1;
            self.sys.blocks_mut(MemBlock::rebase_stamps);
        }
        self.sys.blocks_mut(|block| block.sync = self.counter);
        Cursor {
            lineage: self.lineage,
            synced: self.counter,
        }
    }
}

pub struct Scratch<S: Stateful>(S::Scalars);

impl<S: Stateful> Scratch<S> {
    #[must_use]
    pub const fn new(seed: S::Scalars) -> Self {
        Self(seed)
    }

    /// The scalars that went through last. After a File that
    /// [`FileMachine::admits_file`](file::FileMachine::admits_file) refused,
    /// these are the File's.
    #[must_use]
    pub const fn scalars(&self) -> &S::Scalars {
        &self.0
    }
}

/// The content of one block. Memory is touched only for pages that have
/// differed from their origin (ADR-0071 §2).
struct Image {
    id: MemId,
    data: Box<[u8]>,
    base: Option<Arc<[u8]>>,
    /// One for each page: it is the origin, and `data` says nothing about it.
    origin: Box<[bool]>,
    /// One for each page: an undo record changed it since the last save or
    /// load, so it can differ from a page that the machine has not written.
    back: Box<[bool]>,
}

impl Image {
    fn page_len(&self, page: usize) -> usize {
        PAGE.min(self.data.len() - page * PAGE)
    }

    /// The page, or `None` for its origin.
    fn page(&self, page: usize) -> Option<&[u8]> {
        (!self.origin[page]).then(|| &self.data[page * PAGE..][..self.page_len(page)])
    }

    fn pages(&self) -> impl Iterator<Item = &[u8]> {
        (0..self.origin.len()).map(|page| {
            self.page(page)
                .unwrap_or_else(|| origin(self.base.as_ref(), page, self.page_len(page)))
        })
    }
}

pub struct Slot<S: Stateful> {
    scalars: S::Scalars,
    /// `scalars` in their Positional encoding, or empty when not yet needed.
    wire: Vec<u8>,
    /// Bytes of the last undo record. The next one is often as long.
    record_len: usize,
    /// Cursor of the undo endpoint. Intermediate saves can advance the
    /// ordinary cursor while this one stays at the held or released cut.
    #[cfg(any(test, feature = "rewind-bench"))]
    undo_start: Cursor,
    #[cfg(any(test, feature = "rewind-bench"))]
    undo_stamped: Option<usize>,
    blocks: Vec<Image>,
    /// What the slot held at the cut that [`Self::hold`] keeps.
    held: Option<undo::Held<S>>,
    cursor: Cursor,
    identity: [u8; 16],
    behaviour_epoch: u32,
    schema: u64,
    cut: Time,
    valid: bool,
}

impl<S: Stateful> Slot<S> {
    #[must_use]
    pub fn new(machine: &Synced<S>, seed: S::Scalars) -> Self {
        let mut blocks = Vec::new();
        machine.sys.blocks(|b| {
            blocks.push(Image {
                id: b.id,
                data: vec![0; b.len()].into_boxed_slice(),
                base: b.base.clone(),
                origin: vec![true; b.stamp.len()].into_boxed_slice(),
                back: vec![false; b.stamp.len()].into_boxed_slice(),
            });
        });
        Self {
            scalars: seed,
            wire: Vec::new(),
            record_len: 0,
            #[cfg(any(test, feature = "rewind-bench"))]
            undo_start: Cursor::default(),
            #[cfg(any(test, feature = "rewind-bench"))]
            undo_stamped: None,
            blocks,
            held: None,
            cursor: Cursor::default(),
            identity: machine.identity,
            behaviour_epoch: machine.behaviour_epoch,
            schema: machine.schema,
            cut: machine.cut,
            valid: false,
        }
    }

    /// Pages that are not at their origin. The slot takes host memory for
    /// these, and not for the rest.
    #[must_use]
    pub fn committed_pages(&self) -> usize {
        let origins = self.blocks.iter().flat_map(|image| &image.origin);
        origins.filter(|&&origin| !origin).count()
    }

    /// # Errors
    /// Rejects a slot allocated for a different identity or layout.
    pub fn check(&self, machine: &Synced<S>) -> Result<(), StateError> {
        if self.identity != machine.identity {
            return Err(StateError::Identity);
        }
        if self.schema != machine.schema || self.behaviour_epoch != machine.behaviour_epoch {
            return Err(StateError::Layout);
        }
        Ok(())
    }
}

fn changed(block: &MemBlock, cursor: Cursor, lineage: Lineage, page: usize) -> bool {
    !cursor.matches(lineage) || block.stamp[page] >= cursor.synced
}

/// # Errors
/// Rejects a slot allocated for a different layout or identity.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn save<S: Stateful>(machine: &mut Synced<S>, slot: &mut Slot<S>) -> Result<(), StateError> {
    machine.canonical()?;
    slot.check(machine)?;
    machine.sys.save_scalars(&mut slot.scalars);
    slot.wire.clear();
    let mut held = slot.held.as_mut();
    let mut images = slot.blocks.iter_mut().enumerate();
    machine.sys.blocks(|b| {
        let (block, image) = images.next().expect("slot layout checked");
        for (page, src) in b.data.chunks(PAGE).enumerate() {
            let back = core::mem::take(&mut image.back[page]);
            if back || changed(b, slot.cursor, machine.lineage, page) {
                if let Some(held) = &mut held {
                    held.keep(undo::Place { block, page }, image);
                }
                image.origin[page] = b.stamp[page] == 0;
                if !image.origin[page] {
                    image.data[page * PAGE..][..src.len()].copy_from_slice(src);
                }
            }
        }
    });
    slot.cut = machine.cut;
    slot.cursor = machine.advance();
    #[cfg(any(test, feature = "rewind-bench"))]
    if slot.held.is_none() {
        slot.undo_start = slot.cursor;
        slot.undo_stamped = None;
    }
    slot.valid = true;
    Ok(())
}

/// # Errors
/// Rejects an empty or incompatible slot, leaving the machine untouched.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn load<S: Stateful>(machine: &mut Synced<S>, slot: &mut Slot<S>) -> Result<(), StateError> {
    slot.check(machine)?;
    if !slot.valid {
        return Err(StateError::Envelope);
    }
    S::validate_cut(&slot.scalars, machine.sys.config(), slot.cut)?;
    machine.sys.validate_attachments(&slot.scalars)?;
    let lineage = machine.advance().lineage;
    let mut images = slot.blocks.iter_mut();
    machine.sys.blocks_mut(|b| {
        let image = images.next().expect("slot layout checked");
        let incremental = slot.cursor.matches(lineage);
        for page in 0..b.stamp.len() {
            let back = core::mem::take(&mut image.back[page]);
            if back || !incremental || b.stamp[page] >= slot.cursor.synced {
                b.replace_page(page, image.page(page));
            }
        }
    });
    machine.sys.load_scalars(&slot.scalars);
    machine.set_cut(slot.cut);
    slot.cursor = machine.advance();
    #[cfg(any(test, feature = "rewind-bench"))]
    if slot.held.is_none() {
        slot.undo_start = slot.cursor;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub enum Form {
    Positional,
}

/// Length of the Positional form, fixed for a built machine. A buffer that must
/// also hold the File form is sized by [`file::buffer_requirements`].
#[must_use]
pub const fn fixed_size_bound<S: Stateful<Scalars: Pod>>(machine: &Synced<S>) -> usize {
    machine.len
}

/// Positional length at this cut. Recheck after stepping a machine whose
/// scalars contain a variable section.
#[must_use]
pub fn size_bound<S: Stateful>(machine: &Synced<S>) -> usize {
    if S::Scalars::FIXED_LEN.is_some() {
        machine.len
    } else {
        machine
            .len
            .saturating_add(machine.sys.positional_scalar_len())
    }
}

struct SliceWriter<'a>(&'a mut [u8]);

impl Put for SliceWriter<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = tail;
    }
}

/// # Errors
/// Returns `Truncated` if the output cannot hold the complete state.
pub fn encode<S: Stateful>(
    machine: &Synced<S>,
    _form: Form,
    out: &mut [u8],
    scratch: &mut Scratch<S>,
) -> Result<(), StateError> {
    machine.canonical()?;
    let len = u32::try_from(size_bound(machine)).map_err(|_| StateError::Layout)?;
    if out.len() < len as usize {
        return Err(StateError::Truncated);
    }
    let mut w = SliceWriter(out);
    put_positional_prefix(machine, scratch, len, &mut w);
    machine.sys.blocks(|block| block.put(&mut w));
    let spare = w.0.len();
    zeros(&mut w, spare);
    Ok(())
}

fn put_cut(cut: Time, w: &mut impl Put) {
    (cut.domain as u8).put(w);
    cut.edge.put(w);
}

fn get_cut(r: &mut impl Get) -> Result<Time, StateError> {
    use top_time::DomainId;
    let domain = match r.get()? {
        [0] => DomainId::Md,
        [1] => DomainId::Cd,
        [2] => DomainId::Drive,
        [3] => DomainId::Ngcd,
        [4] => DomainId::Ngp,
        [5] => DomainId::NgMvs,
        [6] => DomainId::NgAes,
        [7] => DomainId::Gb,
        [8] => DomainId::Tdo,
        [9] => DomainId::Lynx,
        [10] => DomainId::SnesMaster,
        [11] => DomainId::SnesApu,
        [12] => DomainId::Nes,
        [13] => DomainId::Pce,
        [14] => DomainId::Gba,
        [15] => DomainId::Jag,
        [16] => DomainId::Pcfx,
        [17] => DomainId::A7800,
        [18] => DomainId::Odyssey2,
        [19] => DomainId::Gamecom,
        [20] => DomainId::Psx,
        [21] => DomainId::Cdi,
        [22] => DomainId::Saturn,
        [23] => DomainId::Dc,
        [24] => DomainId::Cd32,
        [25] => DomainId::N64,
        [26] => DomainId::Pippin,
        [27] => DomainId::Marty,
        [28] => DomainId::Arcade,
        [29] => DomainId::HyperScan,
        [30] => DomainId::Zeebo,
        [31] => DomainId::Ngage,
        _ => return Err(StateError::InvalidScalar),
    };
    Ok(Time {
        domain,
        edge: u64::from_be_bytes(r.get()?),
    })
}

fn put_positional_prefix<S: Stateful>(
    machine: &Synced<S>,
    scratch: &mut Scratch<S>,
    len: u32,
    w: &mut impl Put,
) {
    w.put(&POSITIONAL_MAGIC);
    WIRE.put(w);
    len.put(w);
    machine.behaviour_epoch.put(w);
    machine.schema.put(w);
    w.put(&machine.identity);
    put_cut(machine.cut, w);
    machine.sys.save_scalars(&mut scratch.0);
    machine.sys.put_positional(&scratch.0, w);
}

/// # Errors
/// Rejects invalid or incompatible bytes before changing the machine.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn decode<S: Stateful>(
    machine: &mut Synced<S>,
    form: Form,
    input: &[u8],
    scratch: &mut Scratch<S>,
) -> Result<(), StateError> {
    decode_checked(machine, form, input, scratch, S::validate_cut)
}

/// Read the declared epoch from a supported Positional envelope.
///
/// # Errors
/// Refuses a truncated or unsupported envelope.
pub fn positional_epoch(mut input: &[u8]) -> Result<u32, StateError> {
    positional_header(&mut input).map(|(_, epoch)| epoch)
}

fn positional_header(bytes: &mut &[u8]) -> Result<(usize, u32), StateError> {
    if <&[u8] as Get>::get::<4>(bytes)? != POSITIONAL_MAGIC
        || u16::from_be_bytes(<&[u8] as Get>::get(bytes)?) != WIRE
    {
        return Err(StateError::Envelope);
    }
    let len = u32::from_be_bytes(<&[u8] as Get>::get(bytes)?) as usize;
    let epoch = u32::from_be_bytes(<&[u8] as Get>::get(bytes)?);
    Ok((len, epoch))
}

/// Decode Positional state with the composition's validation of scalars
/// and cut, before committing either.
///
/// # Errors
/// Rejects invalid or incompatible bytes before changing the machine.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn decode_checked<S: Stateful>(
    machine: &mut Synced<S>,
    _form: Form,
    input: &[u8],
    scratch: &mut Scratch<S>,
    validate: impl FnOnce(&S::Scalars, &S::Config, Time) -> Result<(), StateError>,
) -> Result<(), StateError> {
    let mut bytes = input;
    let (len, epoch) = positional_header(&mut bytes)?;
    if len < machine.len || (S::Scalars::FIXED_LEN.is_some() && len != machine.len) {
        return Err(StateError::Envelope);
    }
    let consumed = input.len() - bytes.len();
    bytes = input.get(consumed..len).ok_or(StateError::Truncated)?;
    if epoch != machine.behaviour_epoch
        || u64::from_be_bytes(<&[u8] as Get>::get(&mut bytes)?) != machine.schema
    {
        return Err(StateError::Layout);
    }
    if <&[u8] as Get>::get::<16>(&mut bytes)? != machine.identity {
        return Err(StateError::Identity);
    }
    let cut = get_cut(&mut bytes)?;
    machine.sys.get_positional(&mut scratch.0, &mut bytes)?;
    validate(&scratch.0, machine.sys.config(), cut)?;
    machine.sys.validate_attachments(&scratch.0)?;
    let mut remainder = bytes;
    let mut valid = Ok(());
    machine.sys.blocks(|block| {
        valid = valid.and_then(|()| {
            let (wire, rest) = remainder
                .split_at_checked(block.wire_len()?)
                .ok_or(StateError::Truncated)?;
            remainder = rest;
            block.validate_wire(wire)?;
            machine
                .sys
                .validate_block_wire(block.id(), wire, &scratch.0, cut)
        });
    });
    valid?;
    if !remainder.is_empty() {
        return Err(StateError::Layout);
    }

    machine.advance();
    machine.sys.blocks_mut(|block| {
        let (wire, rest) = bytes.split_at(block.wire_len().expect("validated wire layout"));
        bytes = rest;
        block.import(wire);
    });
    machine.sys.load_scalars(&scratch.0);
    machine.set_cut(cut);
    machine.advance();
    Ok(())
}

use crate::PAGE;

/// The first four bytes of every Positional image. A host that holds bytes
/// of either form can tell them apart by this and [`file::MAGIC`].
pub const POSITIONAL_MAGIC: [u8; 4] = *b"TOPP";

pub type StateHash = u64;
pub type ScalarDigest = ([u8; 4], ChunkId, u64);

pub struct BlockHash {
    pub id: MemId,
    pub digest: u64,
    pub pages: Box<[u64]>,
}

pub struct HashTree {
    pub root: StateHash,
    pub scalars: Vec<ScalarDigest>,
    pub blocks: Vec<BlockHash>,
}

pub struct HashCache {
    schema: u64,
    cursor: Cursor,
    tree: HashTree,
}

impl HashCache {
    #[must_use]
    pub fn new<S: Stateful>(machine: &Synced<S>, scratch: &mut Scratch<S>) -> Self {
        machine.sys.save_scalars(&mut scratch.0);
        let mut scalars = Vec::new();
        S::scalar_instances(&scratch.0, |path, chunk, digest| {
            scalars.push((path, chunk, digest));
        });
        let mut blocks = Vec::new();
        machine.sys.blocks(|b| {
            blocks.push(BlockHash {
                id: b.id,
                digest: 0,
                pages: vec![0; b.stamp.len()].into_boxed_slice(),
            });
        });
        Self {
            schema: machine.schema,
            cursor: Cursor::default(),
            tree: HashTree {
                root: 0,
                scalars,
                blocks,
            },
        }
    }

    #[must_use]
    pub const fn tree(&self) -> &HashTree {
        &self.tree
    }
}

fn block_digest(id: MemId, len: usize, pages: &[u64]) -> u64 {
    let mut h = Xxh64::new(0);
    h.put(&id.path);
    h.put(&[id.key]);
    (len as u64).put(&mut h);
    for digest in pages {
        digest.put(&mut h);
    }
    h.finish()
}

fn root(schema: u64, tree: &HashTree) -> StateHash {
    let mut h = Xxh64::new(0);
    schema.put(&mut h);
    for (_, _, digest) in &tree.scalars {
        digest.put(&mut h);
    }
    for block in &tree.blocks {
        block.digest.put(&mut h);
    }
    h.finish()
}

/// # Errors
/// Rejects a cache constructed for a different schema.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn hash<S: Stateful>(
    machine: &mut Synced<S>,
    cache: &mut HashCache,
    scratch: &mut Scratch<S>,
) -> Result<StateHash, StateError> {
    machine.canonical()?;
    if cache.schema != machine.schema {
        return Err(StateError::Layout);
    }
    let mut blocks = cache.tree.blocks.iter_mut();
    machine.sys.blocks(|b| {
        let hashes = blocks.next().expect("hash layout checked");
        for (page, (bytes, digest)) in b.pages().zip(&mut hashes.pages).enumerate() {
            if changed(b, cache.cursor, machine.lineage, page) {
                *digest = xxh64(page as u64, bytes);
            }
        }
        hashes.digest = block_digest(b.id, b.len(), &hashes.pages);
    });
    machine.sys.save_scalars(&mut scratch.0);
    let mut scalars = cache.tree.scalars.iter_mut();
    S::scalar_instances(&scratch.0, |path, chunk, digest| {
        *scalars.next().expect("instance layout is fixed") = (path, chunk, digest);
    });
    cache.tree.root = root(cache.schema, &cache.tree);
    cache.cursor = machine.advance();
    Ok(cache.tree.root)
}

#[must_use]
pub fn hash_slot<S: Stateful>(slot: &Slot<S>) -> Option<HashTree> {
    if !slot.valid {
        return None;
    }
    let mut tree = HashTree {
        root: 0,
        scalars: Vec::new(),
        blocks: Vec::new(),
    };
    S::scalar_instances(&slot.scalars, |path, chunk, digest| {
        tree.scalars.push((path, chunk, digest));
    });
    for block in &slot.blocks {
        let pages: Box<[_]> = block
            .pages()
            .enumerate()
            .map(|(page, bytes)| xxh64(page as u64, bytes))
            .collect();
        tree.blocks.push(BlockHash {
            id: block.id,
            digest: block_digest(block.id, block.data.len(), &pages),
            pages,
        });
    }
    tree.root = root(slot.schema, &tree);
    Some(tree)
}

pub trait DeltaSink<S: Stateful> {
    fn scalars(&mut self, values: &S::Scalars);
    fn page(&mut self, id: MemId, class: MemClass, page: usize, bytes: &[u8]);
}

/// Emit changes since the cursor at the current confirmed cut.
/// # Panics
/// Panics if a scheduler attempts to publish a delta on a provisional pass.
pub fn delta<S: Stateful>(
    machine: &mut Synced<S>,
    cursor: &Cursor,
    sink: &mut impl DeltaSink<S>,
    scratch: &mut Scratch<S>,
) -> Pending {
    assert!(!machine.provisional, "delta requires a canonical cut");
    machine.sys.save_scalars(&mut scratch.0);
    sink.scalars(&scratch.0);
    machine.sys.blocks(|block| {
        for (page, bytes) in dirty_pages(block, *cursor, machine.lineage) {
            sink.page(block.id, block.class, page, bytes);
        }
    });
    Pending(machine.advance())
}

fn dirty_pages(
    block: &MemBlock,
    cursor: Cursor,
    lineage: Lineage,
) -> impl Iterator<Item = (usize, &[u8])> {
    block
        .data
        .chunks(PAGE)
        .enumerate()
        .filter(move |(page, _)| changed(block, cursor, lineage, *page))
}

pub fn ack(cursor: &mut Cursor, pending: Pending) {
    *cursor = pending.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod_struct;

    #[test]
    fn cuts_round_trip_all_domains_and_refuse_unknown_tags() {
        use top_time::DomainId;
        for (tag, domain) in [
            DomainId::Md,
            DomainId::Cd,
            DomainId::Drive,
            DomainId::Ngcd,
            DomainId::Ngp,
            DomainId::NgMvs,
            DomainId::NgAes,
            DomainId::Gb,
            DomainId::Tdo,
            DomainId::Lynx,
            DomainId::SnesMaster,
            DomainId::SnesApu,
            DomainId::Nes,
            DomainId::Pce,
            DomainId::Gba,
            DomainId::Jag,
            DomainId::Pcfx,
            DomainId::A7800,
            DomainId::Odyssey2,
        ]
        .into_iter()
        .enumerate()
        .chain([
            (20, DomainId::Psx),
            (21, DomainId::Cdi),
            (22, DomainId::Saturn),
            (23, DomainId::Dc),
            (24, DomainId::Cd32),
            (25, DomainId::N64),
            (26, DomainId::Pippin),
            (27, DomainId::Marty),
            (28, DomainId::Arcade),
            (29, DomainId::HyperScan),
            (30, DomainId::Zeebo),
            (31, DomainId::Ngage),
        ]) {
            let cut = Time { domain, edge: 142 };
            let mut wire = [0; 9];
            put_cut(cut, &mut SliceWriter(&mut wire));
            assert_eq!(usize::from(wire[0]), tag);
            assert_eq!(wire[1..], cut.edge.to_be_bytes());
            assert_eq!(get_cut(&mut wire.as_slice()), Ok(cut));
        }
        let cut = Time::gamecom(142);
        let mut wire = [0; 9];
        put_cut(cut, &mut SliceWriter(&mut wire));
        assert_eq!(wire, [19, 0, 0, 0, 0, 0, 0, 0, 142]);
        assert_eq!(get_cut(&mut wire.as_slice()), Ok(cut));
        for tag in 32..=255 {
            let mut wire = [0; 9];
            wire[0] = tag;
            assert_eq!(
                get_cut(&mut wire.as_slice()),
                Err(StateError::InvalidScalar)
            );
        }
    }

    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    struct Scalars {
        counter: u16,
        enabled: bool,
    }

    pod_struct!(Scalars { 1 => counter: u16, 2 => enabled: bool });

    struct Machine {
        st: Scalars,
        ram: MemBlock,
    }

    const RAM: MemId = MemId {
        path: [0; 4],
        key: 1,
    };

    impl Stateful for Machine {
        type Scalars = Scalars;
        type Config = ();
        const CHUNK: ChunkId = *b"TEST";
        const VERSION: u16 = 1;

        fn config(&self) -> &Self::Config {
            &()
        }
        fn save_scalars(&self, out: &mut Scalars) {
            *out = self.st;
        }
        fn load_scalars(&mut self, src: &Scalars) {
            self.st = *src;
        }
        fn validate(scalars: &Scalars, (): &()) -> Result<(), StateError> {
            if scalars.counter == u16::MAX {
                Err(StateError::InvalidScalar)
            } else {
                Ok(())
            }
        }
        fn validate_cut(scalars: &Scalars, config: &(), cut: Time) -> Result<(), StateError> {
            cut.edge_on(top_time::DomainId::Md)
                .map_err(|_| StateError::InvalidScalar)?;
            Self::validate(scalars, config)
        }
        fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
            f(&self.ram);
        }
        fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
            f(&mut self.ram);
        }
    }

    fn machine(instance: u64, identity: u8, ram: MemBlock) -> Synced<Machine> {
        Synced::new(
            Machine {
                st: Scalars {
                    counter: 1,
                    enabled: false,
                },
                ram,
            },
            NonZeroU64::new(instance).unwrap(),
            &MachineIdentity {
                fingerprint: [identity; 16],
                behaviour_epoch: 1,
                tables: 0,
                continuations: &[],
                host_event_capacity: 0,
            },
        )
        .unwrap()
    }

    fn ram() -> MemBlock {
        MemBlock::new(RAM, MemClass::Volatile, PAGE + 1)
    }

    #[test]
    fn cross_page_writes_restore_and_invalidate_other_consumers() {
        let mut live = machine(1, 1, ram());
        let mut slot = Slot::new(&live, Scalars::default());
        let mut scratch = Scratch::new(Scalars::default());
        let mut cache = HashCache::new(&live, &mut scratch);
        let clean = hash(&mut live, &mut cache, &mut scratch).unwrap();
        save(&mut live, &mut slot).unwrap();
        assert!(live.sys.ram.set16(PAGE - 1, 0xABCD));
        assert_eq!(live.sys.ram.stamp.as_ref(), [live.counter; 2]);

        let dirty = hash(&mut live, &mut cache, &mut scratch).unwrap();
        assert_eq!(dirty, 0xB725_9F00_B02A_EC76);
        assert_ne!(clean, dirty);

        let mut dirty_slot = Slot::new(&live, Scalars::default());
        save(&mut live, &mut dirty_slot).unwrap();
        assert_eq!(hash_slot(&dirty_slot).unwrap().root, dirty);
        load(&mut live, &mut slot).unwrap();
        assert_eq!(hash(&mut live, &mut cache, &mut scratch).unwrap(), clean);
        assert_eq!(&live.sys.ram.bytes()[PAGE - 1..], &[0, 0]);

        load(&mut live, &mut dirty_slot).unwrap();
        assert_eq!(hash(&mut live, &mut cache, &mut scratch).unwrap(), dirty);
        assert_eq!(&live.sys.ram.bytes()[PAGE - 1..], &[0xAB, 0xCD]);
    }

    #[test]
    fn foreign_lineage_and_counter_rebase_recopy_pages() {
        let mut source = machine(1, 1, ram());
        let mut dest = machine(2, 1, ram());
        let mut slot = Slot::new(&source, Scalars::default());
        assert!(source.sys.ram.set(7, 0xAA));
        save(&mut source, &mut slot).unwrap();
        assert!(dest.sys.ram.set(7, 0xBB));
        dest.counter = u64::MAX;
        load(&mut dest, &mut slot).unwrap();
        assert_eq!(dest.lineage.epoch, 1);
        assert_eq!(dest.sys.ram.get(7), Some(0xAA));

        let mut other = machine(3, 2, ram());
        assert_eq!(load(&mut other, &mut slot), Err(StateError::Identity));
        assert_eq!(other.sys.ram.get(7), Some(0));
    }

    #[test]
    fn positional_decode_validates_before_mutating() {
        let mut source = machine(1, 1, ram());
        let mut dest = machine(2, 1, ram());
        assert!(dest.sys.ram.set(0, 0xEE));
        assert!(source.sys.ram.set(0, 0xAA));
        source.set_cut(Time::md(19));
        let mut bytes = vec![0xCC; size_bound(&source) + 5];
        let mut scratch = Scratch::new(Scalars::default());
        encode(&source, Form::Positional, &mut bytes, &mut scratch).unwrap();
        assert_eq!(bytes[size_bound(&source)..], [0; 5]);
        assert_eq!(bytes[HEADER - 9], 0);
        for tag in [8, 9] {
            bytes[HEADER - 9] = tag;
            assert_eq!(
                decode(&mut dest, Form::Positional, &bytes, &mut scratch),
                Err(StateError::InvalidScalar)
            );
            assert_eq!(dest.cut(), Time::md(0));
            assert_eq!(dest.sys.ram.get(0), Some(0xEE));
        }
        bytes[HEADER - 9] = 0;
        bytes[HEADER + 2] = 2;
        assert_eq!(
            decode(&mut dest, Form::Positional, &bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(dest.cut(), Time::md(0));
        assert_eq!(dest.sys.ram.get(0), Some(0xEE));

        bytes[HEADER + 2] = 1;
        bytes[HEADER..HEADER + 2].copy_from_slice(&u16::MAX.to_be_bytes());
        assert_eq!(
            decode(&mut dest, Form::Positional, &bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(
            dest.sys.st,
            Scalars {
                counter: 1,
                enabled: false
            }
        );
        assert_eq!(dest.sys.ram.get(0), Some(0xEE));

        bytes[HEADER..HEADER + 2].copy_from_slice(&10u16.to_be_bytes());
        decode(&mut dest, Form::Positional, &bytes, &mut scratch).unwrap();
        assert_eq!(dest.cut(), Time::md(19));
        assert_eq!(
            dest.sys.st,
            Scalars {
                counter: 10,
                enabled: true
            }
        );
        assert_eq!(dest.sys.ram.get(0), Some(0xAA));
        assert!(
            dest.sys
                .ram
                .stamp
                .iter()
                .all(|&stamp| stamp == dest.counter - 1)
        );
    }

    #[test]
    fn positional_media_writes_xor_cells_and_rejects_excess_bitmap_bits() {
        let media = || MemBlock::media_backed(RAM, vec![0xC4; 65].into_boxed_slice());
        let mut source = machine(1, 1, media());
        let mut dest = machine(2, 1, media());
        assert!(source.sys.ram.set(64, 0xC0));
        let mut bytes = vec![0; size_bound(&source)];
        let mut scratch = Scratch::new(Scalars::default());
        encode(&source, Form::Positional, &mut bytes, &mut scratch).unwrap();
        let patch = HEADER + Scalars::WIRE_LEN;
        assert_eq!(&bytes[patch..patch + 2], &[0b10, 0x04]);
        assert!(bytes[patch + 2..].iter().all(|&byte| byte == 0));

        bytes[patch] = 0b100;
        assert_eq!(
            decode(&mut dest, Form::Positional, &bytes, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(dest.sys.ram.get(64), Some(0xC4));
        bytes[patch] = 0b10;
        decode(&mut dest, Form::Positional, &bytes, &mut scratch).unwrap();
        assert_eq!(dest.sys.ram.bytes(), source.sys.ram.bytes());
    }

    /// A consumer that copies everything, with no stamps (ADR-0003 §13, test 4).
    fn fresh_hash(live: &mut Synced<Machine>) -> StateHash {
        let mut scratch = Scratch::new(Scalars::default());
        let mut cache = HashCache::new(live, &mut scratch);
        hash(live, &mut cache, &mut scratch).unwrap()
    }

    fn three_pages() -> MemBlock {
        MemBlock::new(RAM, MemClass::Volatile, 2 * PAGE + 17)
    }

    #[test]
    fn every_write_path_stamps_each_page_it_touches() {
        type Write = fn(&mut MemBlock) -> bool;
        let mut live = machine(1, 1, three_pages());
        let mut scratch = Scratch::new(Scalars::default());
        let mut cache = HashCache::new(&live, &mut scratch);
        let mut slot = Slot::new(&live, Scalars::default());
        let end = 2 * PAGE + 17;
        // (write, the pages it must stamp)
        let writes: [(Write, &[usize]); 13] = [
            (|ram| ram.set(PAGE, 1), &[1]),
            (|ram| ram.set16(PAGE - 1, 0x0203), &[0, 1]),
            (|ram| ram.set16w(PAGE / 2, 0x0405), &[1]),
            (|ram| ram.set_lane(PAGE / 2 - 1, 0x0607, true, false), &[0]),
            (|ram| ram.set_lane(PAGE / 2 - 1, 0x0809, false, true), &[0]),
            (|ram| ram.set_lane(PAGE, 0x0A0B, true, true), &[2]),
            (|ram| ram.write(PAGE - 2, &[0x0C; 5]), &[0, 1]),
            (|ram| ram.fill(PAGE - 1, PAGE + 3, 0x0D), &[0, 1, 2]),
            (|ram| ram.fill(2 * PAGE, 17, 0x0E), &[2]),
            (|ram| ram.write(7, &[0x0F]), &[0]),
            (|ram| ram.write_array(PAGE - 3, [0x10; 4]), &[0, 1]),
            (|ram| ram.write_array(2 * PAGE - 4, [0x11; 4]), &[1]),
            (|ram| ram.write_array(2 * PAGE + 9, [0x12; 8]), &[2]),
        ];
        for (index, (write, pages)) in writes.into_iter().enumerate() {
            hash(&mut live, &mut cache, &mut scratch).unwrap();
            save(&mut live, &mut slot).unwrap();
            let before = live.sys.ram.bytes().to_vec();
            let synced = live.counter;
            assert!(write(&mut live.sys.ram), "write {index}");
            let stamped: Vec<usize> = (0..3)
                .filter(|&page| live.sys.ram.stamp[page] >= synced)
                .collect();
            assert_eq!(stamped, pages, "write {index}");
            // The incremental hash equals a hash from nothing.
            let after = hash(&mut live, &mut cache, &mut scratch).unwrap();
            assert_eq!(after, fresh_hash(&mut live), "write {index}");
            // An incremental restore equals a full one.
            load(&mut live, &mut slot).unwrap();
            assert_eq!(live.sys.ram.bytes(), before, "write {index}");
            assert!(write(&mut live.sys.ram), "write {index}");
        }

        // Zero length touches nothing, at offset 0, a page boundary and the end.
        let synced = live.counter;
        save(&mut live, &mut slot).unwrap();
        for at in [0, PAGE, end] {
            assert!(live.sys.ram.write(at, &[]));
            assert!(live.sys.ram.fill(at, 0, 0xFF));
        }
        assert!(live.sys.ram.set_lane(usize::MAX, 0xFFFF, false, false));
        assert!(live.sys.ram.stamp.iter().all(|&stamp| stamp <= synced));

        // Out of range changes nothing and says so.
        let image = live.sys.ram.bytes().to_vec();
        assert!(!live.sys.ram.set(end, 1));
        assert!(!live.sys.ram.set16(end - 1, 1));
        assert!(!live.sys.ram.set16w(end / 2, 1));
        assert!(!live.sys.ram.write(end - 1, &[1, 2]));
        assert!(!live.sys.ram.fill(usize::MAX, 2, 1));
        assert_eq!(live.sys.ram.get(end), None);
        assert_eq!(live.sys.ram.bytes(), image);
    }

    impl file::FileMachine for Machine {
        fn visit<V: file::Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), file::Error> {
            let schema = file::Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            };
            v.instance([0; 4], &schema, s)
        }
    }

    fn file_identity() -> file::Identity<'static> {
        file::Identity {
            major: 1,
            release: 1,
            power: file::PowerOn::default(),
            fields: &[],
            manifest: &[],
        }
    }

    fn file_image(live: &Synced<Machine>) -> Vec<u8> {
        let mut scratch = Scratch::new(Scalars::default());
        let (len, _) = file::buffer_requirements(live, &file_identity(), &mut scratch).unwrap();
        let mut bytes = vec![0; len];
        let len = file::encode(live, &file_identity(), &mut bytes, &mut scratch).unwrap();
        bytes.truncate(len);
        bytes
    }

    fn load_file(live: &mut Synced<Machine>, image: &[u8]) {
        file::decode(
            live,
            &file_identity(),
            image,
            &mut Scratch::new(Scalars::default()),
            &mut file::Directory::new(8),
            file::MediaPolicy::Require,
        )
        .unwrap();
    }

    fn positional_image(live: &Synced<Machine>) -> Vec<u8> {
        let mut bytes = vec![0; size_bound(live)];
        let mut scratch = Scratch::new(Scalars::default());
        encode(live, Form::Positional, &mut bytes, &mut scratch).unwrap();
        bytes
    }

    const LONG: usize = 9 * PAGE + 77;

    fn random_below(state: &mut u64, limit: usize) -> usize {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        usize::try_from(*state >> 33).unwrap() % limit
    }

    /// A copy of the block that only `delta` keeps up to date.
    struct Copied(Vec<u8>, Cursor);

    impl DeltaSink<Machine> for Copied {
        fn scalars(&mut self, _: &Scalars) {}
        fn page(&mut self, _: MemId, _: MemClass, page: usize, bytes: &[u8]) {
            self.0[page * PAGE..][..bytes.len()].copy_from_slice(bytes);
        }
    }

    #[test]
    fn a_held_cut_keeps_its_scalars_outside_the_slot() {
        let pointers = size_of::<(Time, Box<[Scalars]>, alloc::collections::BTreeMap<u8, u8>)>();
        assert_eq!(size_of::<undo::Held<Machine>>(), pointers);
    }

    #[test]
    fn held_bytes_count_the_heap_scalars_once_and_only_replaced_pages() {
        let mut live = machine(1, 1, ram());
        let mut slot = Slot::new(&live, Scalars::default());
        slot.hold();
        assert_eq!(slot.held_bytes(), 0);

        // The last page has just one byte. The first is still at its origin.
        assert!(live.sys.ram.set(PAGE, 1));
        save(&mut live, &mut slot).unwrap();
        slot.hold();
        assert_eq!(slot.held_bytes(), size_of::<Scalars>());
        for value in [2, 3] {
            live.sys.st.counter = u16::from(value);
            assert!(live.sys.ram.set(0, value));
            assert!(live.sys.ram.set(PAGE, value));
            save(&mut live, &mut slot).unwrap();
            slot.hold();
            assert_eq!(slot.held_bytes(), size_of::<Scalars>() + 1);
        }
        slot.release();
        assert_eq!(slot.held_bytes(), 0);
        load(&mut live, &mut slot).unwrap();
        assert_eq!(live.sys.st.counter, 1);
        assert_eq!(live.sys.ram.get(0), Some(0));
        assert_eq!(live.sys.ram.get(PAGE), Some(1));

        slot.hold();
        save_with_undo(&mut live, &mut slot).unwrap();
        assert_eq!(slot.held_bytes(), 0);
    }

    /// A block of zeros, and one with a base image that is not zero.
    fn origin_blocks() -> [fn() -> MemBlock; 2] {
        [
            || MemBlock::new(RAM, MemClass::Volatile, LONG),
            || {
                let base = (0..LONG).map(|at| (at / 64 % 251).to_le_bytes()[0]);
                MemBlock::media_backed(RAM, base.collect())
            },
        ]
    }

    /// ADR-0071, acceptance test 2: page origins are invisible. The same
    /// random work on a machine that knows them and on one whose pages all
    /// count as written gives the same bytes for every consumer.
    #[test]
    fn origin_pages_equal_written_pages_for_every_consumer() {
        for block in origin_blocks() {
            let mut knows = machine(1, 1, block());
            let mut plain = machine(2, 1, block());
            plain.sys.ram.stamp.fill(1);
            let mut slots = [0; 2].map(|_| Slot::new(&knows, Scalars::default()));
            let mut plain_slots = [0; 2].map(|_| Slot::new(&plain, Scalars::default()));
            save(&mut knows, &mut slots[0]).unwrap();
            save(&mut plain, &mut plain_slots[0]).unwrap();
            let mut filled = [true, false];
            let mut scratch = Scratch::new(Scalars::default());
            let mut cache = HashCache::new(&knows, &mut scratch);
            let mut image = file_image(&knows);
            let mut wire = positional_image(&knows);
            let mut copies = [0; 2].map(|_| Copied(vec![0; LONG], Cursor::default()));
            let mut state = 0x9E37_79B9_7F4A_7C15_u64;
            let mut random = |limit| random_below(&mut state, limit);
            for step in 0..600 {
                let (at, which) = (random(LONG), random(2));
                let len = random(2 * PAGE).min(LONG - at);
                match random(12) {
                    0 | 1 => {
                        for live in [&mut knows, &mut plain] {
                            assert!(live.sys.ram.set(at, 0x5A));
                        }
                    }
                    2 | 3 => {
                        for live in [&mut knows, &mut plain] {
                            assert!(live.sys.ram.fill(at, len, 0));
                        }
                    }
                    4 => {
                        save(&mut knows, &mut slots[which]).unwrap();
                        save(&mut plain, &mut plain_slots[which]).unwrap();
                        filled[which] = true;
                    }
                    5 if filled[which] => {
                        load(&mut knows, &mut slots[which]).unwrap();
                        load(&mut plain, &mut plain_slots[which]).unwrap();
                    }
                    6 => {
                        image = file_image(&knows);
                        wire = positional_image(&knows);
                    }
                    7 => {
                        load_file(&mut knows, &image);
                        load_file(&mut plain, &image);
                    }
                    8 => {
                        // The next consumer rebases the stamps. A fresh
                        // machine takes over from a slot of the old one.
                        knows.counter = u64::MAX;
                        plain.counter = u64::MAX;
                        if filled[which] {
                            knows = machine(3 + step, 1, block());
                            load(&mut knows, &mut slots[which]).unwrap();
                            load(&mut plain, &mut plain_slots[which]).unwrap();
                        }
                    }
                    9 => {
                        for live in [&mut knows, &mut plain] {
                            decode(live, Form::Positional, &wire, &mut scratch).unwrap();
                        }
                    }
                    10 => {
                        let page = at / PAGE;
                        let bytes = vec![random(2).to_le_bytes()[0]; PAGE.min(LONG - page * PAGE)];
                        let changed = knows.import_page(RAM, page, &bytes);
                        assert_eq!(changed, plain.import_page(RAM, page, &bytes));
                    }
                    11 => {
                        let patch = knows.sys.ram.export_media_patch();
                        assert_eq!(patch, plain.sys.ram.export_media_patch());
                        if let Some(patch) = patch {
                            assert!(plain.sys.ram.set(at, 0x77));
                            assert!(knows.sys.ram.set(at, 0x77));
                            knows.sys.ram.import_media_patch(&patch).unwrap();
                            plain.sys.ram.import_media_patch(&patch).unwrap();
                        }
                    }
                    _ => {}
                }
                assert_eq!(knows.sys.ram.bytes(), plain.sys.ram.bytes(), "step {step}");
                for (live, copy) in [&mut knows, &mut plain].into_iter().zip(&mut copies) {
                    let cursor = copy.1;
                    let pending = delta(live, &cursor, copy, &mut scratch);
                    ack(&mut copy.1, pending);
                    assert_eq!(copy.0, live.sys.ram.bytes(), "step {step}");
                }
                assert_eq!(file_image(&knows), file_image(&plain), "step {step}");
                assert_eq!(positional_image(&knows), positional_image(&plain));
                let root = hash(&mut knows, &mut cache, &mut scratch).unwrap();
                assert_eq!(root, fresh_hash(&mut plain), "step {step}");
                assert_eq!(root, fresh_hash(&mut knows), "step {step}");
                if filled[which] {
                    let roots = [&slots[which], &plain_slots[which]]
                        .map(|slot| hash_slot(slot).unwrap().root);
                    assert_eq!(roots[0], roots[1], "step {step}");
                }
            }
        }
    }

    /// ADR-0071 O2 to O6: nothing but a write ends the origin of a page.
    #[test]
    fn a_page_keeps_its_origin_until_it_is_written() {
        for block in origin_blocks() {
            let mut live = machine(1, 1, block());
            let mut slot = Slot::new(&live, Scalars::default());
            save(&mut live, &mut slot).unwrap();
            assert!(slot.blocks[0].origin.iter().all(|&origin| origin));
            assert_eq!(live.sys.ram.committed_pages(), 0);
            let empty = file_image(&live);
            fresh_hash(&mut live);
            load(&mut live, &mut slot).unwrap();
            load_file(&mut live, &empty);
            live.counter = u64::MAX;
            save(&mut live, &mut slot).unwrap();
            assert_eq!(live.sys.ram.stamp.as_ref(), [0; 10]);

            assert!(live.sys.ram.set(3 * PAGE, 9));
            let written = |live: &Synced<Machine>| -> Vec<usize> {
                let stamps = live.sys.ram.stamp.iter().enumerate();
                stamps
                    .filter(|page| *page.1 != 0)
                    .map(|page| page.0)
                    .collect()
            };
            assert_eq!(written(&live), [3]);
            let mut used = Slot::new(&live, Scalars::default());
            save(&mut live, &mut used).unwrap();
            assert_eq!(live.sys.ram.committed_pages(), used.committed_pages());
            // Going back writes the origin, and the page stays a written one:
            // a consumer that saw the change must see it go.
            load(&mut live, &mut slot).unwrap();
            assert_eq!(written(&live), [3]);
            assert_eq!(file_image(&live), empty);

            // Another machine takes only that page from the slot.
            let mut other = machine(2, 1, block());
            load(&mut other, &mut used).unwrap();
            assert_eq!(written(&other), [3]);
            assert_eq!(other.sys.ram.get(3 * PAGE), Some(9));
        }
    }

    #[test]
    fn clearing_memory_that_was_never_used_costs_nothing() {
        let mut live = machine(1, 1, MemBlock::new(RAM, MemClass::Volatile, LONG));
        assert!(live.sys.ram.set(PAGE + 5, 1));
        assert!(live.sys.ram.fill(7, 3 * PAGE, 0));
        assert_eq!(live.sys.ram.stamp.as_ref(), [0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(live.sys.ram.bytes().iter().all(|&byte| byte == 0));
        // Zeros over a base image are a change, and so is any other value.
        let [_, media] = origin_blocks();
        let mut live = machine(1, 1, media());
        assert!(live.sys.ram.fill(PAGE, 1, 0));
        assert_eq!(live.sys.ram.stamp[..3], [0, 1, 0]);
        // The range is checked as for any write.
        let mut ram = MemBlock::new(RAM, MemClass::Volatile, PAGE);
        assert!(!ram.fill(1, PAGE, 0));
        assert!(!ram.fill(usize::MAX, 2, 0));
        assert!(ram.fill(usize::MAX, 0, 0));
    }

    fn step_machine(live: &mut Synced<Machine>, state: &mut u64) {
        let mut random = |limit| random_below(state, limit);
        for _ in 0..random(4) {
            let at = random(LONG);
            let len = random(PAGE).min(LONG - at);
            let value = [0, 0x5A, 0xC4][random(3)];
            assert!(live.sys.ram.fill(at, len, value));
        }
        // A write that changes nothing.
        let at = random(LONG);
        let same = live.sys.ram.get(at).unwrap();
        assert!(live.sys.ram.set(at, same));
        live.sys.st.counter = u16::try_from(random(1000)).unwrap();
        live.sys.st.enabled = random(2) == 1;
        live.set_cut(Time::md(live.cut().edge + 1));
    }

    /// ADR-0071, acceptance tests 2, 4 and 5: the mirror and its records
    /// against full copies that use no stamps.
    #[test]
    fn records_lead_back_to_every_cut() {
        for block in origin_blocks() {
            let mut live = machine(1, 1, block());
            let mut mirror = Slot::new(&live, Scalars::default());
            assert_eq!(
                save_with_undo(&mut live, &mut mirror).err(),
                Some(StateError::Envelope)
            );
            save(&mut live, &mut mirror).unwrap();
            let mut copies = vec![(positional_image(&live), fresh_hash(&mut live))];
            let mut records: Vec<UndoRecord> = Vec::new();
            let mut state = 0xD1B5_4A32_D192_ED03_u64;
            for round in 0..200 {
                for _ in 0..=round % 7 {
                    step_machine(&mut live, &mut state);
                    // Another consumer in between must not disturb the mirror.
                    let root = fresh_hash(&mut live);
                    if round % 50 == 49 {
                        live.counter = u64::MAX;
                    }
                    records.push(save_with_undo(&mut live, &mut mirror).unwrap());
                    copies.push((positional_image(&live), root));
                    assert_eq!(hash_slot(&mirror).unwrap().root, root);
                    // Recovery points between two kept cuts (M2).
                    if round % 2 == 1 {
                        mirror.hold();
                        for _ in 0..round % 5 {
                            step_machine(&mut live, &mut state);
                            save(&mut live, &mut mirror).unwrap();
                            let point = fresh_hash(&mut live);
                            step_machine(&mut live, &mut state);
                            load(&mut live, &mut mirror).unwrap();
                            assert_eq!(fresh_hash(&mut live), point);
                        }
                    }
                }
                // The machine runs on, and then goes back further than that.
                step_machine(&mut live, &mut state);
                mirror.release();
                assert_eq!(hash_slot(&mirror).unwrap().root, copies.last().unwrap().1);
                let steps = (round * 5 % 11).min(records.len());
                let mut taken = records.split_off(records.len() - steps);
                copies.truncate(copies.len() - steps);
                if round % 3 == 0 && !taken.is_empty() {
                    let mut joined = taken.pop().unwrap();
                    while let Some(older) = taken.pop() {
                        joined = joined.join(&older).unwrap();
                    }
                    undo(&live, &mut mirror, &joined).unwrap();
                } else {
                    for record in taken.iter().rev() {
                        undo(&live, &mut mirror, record).unwrap();
                    }
                }
                let (image, root) = copies.last().unwrap();
                assert_eq!(hash_slot(&mirror).unwrap().root, *root, "round {round}");
                if round % 4 == 1 {
                    // A user state came in instead, and the mirror follows.
                    records.push(save_with_undo(&mut live, &mut mirror).unwrap());
                    copies.push((positional_image(&live), fresh_hash(&mut live)));
                } else {
                    load(&mut live, &mut mirror).unwrap();
                    assert_eq!(positional_image(&live), *image, "round {round}");
                    assert_eq!(fresh_hash(&mut live), *root, "round {round}");
                }
            }
        }
    }

    #[test]
    fn undo_counts_stamps_since_the_held_cut_once_even_for_equal_pages() {
        let mut live = machine(1, 1, three_pages());
        let mut mirror = Slot::new(&live, Scalars::default());
        save(&mut live, &mut mirror).unwrap();
        mirror.hold();
        assert!(live.sys.ram.set(0, 1));
        assert!(live.sys.ram.set(PAGE, 2));
        save(&mut live, &mut mirror).unwrap();
        assert!(live.sys.ram.set(0, 0));
        assert!(live.sys.ram.set(2 * PAGE, 0));
        let record = save_with_undo(&mut live, &mut mirror).unwrap();
        assert_eq!(mirror.undo_stamped(), Some(3));
        assert_eq!(record.pages(), 1);
        save_with_undo(&mut live, &mut mirror).unwrap();
        assert_eq!(mirror.undo_stamped(), Some(0));
    }

    #[test]
    fn undo_counts_writes_before_release_without_a_load() {
        let mut live = machine(1, 1, three_pages());
        let mut mirror = Slot::new(&live, Scalars::default());
        save(&mut live, &mut mirror).unwrap();
        mirror.hold();
        assert!(live.sys.ram.set(0, 1));
        assert!(live.sys.ram.set(PAGE, 0));
        save(&mut live, &mut mirror).unwrap();
        mirror.release();
        let record = save_with_undo(&mut live, &mut mirror).unwrap();
        assert_eq!(mirror.undo_stamped(), Some(2));
        assert_eq!(record.pages(), 1);
        save(&mut live, &mut mirror).unwrap();
        assert_eq!(mirror.undo_stamped(), None);
    }

    #[test]
    fn a_record_holds_only_what_differs() {
        let mut live = machine(1, 1, MemBlock::new(RAM, MemClass::Volatile, LONG));
        let mut mirror = Slot::new(&live, Scalars::default());
        save(&mut live, &mut mirror).unwrap();
        assert_eq!(mirror.committed_pages(), 0);
        assert!(live.sys.ram.set(PAGE, 0));
        live.set_cut(Time::md(1));
        let same = save_with_undo(&mut live, &mut mirror).unwrap();
        assert_eq!((same.pages(), mirror.committed_pages()), (0, 0));

        // The last page is short.
        assert!(live.sys.ram.write(9 * PAGE - 1, &[1, 2]));
        live.set_cut(Time::md(2));
        let there = save_with_undo(&mut live, &mut mirror).unwrap();
        assert_eq!((there.from(), there.to()), (Time::md(2), Time::md(1)));
        assert_eq!((there.pages(), mirror.committed_pages()), (2, 2));
        assert_eq!(there.bytes.len() - there.scalars, PAGE + 77);

        // Changed and changed back: the joined record is empty.
        assert!(live.sys.ram.fill(9 * PAGE - 1, 2, 0));
        live.set_cut(Time::md(3));
        let back = save_with_undo(&mut live, &mut mirror).unwrap();
        let joined = back.join(&there).unwrap();
        assert_eq!((joined.from(), joined.to()), (Time::md(3), Time::md(1)));
        assert_eq!(joined.pages(), 0);
        assert_eq!(there.join(&back), Err(StateError::Layout));
    }

    #[test]
    fn a_wrong_record_leaves_the_slot_alone() {
        let mut live = machine(1, 1, MemBlock::new(RAM, MemClass::Volatile, LONG));
        let mut mirror = Slot::new(&live, Scalars::default());
        save(&mut live, &mut mirror).unwrap();
        assert!(live.sys.ram.set(3, 3));
        live.sys.st.enabled = true;
        live.set_cut(Time::md(1));
        let good = save_with_undo(&mut live, &mut mirror).unwrap();
        let before = hash_slot(&mirror).unwrap().root;
        let mut refuse = |error, spoil: &dyn Fn(&mut UndoRecord)| {
            let mut record = good.clone();
            spoil(&mut record);
            assert_eq!(undo(&live, &mut mirror, &record), Err(error));
            assert_eq!(hash_slot(&mirror).unwrap().root, before);
            assert_eq!(mirror.cut, Time::md(1));
        };
        refuse(StateError::Envelope, &|record| record.from = Time::md(7));
        refuse(StateError::Layout, &|record| record.places[0].0.block = 1);
        refuse(StateError::Layout, &|record| record.places[0].0.page = 10);
        // The last page is shorter than the difference.
        refuse(StateError::Layout, &|record| record.places[0].0.page = 9);
        refuse(StateError::Layout, &|record| record.scalars += 1);
        refuse(StateError::Layout, &|record| record.bytes.push(0));
        refuse(StateError::Layout, &|record| drop(record.take_bytes()));
        // Not a boolean any more.
        refuse(StateError::InvalidScalar, &|record| record.bytes[2] = 8);
        let mut packed = good.clone();
        let mut bytes = packed.take_bytes();
        bytes.push(0);
        assert_eq!(packed.put_bytes(bytes.clone()), Err(StateError::Layout));
        bytes.pop();
        packed.put_bytes(bytes).unwrap();
        assert_eq!(packed, good);
        undo(&live, &mut mirror, &packed).unwrap();
        load(&mut live, &mut mirror).unwrap();
        assert_eq!((live.cut(), live.sys.ram.get(3)), (Time::md(0), Some(0)));
        assert!(!live.sys.st.enabled);
    }

    struct Recorder {
        scalars: Option<Scalars>,
        pages: Vec<usize>,
    }

    impl DeltaSink<Machine> for Recorder {
        fn scalars(&mut self, values: &Scalars) {
            self.scalars = Some(*values);
        }
        fn page(&mut self, id: MemId, class: MemClass, page: usize, bytes: &[u8]) {
            assert_eq!((id, class), (RAM, MemClass::Volatile));
            assert_eq!(bytes.len(), if page == 2 { 17 } else { PAGE });
            self.pages.push(page);
        }
    }

    #[test]
    #[should_panic(expected = "delta requires a canonical cut")]
    fn provisional_delta_is_rejected() {
        let mut live = machine(1, 1, three_pages());
        live.begin_provisional();
        let mut sink = Recorder {
            scalars: None,
            pages: Vec::new(),
        };
        delta(
            &mut live,
            &Cursor::default(),
            &mut sink,
            &mut Scratch::new(Scalars::default()),
        );
    }

    #[test]
    fn an_unacknowledged_delta_is_emitted_again_as_a_superset() {
        let mut live = machine(1, 1, three_pages());
        let mut scratch = Scratch::new(Scalars::default());
        let mut cursor = Cursor::default();
        let mut pages = |live: &mut Synced<Machine>, cursor: &Cursor| {
            let mut sink = Recorder {
                scalars: None,
                pages: Vec::new(),
            };
            let pending = delta(live, cursor, &mut sink, &mut scratch);
            assert_eq!(sink.scalars, Some(live.sys.st));
            (sink.pages, pending)
        };

        // A new consumer sees every page.
        let (first, pending) = pages(&mut live, &cursor);
        assert_eq!(first, [0, 1, 2]);
        ack(&mut cursor, pending);
        assert!(pages(&mut live, &cursor).0.is_empty());

        assert!(live.sys.ram.set(PAGE, 1));
        let (lost, _unacknowledged) = pages(&mut live, &cursor);
        assert_eq!(lost, [1]);
        assert!(live.sys.ram.set(0, 1));
        let (again, pending) = pages(&mut live, &cursor);
        assert_eq!(again, [0, 1]);
        ack(&mut cursor, pending);
        assert!(pages(&mut live, &cursor).0.is_empty());

        // A decode replaces every page for every consumer.
        let mut bytes = vec![0; size_bound(&live)];
        encode(&live, Form::Positional, &mut bytes, &mut scratch).unwrap();
        decode(&mut live, Form::Positional, &bytes, &mut scratch).unwrap();
        let mut sink = Recorder {
            scalars: None,
            pages: Vec::new(),
        };
        delta(&mut live, &cursor, &mut sink, &mut scratch);
        assert_eq!(sink.pages, [0, 1, 2]);
    }

    #[test]
    fn a_page_import_stamps_what_it_replaces_and_refuses_without_writing() {
        // Two full pages and a last page of 17 bytes.
        let mut live = machine(1, 1, three_pages());
        assert!(live.sys.ram.fill(0, 2 * PAGE + 17, 0x11));
        let mut scratch = Scratch::new(Scalars::default());
        let mut cache = HashCache::new(&live, &mut scratch);
        let mut slot = Slot::new(&live, Scalars::default());
        save(&mut live, &mut slot).unwrap();
        let before = hash(&mut live, &mut cache, &mut scratch).unwrap();
        let synced = live.counter;
        let other = MemId {
            path: [0; 4],
            key: 2,
        };

        let refusals: [(MemId, usize, &[u8], PageImportError); 5] = [
            (other, 0, &[0x22; PAGE], PageImportError::MissingBlock),
            (RAM, 3, &[0x22; 17], PageImportError::InvalidPage),
            (RAM, 1, &[0x22; PAGE - 1], PageImportError::InvalidLength),
            (RAM, 2, &[0x22; PAGE], PageImportError::InvalidLength),
            (RAM, 2, &[0x22; 16], PageImportError::InvalidLength),
        ];
        for (id, page, bytes, error) in refusals {
            assert_eq!(live.import_page(id, page, bytes), Err(error));
        }
        // An equal page is not an import: nothing is stamped.
        assert_eq!(live.import_page(RAM, 1, &[0x11; PAGE]), Ok(false));
        assert_eq!(live.import_page(RAM, 2, &[0x11; 17]), Ok(false));
        live.begin_provisional();
        assert_eq!(
            live.import_page(RAM, 2, &[0x22; 17]),
            Err(PageImportError::Provisional)
        );
        live.set_cut(Time::md(5));
        assert_eq!(live.counter, synced);
        assert!(live.sys.ram.stamp.iter().all(|&stamp| stamp < synced));
        assert!(live.sys.ram.bytes().iter().all(|&byte| byte == 0x11));

        // The short last page, then a full one.
        assert_eq!(live.import_page(RAM, 2, &[0x22; 17]), Ok(true));
        assert_eq!(live.import_page(RAM, 0, &[0x33; PAGE]), Ok(true));
        assert_eq!(live.cut(), Time::md(5));
        let stamped: Vec<usize> = (0..3)
            .filter(|&page| live.sys.ram.stamp[page] >= synced)
            .collect();
        assert_eq!(stamped, [0, 2]);
        assert_eq!(live.sys.ram.bytes()[PAGE - 1..=PAGE], [0x33, 0x11]);
        assert_eq!(
            live.sys.ram.bytes()[2 * PAGE - 1..],
            [&[0x11][..], &[0x22; 17]].concat()
        );

        // Every consumer sees the imported pages as changed (ADR-0003 §4).
        let after = hash(&mut live, &mut cache, &mut scratch).unwrap();
        assert_ne!(after, before);
        assert_eq!(after, fresh_hash(&mut live));
        let mut sink = Recorder {
            scalars: None,
            pages: Vec::new(),
        };
        let mut cursor = Cursor::default();
        let pending = delta(&mut live, &cursor, &mut sink, &mut scratch);
        ack(&mut cursor, pending);
        assert_eq!(live.import_page(RAM, 1, &[0x44; PAGE]), Ok(true));
        sink.pages.clear();
        let _ = delta(&mut live, &cursor, &mut sink, &mut scratch);
        assert_eq!(sink.pages, [1]);
        load(&mut live, &mut slot).unwrap();
        assert!(live.sys.ram.bytes().iter().all(|&byte| byte == 0x11));
        assert_eq!(hash(&mut live, &mut cache, &mut scratch).unwrap(), before);
    }

    #[test]
    fn hostile_buffers_are_refused_and_leave_the_hash_unchanged() {
        let mut source = machine(1, 1, three_pages());
        assert!(source.sys.ram.fill(0, 2 * PAGE + 17, 0x5A));
        let mut scratch = Scratch::new(Scalars::default());
        let mut good = vec![0; size_bound(&source)];
        encode(&source, Form::Positional, &mut good, &mut scratch).unwrap();

        let mut dest = machine(2, 1, three_pages());
        assert!(dest.sys.ram.set(3, 0x33));
        let untouched = fresh_hash(&mut dest);
        let mut refuse = |bytes: &[u8], expected: StateError| {
            assert_eq!(
                decode(&mut dest, Form::Positional, bytes, &mut scratch),
                Err(expected)
            );
            assert_eq!(fresh_hash(&mut dest), untouched);
        };

        for len in [0, 3, HEADER - 1, HEADER, HEADER + 2, good.len() - 1] {
            refuse(&good[..len], StateError::Truncated);
        }
        // Each header field in turn: magic, wire, total_len, epoch, schema, identity.
        for (at, expected) in [
            (0, StateError::Envelope),
            (5, StateError::Envelope),
            (9, StateError::Envelope),
            (13, StateError::Layout),
            (21, StateError::Layout),
            (37, StateError::Identity),
        ] {
            let mut bytes = good.clone();
            bytes[at] ^= 0x80;
            refuse(&bytes, expected);
        }
        // The cut's domain is an enum: an undeclared discriminant.
        let mut bytes = good.clone();
        bytes[HEADER - Time::WIRE_LEN] = 9;
        refuse(&bytes, StateError::InvalidScalar);
        // A deterministic scramble of the whole buffer.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..64 {
            let mut bytes = good.clone();
            for byte in bytes.iter_mut().take(HEADER + Scalars::WIRE_LEN) {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                *byte ^= state.to_be_bytes()[0];
            }
            assert!(decode(&mut dest, Form::Positional, &bytes, &mut scratch).is_err());
            assert_eq!(fresh_hash(&mut dest), untouched);
        }

        // Bytes after `total_len` are ignored, and the good buffer still loads.
        let mut long = good.clone();
        long.extend_from_slice(&[0xFF; 9]);
        decode(&mut dest, Form::Positional, &long, &mut scratch).unwrap();
        assert_eq!(fresh_hash(&mut dest), fresh_hash(&mut source));
    }

    #[test]
    fn block_layout_is_checked_when_a_machine_is_built() {
        struct Two(MemBlock, MemBlock, &'static [bool]);
        impl Stateful for Two {
            type Scalars = Scalars;
            type Config = ();
            const CHUNK: ChunkId = *b"TWO ";
            const VERSION: u16 = 1;
            fn config(&self) -> &() {
                &()
            }
            fn save_scalars(&self, _: &mut Scalars) {}
            fn load_scalars(&mut self, _: &Scalars) {}
            fn validate(_: &Scalars, (): &()) -> Result<(), StateError> {
                Ok(())
            }
            fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
                f(&self.0);
                f(&self.1);
            }
            fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
                for &second in self.2 {
                    f(if second { &mut self.1 } else { &mut self.0 });
                }
            }
        }
        let block = |key, class| MemBlock::new(MemId { path: [0; 4], key }, class, 8);
        let visit = |a, b, order| {
            Synced::new(
                Two(a, b, order),
                NonZeroU64::MIN,
                &MachineIdentity {
                    fingerprint: [0; 16],
                    behaviour_epoch: 1,
                    tables: 0,
                    continuations: &[],
                    host_event_capacity: 0,
                },
            )
            .map(|machine| machine.schema)
        };
        let volatile = MemClass::Volatile;
        let build = |a, b| visit(a, b, &[false, true]);
        for order in [
            &[true, false][..],
            &[false],
            &[false, true, true],
            &[false, false],
        ] {
            assert_eq!(
                visit(block(1, volatile), block(2, volatile), order),
                Err(StateError::Layout)
            );
        }
        let ordered = build(block(1, volatile), block(2, volatile)).unwrap();
        assert_eq!(
            build(block(2, volatile), block(1, volatile)).err(),
            Some(StateError::Layout)
        );
        assert_eq!(
            build(block(1, volatile), block(1, volatile)).err(),
            Some(StateError::Layout)
        );
        assert_eq!(
            build(block(0, volatile), block(1, volatile)).err(),
            Some(StateError::Layout)
        );
        // A media-backed block needs its base image to form a patch.
        assert_eq!(
            build(block(1, volatile), block(2, MemClass::MediaBacked)).err(),
            Some(StateError::Layout)
        );
        // Keys, classes and lengths are all in the schema digest.
        assert_ne!(
            build(block(1, volatile), block(3, volatile)).unwrap(),
            ordered
        );
        assert_ne!(
            build(block(1, volatile), block(2, MemClass::Durable)).unwrap(),
            ordered
        );
    }

    #[test]
    fn option_padding_and_range_checks() {
        #[derive(Clone, Copy, Default)]
        struct Index {
            index: Option<u16>,
            position: u8,
        }
        pod_struct!(Index { 1 => index: Option<u16>, 2 => position: u8 => 0..4 });
        let mut index = Index::default();
        assert_eq!(
            index.get(&mut &[0, 0, 1, 2][..]),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(
            index.get(&mut &[1, 0, 1, 4][..]),
            Err(StateError::InvalidScalar)
        );
        index.get(&mut &[1, 0, 1, 3][..]).unwrap();
        assert_eq!(index.index, Some(1));
        assert_eq!(index.position, 3);
    }
}

pub mod file;
mod undo;
pub use undo::{UndoRecord, save_with_undo, undo};
