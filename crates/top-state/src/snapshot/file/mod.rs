// SPDX-License-Identifier: MPL-2.0
//! Uncompressed ADR-0003 File images. The frontend owns the buffers.
//! The bytes are specified in `docs/specs/STATE-FILE-FORMAT.md`; a change
//! here that the document does not describe fails
//! `tools/tests/test_state_file_format.py`.
//! At construction, allocate scalar scratch, a directory and a buffer with
//! [`buffer_requirements`]. Pass the same ordered config fields, manifest and power-on
//! identity to both ends. The fingerprint supplied to `Synced::new` must
//! cover those values, including every writable block's base image.
//! Save at a confirmed frame cut, after the provisional scheduler pass.
//! Persist the prefix length returned by [`encode`]. After [`decode`], pass
//! the load report to the integrity gate before accepting movie or netplay input.
//! Implement `FileMachine` on the composition to enumerate each chip's
//! persisted representation and validate the resulting media selection.
mod format;
use super::{Scratch, Synced};
use crate::xxh64::Xxh64;
use crate::{
    ChunkId, FieldDef, Get, MemBlock, MemClass, PAGE, Pod, Put, ScalarState, StateError, Stateful,
    xxh64,
};
use alloc::vec::Vec;
use format::{Entry, Sink, Writer, take};
use top_time::Time;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub tag: ChunkId,
    pub path: [u8; 4],
    pub kind: u8,
}
const IDENTITY: Key = Key {
    tag: *b"IDEN",
    path: [0; 4],
    kind: 0,
};
const END: Key = Key {
    tag: *b"END ",
    path: [0; 4],
    kind: 0,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Malformed,
    /// A recognized container version predating the supported format.
    OlderFormat(u16),
    Capacity,
    Newer,
    Major,
    Checksum(Key),
    Missing(Key),
    Unknown(Key),
    Duplicate(Key),
    SchemaDrift(Key),
    MissingMigration(Key, u16),
    Identity(&'static str),
    Manifest(usize),
    MediaUnavailable(usize),
    Continuation(Key, u16),
    /// The payload of this chunk is not a valid encoding of its layout.
    Payload(Key, StateError),
    Scalar(StateError),
}
impl From<StateError> for Error {
    fn from(e: StateError) -> Self {
        Self::Scalar(e)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Compatibility {
    Exact,
    Migrated,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadReport {
    pub compatibility: Compatibility,
    pub tainted: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaPolicy {
    Require,
    AllowUnavailable,
}

/// The first four bytes of every File image (`docs/specs/STATE-FILE-FORMAT.md` §1).
pub const MAGIC: [u8; 4] = *b"TOPS";

/// The container version in the header. Version 2 changes CPU addresses.
const FORMAT: u16 = 2;

fn header(mut bytes: &[u8], max_epoch: u32) -> Result<(u32, u64, &[u8]), Error> {
    if Get::get::<4>(&mut bytes)? != MAGIC {
        return Err(Error::Malformed);
    }
    match u16::from_be_bytes(Get::get(&mut bytes)?) {
        FORMAT => {}
        0 => return Err(Error::Malformed),
        older if older < FORMAT => return Err(Error::OlderFormat(older)),
        _ => return Err(Error::Newer),
    }
    let epoch = u32::from_be_bytes(Get::get(&mut bytes)?);
    if epoch > max_epoch {
        return Err(Error::Newer);
    }
    let schema = u64::from_be_bytes(Get::get(&mut bytes)?);
    if u32::from_be_bytes(Get::get(&mut bytes)?) != 0 {
        return Err(Error::Malformed);
    }
    Ok((epoch, schema, bytes))
}

/// Read the behaviour epoch from a supported File envelope.
///
/// # Errors
/// Refuses a truncated or unsupported envelope.
pub fn image_epoch(input: &[u8]) -> Result<u32, Error> {
    header(input, u32::MAX).map(|(epoch, _, _)| epoch)
}

/// Find the used File prefix through the END frame in a fixed-size buffer.
/// Only framing is checked here. Pass the prefix to [`decode`] for validation.
///
/// # Errors
/// Refuses an unsupported header, missing END or a frame outside the buffer.
pub fn image_len(input: &[u8]) -> Result<usize, Error> {
    let (_, _, chunks) = header(input, u32::MAX)?;
    format::image_len(input, chunks)
}

/// Opaque data owned by the session, with a kind of 0x80 or above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionChunk<'a> {
    pub key: Key,
    pub version: u16,
    pub layout: u64,
    pub payload: &'a [u8],
}

impl SessionChunk<'_> {
    /// Extra space for this chunk beyond the core's File size bound.
    ///
    /// # Errors
    /// Refuses a payload too long for the wire or host.
    pub fn encoded_len(&self) -> Result<usize, Error> {
        u32::try_from(self.payload.len()).map_err(|_| Error::Capacity)?;
        format::OVERHEAD
            .checked_add(self.payload.len())
            .ok_or(Error::Capacity)
    }
}

pub const DEFAULT_SEED: u64 = 0x546f_7765_724f_6650;
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum FillProfile {
    #[default]
    Seeded,
    Zeros,
    Ones,
}
#[derive(Clone, Copy, Debug)]
pub struct PowerOn {
    pub seed: u64,
    pub profile: FillProfile,
}
impl Default for PowerOn {
    fn default() -> Self {
        Self {
            seed: DEFAULT_SEED,
            profile: FillProfile::Seeded,
        }
    }
}
impl PowerOn {
    /// Fill of a block of hardware RAM of 1 MiB or more in a new family
    /// (ADR-0071 §2.2): the first 64 bytes of [`Self::byte`] in each 4 KiB
    /// page, repeated through the page. Unwritten pages still differ from each
    /// other, and a compressed file of them is small.
    ///
    /// Frozen, like [`Self::byte`]. A family that has an identity keeps the
    /// fill it was made with.
    #[must_use]
    pub fn page_byte(self, path: [u8; 4], kind: u8, key: u16, offset: u64) -> u8 {
        self.byte(path, kind, key, offset & !0xfc0)
    }

    #[must_use]
    pub fn byte(self, path: [u8; 4], kind: u8, key: u16, offset: u64) -> u8 {
        fn mix(x: u64) -> u64 {
            let z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        let [a, b, c, d] = path;
        let [hi, lo] = key.to_be_bytes();
        let id = u64::from_be_bytes([a, b, c, d, kind, hi, lo, 1]);
        match self.profile {
            FillProfile::Zeros => 0,
            FillProfile::Ones => 255,
            FillProfile::Seeded => {
                mix(mix(mix(self.seed) ^ id) ^ (offset / 8)).to_be_bytes()[(offset % 8) as usize]
            }
        }
    }
}
pub struct IdentityField<'a> {
    pub name: &'static str,
    pub bytes: &'a [u8],
}
pub struct Medium {
    pub hash: [u8; 32],
    pub len: u64,
}
pub struct Identity<'a> {
    pub major: u16,
    pub release: u32,
    pub power: PowerOn,
    pub fields: &'a [IdentityField<'a>],
    pub manifest: &'a [Medium],
}
const ID_FORMAT:&[u8]=b"epoch:u32 schema:u64 major:u16 release:u32 seed:u64 profile:u8 fields:u16 (name:u16+bytes value:u32+bytes)* media:u16 (sha256 len:u64)* fingerprint:16 cut:Time";
fn end_layout() -> u64 {
    xxh64(0, b"count:u32")
}
fn write_identity(
    id: &Identity<'_>,
    envelope: (u32, u64),
    fingerprint: [u8; 16],
    cut: Time,
    w: &mut impl Put,
) -> Result<(), Error> {
    envelope.0.put(w);
    envelope.1.put(w);
    id.major.put(w);
    id.release.put(w);
    id.power.seed.put(w);
    (id.power.profile as u8).put(w);
    u16::try_from(id.fields.len())
        .map_err(|_| Error::Capacity)?
        .put(w);
    for field in id.fields {
        u16::try_from(field.name.len())
            .map_err(|_| Error::Capacity)?
            .put(w);
        w.put(field.name.as_bytes());
        u32::try_from(field.bytes.len())
            .map_err(|_| Error::Capacity)?
            .put(w);
        w.put(field.bytes);
    }
    u16::try_from(id.manifest.len())
        .map_err(|_| Error::Capacity)?
        .put(w);
    for m in id.manifest {
        w.put(&m.hash);
        m.len.put(w);
    }
    w.put(&fingerprint);
    super::put_cut(cut, w);
    Ok(())
}
fn check_identity(
    id: &Identity<'_>,
    envelope: (u32, u64),
    fingerprint: [u8; 16],
    mut b: &[u8],
) -> Result<Time, Error> {
    if u32::from_be_bytes(Get::get(&mut b)?) != envelope.0
        || u64::from_be_bytes(Get::get(&mut b)?) != envelope.1
    {
        return Err(Error::Malformed);
    }
    if u16::from_be_bytes(Get::get(&mut b)?) != id.major {
        return Err(Error::Major);
    }
    if u32::from_be_bytes(Get::get(&mut b)?) > id.release {
        return Err(Error::Newer);
    }
    if u64::from_be_bytes(Get::get(&mut b)?) != id.power.seed {
        return Err(Error::Identity("power-on seed"));
    }
    if Get::get(&mut b)? != [id.power.profile as u8] {
        return Err(Error::Identity("power-on profile"));
    }
    if usize::from(u16::from_be_bytes(Get::get(&mut b)?)) != id.fields.len() {
        return Err(Error::Identity("configuration field count"));
    }
    for field in id.fields {
        let n = u16::from_be_bytes(Get::get(&mut b)?) as usize;
        if take(&mut b, n)? != field.name.as_bytes() {
            return Err(Error::Identity(field.name));
        }
        let n = u32::from_be_bytes(Get::get(&mut b)?) as usize;
        if take(&mut b, n)? != field.bytes {
            return Err(Error::Identity(field.name));
        }
    }
    if usize::from(u16::from_be_bytes(Get::get(&mut b)?)) != id.manifest.len() {
        return Err(Error::Identity("manifest length"));
    }
    for (index, m) in id.manifest.iter().enumerate() {
        if Get::get::<32>(&mut b)? != m.hash || u64::from_be_bytes(Get::get(&mut b)?) != m.len {
            return Err(Error::Manifest(index));
        }
    }
    if Get::get::<16>(&mut b)? != fingerprint {
        return Err(Error::Identity("fingerprint"));
    }
    let cut = super::get_cut(&mut b)?;
    if !b.is_empty() {
        return Err(Error::Malformed);
    }
    Ok(cut)
}

/// Check a File's framing, checksums and identity without importing it.
///
/// # Errors
/// Returns the same framing and identity errors as a File decode.
pub fn validate_identity(
    input: &[u8],
    id: &Identity<'_>,
    fingerprint: [u8; 16],
    directory: &mut Directory,
) -> Result<(), Error> {
    let (epoch, schema, chunks) = header(input, id.release)?;
    format::directory(input, chunks, &mut directory.0)?;
    let mut reader = Reader {
        input,
        entries: &mut directory.0,
        compatibility: Compatibility::Exact,
    };
    check_identity(
        id,
        (epoch, schema),
        fingerprint,
        reader.fixed(IDENTITY, xxh64(0, ID_FORMAT))?,
    )?;
    Ok(())
}

/// A trailing array whose field length determines the number of entries.
#[must_use]
pub fn section_len<T: Pod>(entries: &[T]) -> usize {
    7usize.saturating_add(entries.len().saturating_mul(T::FILE_LEN))
}

pub fn describe_section<T: Pod>(id: u16, w: &mut impl Put) {
    w.put(b"section(");
    id.put(w);
    T::describe_file(w);
    w.put(b")");
}

pub fn put_section<T: Pod>(id: u16, entries: &[T], w: &mut impl Put) {
    let mut field = FieldDef::of::<[T; 0]>(id);
    field.len = entries.len().saturating_mul(T::FILE_LEN);
    field.write(w);
    for entry in entries {
        entry.put_file(w);
    }
}

/// # Errors
/// Rejects a mismatched field, a partial entry or an invalid payload.
pub fn get_section<T: Pod + Default>(id: u16, r: &mut impl Get) -> Result<Vec<T>, StateError> {
    if u16::from_be_bytes(r.get()?) != id || r.get()? != [<[T; 0]>::WIRE] {
        return Err(StateError::Layout);
    }
    let len = u32::from_be_bytes(r.get()?) as usize;
    if T::FILE_LEN == 0 || len % T::FILE_LEN != 0 {
        return Err(StateError::Layout);
    }
    let mut entries = Vec::new();
    for _ in 0..len / T::FILE_LEN {
        let mut entry = T::default();
        entry.get_file(r)?;
        entries.push(entry);
    }
    Ok(entries)
}

/// Per-chip format. A migration decodes its immediate predecessor with
/// `Prior::decode`, then maps that typed value into the current representation.
pub type Migration<T> = fn(Prior<'_>, &mut T) -> Result<(), Error>;

pub struct Schema<T: ScalarState> {
    pub tag: ChunkId,
    pub version: u16,
    pub previous: Option<Migration<T>>,
}
/// The layout digest a File chunk of `T` carries: XXH64 of its File
/// descriptor. Table lengths are not in it.
#[must_use]
pub fn layout<T: ScalarState>() -> u64 {
    let mut h = Xxh64::new(0);
    T::describe_file_scalars(&mut h);
    h.finish()
}
#[derive(Clone, Copy)]
pub struct Prior<'a> {
    key: Key,
    version: u16,
    layout: u64,
    bytes: &'a [u8],
    target: u16,
}
impl Prior<'_> {
    /// # Errors
    /// Rejects drift, missing steps and invalid scalar encodings.
    pub fn decode<T: ScalarState>(self, schema: &Schema<T>, value: &mut T) -> Result<(), Error> {
        if schema.tag != self.key.tag || schema.version != self.target {
            return Err(Error::MissingMigration(self.key, self.target));
        }
        if self.version > self.target {
            return Err(Error::Newer);
        }
        if self.version == self.target {
            locked(self.key, self.target, layout::<T>())?;
            if self.layout != layout::<T>() {
                return Err(Error::SchemaDrift(self.key));
            }
            let mut b = self.bytes;
            value
                .read_file_scalars(&mut b)
                .map_err(|e| Error::Payload(self.key, e))?;
            if !b.is_empty() {
                return Err(Error::Payload(self.key, StateError::Layout));
            }
            return Ok(());
        }
        schema
            .previous
            .ok_or(Error::MissingMigration(self.key, self.target - 1))?(
            Self {
                target: self.target - 1,
                ..self
            },
            value,
        )
    }
}

pub trait Visitor {
    /// # Errors
    /// A missing or incompatible instance aborts the whole operation.
    fn instance<T: Pod>(
        &mut self,
        path: [u8; 4],
        schema: &Schema<T>,
        value: &mut T,
    ) -> Result<(), Error> {
        self.section(path, schema, value)
    }
    /// Visit an entire scalar chunk, including any variable section.
    /// # Errors
    /// Visitors supporting only fixed instances reject variable sections.
    fn section<T: ScalarState>(
        &mut self,
        _: [u8; 4],
        _: &Schema<T>,
        _: &mut T,
    ) -> Result<(), Error> {
        Err(Error::Scalar(StateError::Layout))
    }
    fn reading(&self) -> bool;
    fn migrated(&mut self);
    /// Resolve the saved address and carry its migration status into the load report.
    /// # Errors
    /// Rejects incompatible revisions and out-of-bounds steps.
    fn resume<T>(
        &mut self,
        cpu: Key,
        saved: Continuation,
        current: Option<(u64, u32)>,
        exact: impl FnOnce(Continuation) -> Option<T>,
        older: impl FnOnce(Continuation) -> Option<T>,
    ) -> Result<T, Error> {
        let (value, compatibility) = saved.resolve(cpu, current, exact, older)?;
        if compatibility == Compatibility::Migrated {
            self.migrated();
        }
        Ok(value)
    }
}
pub trait FileMachine: Stateful {
    /// Visit every scalar instance exactly once. CPUs use stable forms and
    /// local steps here. On read, translate them into the runtime table indices.
    /// # Errors
    /// Rejects incompatible continuations and propagates visitor errors.
    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error>;
    /// Visit the scalar instances selected by the mounted profile.
    ///
    /// # Errors
    /// As for [`Self::visit`].
    fn visit_configured<V: Visitor>(&self, s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        Self::visit(s, v)
    }

    /// Alternate boot fingerprint for an older File epoch with a known migration.
    fn prior_file_fingerprint(&self, _epoch: u32) -> Option<[u8; 16]> {
        None
    }

    /// Whether a File block also needs the composition's Positional wire validation.
    fn needs_block_wire(&self, _id: crate::MemId) -> bool {
        false
    }
    /// Validate the imported scalars against the identity chunk's cut.
    /// # Errors
    /// Refuses invalid scalars and composition-specific timing inconsistencies.
    fn validate_image(
        s: &Self::Scalars,
        config: &Self::Config,
        cut: Time,
    ) -> Result<(), StateError> {
        Self::validate_cut(s, config, cut)
    }
    /// Whether this running machine takes the File. Its scalars are valid here
    /// and nothing has changed yet. Every load of a File asks, one of the same
    /// run too. Going back to a snapshot in memory does not.
    /// # Errors
    /// Refuses a File of a machine with something else in a socket.
    fn admits_file(&self, _s: &Self::Scalars) -> Result<(), StateError> {
        Ok(())
    }
    /// Index of a selected manifest entry the host cannot currently supply.
    fn unavailable(_s: &Self::Scalars, _config: &Self::Config) -> Option<usize> {
        None
    }
}

/// Returns the registered File digest for a raw chunk tag and version.
/// All memory blocks use the tag `*b"MEM "`.
#[must_use]
pub fn locked_layout(tag: ChunkId, version: u16) -> Option<u64> {
    let lookup = (u32::from_be_bytes(tag), version);
    super::LAYOUTS
        .binary_search_by_key(&lookup, |e| e.0)
        .ok()
        .map(|i| super::LAYOUTS[i].1)
}

/// Check a File layout in a registration test.
///
/// # Panics
/// Reports the expected registry row when the layout is missing or differs.
#[track_caller]
pub fn assert_locked_layout(tag: ChunkId, version: u16, digest: u64) {
    assert_eq!(
        locked_layout(tag, version),
        Some(digest),
        "expected schema row: {:08x} {version} {digest:016x}",
        u32::from_be_bytes(tag)
    );
}

fn locked(key: Key, version: u16, digest: u64) -> Result<(), Error> {
    // All block keys share a single payload schema.
    let tag = if key.kind == 2 { *b"MEM " } else { key.tag };
    if locked_layout(tag, version) == Some(digest) {
        Ok(())
    } else {
        Err(Error::SchemaDrift(key))
    }
}

fn scalar_key(path: [u8; 4], tag: ChunkId) -> Key {
    Key { tag, path, kind: 1 }
}
impl Visitor for Writer<'_> {
    fn section<T: ScalarState>(
        &mut self,
        path: [u8; 4],
        schema: &Schema<T>,
        v: &mut T,
    ) -> Result<(), Error> {
        self.chunk(
            scalar_key(path, schema.tag),
            schema.version,
            layout::<T>(),
            |w| v.write_file_scalars(w),
        )
    }
    fn reading(&self) -> bool {
        false
    }
    fn migrated(&mut self) {}
}

fn block_key(b: &MemBlock) -> Key {
    Key {
        tag: [b'M', b'E', b'M', b.id().key],
        path: b.id().path,
        kind: 2,
    }
}
fn block_layout() -> u64 {
    xxh64(0, b"key:u8 class:u8 len:u32 form:u8 bitmap cells")
}
/// # Errors
/// Returns Capacity if the output buffer is too small. Use the returned
/// prefix only. File decoders require END to coincide with the end of input.
pub fn encode<S: FileMachine>(
    machine: &Synced<S>,
    id: &Identity<'_>,
    out: &mut [u8],
    scratch: &mut Scratch<S>,
) -> Result<usize, Error> {
    encode_with_session(machine, id, out, scratch, &[])
}

/// Save the core File image with opaque session chunks before END.
///
/// # Errors
/// Refuses provisional cuts, invalid or duplicate chunk keys, unregistered
/// core layouts and insufficient output space.
pub fn encode_with_session<S: FileMachine>(
    machine: &Synced<S>,
    id: &Identity<'_>,
    out: &mut [u8],
    scratch: &mut Scratch<S>,
    session: &[SessionChunk<'_>],
) -> Result<usize, Error> {
    machine.canonical()?;
    for (index, chunk) in session.iter().enumerate() {
        if chunk.key.kind < 0x80 || chunk.key.tag == END.tag {
            return Err(Error::Unknown(chunk.key));
        }
        if session[..index].iter().any(|other| other.key == chunk.key) {
            return Err(Error::Duplicate(chunk.key));
        }
        chunk.encoded_len()?;
    }
    let mut w = Writer {
        sink: Sink {
            bytes: out,
            used: 0,
            full: false,
        },
        count: 0,
    };
    w.sink.put(&MAGIC);
    FORMAT.put(&mut w.sink);
    machine.behaviour_epoch.put(&mut w.sink);
    machine.schema.put(&mut w.sink);
    0u32.put(&mut w.sink);
    let mut result = Ok(());
    w.chunk(IDENTITY, 1, xxh64(0, ID_FORMAT), |sink| {
        result = write_identity(
            id,
            (machine.behaviour_epoch, machine.schema),
            machine.identity,
            machine.cut,
            sink,
        );
    })?;
    result?;
    machine.sys.save_scalars(&mut scratch.0);
    machine.sys.visit_configured(&mut scratch.0, &mut w)?;
    let mut blocks = Ok(());
    machine.sys.blocks(|b| {
        blocks =
            blocks.and_then(|()| w.chunk(block_key(b), 1, block_layout(), |sink| b.put_file(sink)));
    });
    blocks?;
    for chunk in session {
        w.chunk(chunk.key, chunk.version, chunk.layout, |sink| {
            sink.put(chunk.payload);
        })?;
    }
    let count = w.count;
    w.chunk(END, 1, end_layout(), |sink| count.put(sink))?;
    Ok(w.sink.used)
}

pub struct Directory(Vec<Entry>);
impl Directory {
    /// Reserve a caller-specified number of entries.
    /// # Errors
    /// Returns Capacity for an unrepresentable or unavailable allocation.
    pub fn try_new(max_chunks: usize) -> Result<Self, Error> {
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(max_chunks)
            .map_err(|_| Error::Capacity)?;
        Ok(Self(entries))
    }

    /// Allocate once at construction. Include space for accepted session chunks.
    #[must_use]
    pub fn new(max_chunks: usize) -> Self {
        Self(Vec::with_capacity(max_chunks))
    }

    fn session_chunks<'a>(
        &'a self,
        input: &'a [u8],
    ) -> impl Iterator<Item = SessionChunk<'a>> + 'a {
        self.0
            .iter()
            .filter(|entry| entry.key.kind >= 0x80)
            .map(|entry| SessionChunk {
                key: entry.key,
                version: entry.version,
                layout: entry.layout,
                payload: &input[entry.payload.clone()],
            })
    }
}
struct Reader<'a> {
    input: &'a [u8],
    entries: &'a mut [Entry],
    compatibility: Compatibility,
}
impl<'a> Reader<'a> {
    fn entry(&mut self, key: Key) -> Result<&mut Entry, Error> {
        let idx = self
            .entries
            .binary_search_by_key(&key, |entry| entry.key)
            .map_err(|_| Error::Missing(key))?;
        let e = &mut self.entries[idx];
        if e.seen {
            return Err(Error::Duplicate(key));
        }
        e.seen = true;
        Ok(e)
    }
    fn fixed(&mut self, key: Key, digest: u64) -> Result<&'a [u8], Error> {
        let input = self.input;
        let e = self.entry(key)?;
        if e.version > 1 {
            return Err(Error::Newer);
        }
        if e.version != 1 {
            return Err(Error::MissingMigration(key, e.version));
        }
        locked(key, 1, digest)?;
        if e.layout != digest {
            return Err(Error::SchemaDrift(key));
        }
        Ok(&input[e.payload.clone()])
    }
}
impl Visitor for Reader<'_> {
    fn section<T: ScalarState>(
        &mut self,
        path: [u8; 4],
        schema: &Schema<T>,
        value: &mut T,
    ) -> Result<(), Error> {
        let input = self.input;
        let key = scalar_key(path, schema.tag);
        let e = self.entry(key)?;
        let prior = Prior {
            key,
            version: e.version,
            layout: e.layout,
            bytes: &input[e.payload.clone()],
            target: schema.version,
        };
        prior.decode(schema, value)?;
        if prior.version < schema.version {
            self.migrated();
        }
        Ok(())
    }
    fn reading(&self) -> bool {
        true
    }
    fn migrated(&mut self) {
        self.compatibility = Compatibility::Migrated;
    }
}

/// # Errors
/// Every error precedes the first write to the machine. The supplied
/// directory and scalar scratch may be reused immediately after refusal.
pub fn decode<S: FileMachine>(
    machine: &mut Synced<S>,
    id: &Identity<'_>,
    input: &[u8],
    scratch: &mut Scratch<S>,
    directory: &mut Directory,
    policy: MediaPolicy,
) -> Result<LoadReport, Error> {
    decode_checked(machine, id, input, scratch, directory, policy, |_| Ok(()))
}

/// Decode a File with an additional host-side check on its declared
/// machine cut, before committing any state.
///
/// # Errors
/// As for [`decode`], or the error returned by the host check.
pub fn decode_checked<S: FileMachine>(
    machine: &mut Synced<S>,
    id: &Identity<'_>,
    input: &[u8],
    scratch: &mut Scratch<S>,
    directory: &mut Directory,
    policy: MediaPolicy,
    check_cut: impl FnOnce(Time) -> Result<(), Error>,
) -> Result<LoadReport, Error> {
    let (epoch, source_schema, b) = header(input, machine.behaviour_epoch)?;
    format::directory(input, b, &mut directory.0)?;
    let mut r = Reader {
        input,
        entries: &mut directory.0,
        compatibility: Compatibility::Exact,
    };
    // The writer's schema digest is not compared with this machine's: a
    // File is exact when the epoch, every chunk version and every
    // continuation key agree (§6.2), and a regenerated table moves the
    // digest without moving any of them.
    let fingerprint = if epoch == machine.behaviour_epoch {
        machine.identity
    } else {
        r.migrated();
        machine
            .sys
            .prior_file_fingerprint(epoch)
            .unwrap_or(machine.identity)
    };
    let cut = check_identity(
        id,
        (epoch, source_schema),
        fingerprint,
        r.fixed(IDENTITY, xxh64(0, ID_FORMAT))?,
    )?;
    check_cut(cut)?;
    machine.sys.save_scalars(&mut scratch.0);
    machine.sys.visit_configured(&mut scratch.0, &mut r)?;
    S::validate_image(&scratch.0, machine.sys.config(), cut)?;
    machine.sys.validate_attachments(&scratch.0)?;
    machine.sys.admits_file(&scratch.0)?;
    let unavailable = S::unavailable(&scratch.0, machine.sys.config());
    if let Some(index) = unavailable {
        if index >= id.manifest.len() || policy == MediaPolicy::Require {
            return Err(Error::MediaUnavailable(index));
        }
    }
    let mut valid: Result<(), Error> = Ok(());
    machine.sys.blocks(|block| {
        valid = valid.and_then(|()| {
            let key = block_key(block);
            let payload = r.fixed(key, block_layout())?;
            block
                .validate_file(payload)
                .map_err(|_| Error::Payload(key, StateError::Layout))?;
            if machine.sys.needs_block_wire(block.id()) {
                machine
                    .sys
                    .validate_block_wire(block.id(), &block.file_wire(payload), &scratch.0, cut)
                    .map_err(|err| Error::Payload(key, err))?;
            }
            Ok(())
        });
    });
    valid?;
    if let Some(e) = r.entries.iter().find(|e| !e.seen && e.key.kind < 0x80) {
        return Err(Error::Unknown(e.key));
    }
    let report = LoadReport {
        compatibility: r.compatibility,
        tainted: unavailable.is_some(),
    };
    machine.advance();
    machine.sys.blocks_mut(|block| {
        // Immutable input and the fixed block topology validated above.
        if let Ok(i) = r.entries.binary_search_by_key(&block_key(block), |e| e.key) {
            block.import_file(&input[r.entries[i].payload.clone()]);
        }
    });
    machine.sys.load_scalars(&scratch.0);
    machine.set_cut(cut);
    machine.advance();
    Ok(report)
}

/// Load a File image and lend the validated session chunks in key order.
///
/// # Errors
/// As for [`decode`]. Session payload interpretation is the caller's job.
pub fn decode_with_session<'a, S: FileMachine>(
    machine: &mut Synced<S>,
    id: &Identity<'_>,
    input: &'a [u8],
    scratch: &mut Scratch<S>,
    directory: &'a mut Directory,
    policy: MediaPolicy,
) -> Result<
    (
        LoadReport,
        impl Iterator<Item = SessionChunk<'a>> + use<'a, S>,
    ),
    Error,
> {
    let report = decode(machine, id, input, scratch, directory, policy)?;
    Ok((report, directory.session_chunks(input)))
}

/// Lend a File image's session chunks in key order, without a machine. A
/// slot list reads its `META` and `THMB` this way, and a session can look
/// at its own chunks before it commits a load.
///
/// The container header, every chunk frame and checksum, the `END ` count
/// and the absence of bytes after it are checked as [`decode`] checks
/// them. Core chunks are not interpreted: an image that passes here may
/// still be refused by the machine it is loaded into.
///
/// # Errors
/// Refuses an unsupported header, a malformed or duplicated frame, a
/// failed checksum, and more chunks than `directory` reserves.
pub fn session_chunks<'a>(
    input: &'a [u8],
    directory: &'a mut Directory,
) -> Result<impl Iterator<Item = SessionChunk<'a>> + use<'a>, Error> {
    let (_, _, chunks) = header(input, u32::MAX)?;
    format::directory(input, chunks, &mut directory.0)?;
    Ok(directory.session_chunks(input))
}

struct Bound(usize, usize);
impl Put for Bound {
    fn put(&mut self, bytes: &[u8]) {
        self.0 = self.0.saturating_add(bytes.len());
    }
}
impl Visitor for Bound {
    fn section<T: ScalarState>(
        &mut self,
        _: [u8; 4],
        _: &Schema<T>,
        value: &mut T,
    ) -> Result<(), Error> {
        self.1 += 1;
        u32::try_from(value.file_len()).map_err(|_| Error::Capacity)?;
        self.0 = self
            .0
            .saturating_add(format::OVERHEAD)
            .saturating_add(value.file_len());
        Ok(())
    }
    fn reading(&self) -> bool {
        false
    }
    fn migrated(&mut self) {}
}
/// Maximum byte buffer and directory entries for every core chunk. The buffer
/// holds both the File and Positional forms. For variable sections, recheck
/// the size at the cut being saved. For fixed instances the identity and
/// schema fix the size even when every page or patch cell changes. A host
/// accepting session extensions may reserve additional directory entries.
/// # Errors
/// Rejects a layout exceeding the addressable buffer size.
pub fn buffer_requirements<S: FileMachine>(
    machine: &Synced<S>,
    id: &Identity<'_>,
    scratch: &mut Scratch<S>,
) -> Result<(usize, usize), Error> {
    // IDEN is indexed. END terminates the scan without an entry.
    let mut count = Bound(22 + 2 * format::OVERHEAD + 4, 1);
    write_identity(
        id,
        (machine.behaviour_epoch, machine.schema),
        machine.identity,
        machine.cut,
        &mut count,
    )?;
    machine.sys.save_scalars(&mut scratch.0);
    machine.sys.visit_configured(&mut scratch.0, &mut count)?;
    machine.sys.blocks(|b| {
        count.1 += 1;
        let unit = if b.class() == MemClass::MediaBacked {
            64
        } else {
            PAGE
        };
        count.0 = count
            .0
            .saturating_add(format::OVERHEAD + 7)
            .saturating_add(b.len())
            .saturating_add(b.len().div_ceil(unit).div_ceil(8));
    });
    if count.0 == usize::MAX {
        return Err(Error::Capacity);
    }
    Ok((count.0.max(super::size_bound(machine)), count.1))
}

/// In SH-2 files, form is the class id and digest is the class revision.
/// The CPU's behaviour revision participates in both kinds of key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Continuation {
    #[id(1)]
    pub form: u16,
    #[id(2)]
    pub digest: u64,
    #[id(3)]
    pub behaviour_rev: u32,
    #[id(4)]
    pub segment: u8,
    #[id(5)]
    pub step: u16,
    #[id(6)]
    pub position: u8,
}
impl Continuation {
    // Segment 255 is reserved for an absent address, independent of all tables.
    const NONE: Self = Self {
        form: 0,
        digest: 0,
        behaviour_rev: 0,
        segment: u8::MAX,
        step: 0,
        position: 0,
    };

    /// Resolve the complete key before mapping a local step to a live index.
    /// The fallback is keyed by the saved revision and may migrate latches or
    /// select a retained sequence. Its result always marks the import migrated.
    /// # Errors
    /// Refuses an unknown form, unsupported revision or impossible local step.
    pub fn resolve<T>(
        self,
        cpu: Key,
        current: Option<(u64, u32)>,
        exact: impl FnOnce(Self) -> Option<T>,
        older: impl FnOnce(Self) -> Option<T>,
    ) -> Result<(T, Compatibility), Error> {
        let error = Error::Continuation(cpu, self.form);
        if current == Some((self.digest, self.behaviour_rev)) {
            return Ok((exact(self).ok_or(error)?, Compatibility::Exact));
        }
        if current.is_some_and(|(_, rev)| self.behaviour_rev > rev) {
            return Err(Error::Newer);
        }
        Ok((older(self).ok_or(error)?, Compatibility::Migrated))
    }
}

/// CPU latches and a stable address. Chip adapters clear both runtime
/// table indices in the latch image and reconstruct them after resolution.
#[derive(Clone, Copy, Pod)]
pub struct CpuImage<T: Pod> {
    #[id(1)]
    pub latches: T,
    #[id(2)]
    pub address: Continuation,
}

/// CPU-specific translation between live table indices and a stable File
/// address. Implementations validate the segment and step in the caller's form.
pub trait CpuFile: Pod {
    /// Whether a form has been selected and its micro-op still needs resuming.
    fn has_continuation(&self) -> bool {
        true
    }
    /// # Errors
    /// The live indices do not identify a form and step.
    fn address(&self, key: Key) -> Result<Continuation, Error>;
    fn indices(&self) -> (u16, u16);
    fn set_indices(&mut self, indices: (u16, u16));
    fn current(form: u16) -> Option<(u64, u32)>;
    fn exact(address: Continuation) -> Option<(u16, u16)>;
    /// Implement when a release retains an older key. May migrate latches
    /// or select a legacy instruction's runtime indices.
    fn previous(&mut self, _address: Continuation) -> Option<(u16, u16)> {
        None
    }

    /// # Errors
    /// Refuses an incompatible continuation before changing live machine state.
    fn visit_cpu<V: Visitor>(
        &mut self,
        path: [u8; 4],
        schema: &Schema<CpuImage<Self>>,
        v: &mut V,
    ) -> Result<(), Error> {
        let key = scalar_key(path, schema.tag);
        let mut image = self.cpu_image(key, v.reading())?;
        v.instance(path, schema, &mut image)?;
        if v.reading() {
            *self = Self::resume_image(image, key, v)?;
        }
        Ok(())
    }

    /// Build the stable CPU image for a compound scalar chunk.
    ///
    /// # Errors
    /// An active continuation must have a valid address when writing.
    fn cpu_image(&self, key: Key, reading: bool) -> Result<CpuImage<Self>, Error> {
        let mut image = CpuImage {
            latches: *self,
            // A load replaces every field. Its validity must not depend on
            // the scratch seed's current position (possibly provisional).
            address: if reading || !self.has_continuation() {
                Continuation::NONE
            } else {
                self.address(key)?
            },
        };
        image.latches.set_indices((0, 0));
        Ok(image)
    }

    /// Resolve a CPU image staged by a compound scalar chunk.
    ///
    /// # Errors
    /// Refuses noncanonical images and incompatible continuations.
    fn resume_image<V: Visitor>(
        mut image: CpuImage<Self>,
        key: Key,
        v: &mut V,
    ) -> Result<Self, Error> {
        if image.latches.indices() != (0, 0) {
            return Err(Error::Malformed);
        }
        let saved = image.address;
        if image.latches.has_continuation() {
            if saved.segment == Continuation::NONE.segment {
                return Err(Error::Continuation(key, saved.form));
            }
            let current = Self::current(saved.form);
            let indices = v.resume(key, saved, current, Self::exact, |a| {
                image.latches.previous(a)
            })?;
            image.latches.set_indices(indices);
            // Reject a second spelling of an exact address.
            if current == Some((saved.digest, saved.behaviour_rev))
                && image.latches.address(key)? != saved
            {
                return Err(Error::Continuation(key, saved.form));
            }
        } else if saved != Continuation::NONE {
            return Err(Error::Continuation(key, saved.form));
        }
        Ok(image.latches)
    }
}
