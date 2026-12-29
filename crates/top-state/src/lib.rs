// SPDX-License-Identifier: MPL-2.0
//! Typed snapshots, positional state, page write barriers and cut hashes (ADR-0003).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
extern crate self as top_state;
pub use top_state_derive::Pod;

mod codec;
mod memory;
mod scalars;
mod snapshot;
mod xxh64;

pub use codec::{FieldDef, Get, Pod, Put};
pub use memory::{MemBlock, MemClass, MemId, PAGE};
pub use scalars::{ScalarState, get_section, put_section};
pub use snapshot::{
    BlockHash, Cursor, DeltaSink, Form, HashCache, HashTree, Lineage, MachineIdentity,
    POSITIONAL_MAGIC, PageImportError, Pending, ScalarDigest, Scratch, Slot, StateHash, Synced,
    UndoRecord, ack, decode, decode_checked, delta, encode, fixed_size_bound, hash, hash_slot,
    load, positional_epoch, save, save_with_undo, size_bound, undo,
};
pub use xxh64::{Xxh64, xxh64};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateError {
    Truncated,
    Envelope,
    Identity,
    IncompatibleOption(&'static str),
    Layout,
    InvalidScalar,
    Provisional,
}

pub type ChunkId = [u8; 4];

pub trait Stateful {
    type Scalars: ScalarState;
    type Config;

    const CHUNK: ChunkId;
    const VERSION: u16;

    fn config(&self) -> &Self::Config;
    fn save_scalars(&self, out: &mut Self::Scalars);
    /// Assigns validated scalars and invalidates derived data.
    fn load_scalars(&mut self, src: &Self::Scalars);

    /// # Errors
    /// Rejects scalar combinations that the configuration cannot execute.
    fn validate(scalars: &Self::Scalars, config: &Self::Config) -> Result<(), StateError>;

    /// Validate the state at the public cut carried by the snapshot.
    ///
    /// # Errors
    /// Rejects invalid scalars or a cut inconsistent with them.
    fn validate_cut(
        scalars: &Self::Scalars,
        config: &Self::Config,
        _cut: top_time::Time,
    ) -> Result<(), StateError> {
        Self::validate(scalars, config)
    }

    /// Check snapshot references against immutable attachments on the running machine.
    ///
    /// # Errors
    /// Rejects missing or incompatible attachments before restore commits.
    fn validate_attachments(&self, _scalars: &Self::Scalars) -> Result<(), StateError> {
        Ok(())
    }

    /// Visit a fixed set of blocks in strictly increasing (path, key) order.
    /// Both methods must yield identical IDs throughout the machine's lifetime.
    /// [`Synced::new`] checks this at construction, including dynamic compositions.
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F);
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F);

    /// Validate the Positional wire bytes of a block after framing checks.
    ///
    /// # Errors
    /// Rejects invalid contents before any blocks or scalars are restored.
    fn validate_block_wire(
        &self,
        _id: MemId,
        _wire: &[u8],
        _scalars: &Self::Scalars,
        _cut: top_time::Time,
    ) -> Result<(), StateError> {
        Ok(())
    }

    /// Writes this layout's instance descriptors in path order. Compositions
    /// override this together with `scalar_instances`.
    fn describe_instances<W: Put>(w: &mut W) {
        describe_instance::<Self, W>([0; 4], w);
    }

    /// Includes configuration-selected scalar blocks in the Positional schema.
    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
    }

    fn positional_scalar_len(&self) -> usize {
        Self::Scalars::FIXED_LEN.expect("variable snapshots must supply their positional length")
    }

    fn put_positional<W: Put>(&self, scalars: &Self::Scalars, w: &mut W) {
        scalars.write_scalars(w);
    }

    /// # Errors
    /// Rejects invalid or truncated Positional scalars.
    fn get_positional<R: Get>(
        &self,
        scalars: &mut Self::Scalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        scalars.read_scalars(r)
    }

    fn scalar_instances<F: FnMut([u8; 4], ChunkId, u64)>(scalars: &Self::Scalars, mut f: F) {
        f(
            [0; 4],
            Self::CHUNK,
            scalar_hash([0; 4], Self::CHUNK, scalars),
        );
    }
}

pub fn describe_instance<S: Stateful + ?Sized, W: Put>(path: [u8; 4], w: &mut W) {
    w.put(&path);
    w.put(&S::CHUNK);
    S::VERSION.put(w);
    S::Scalars::describe_scalars(w);
}

#[must_use]
pub fn scalar_hash<P: ScalarState>(path: [u8; 4], chunk: ChunkId, scalars: &P) -> u64 {
    let mut h = xxh64::Xxh64::new(0);
    h.put(&path);
    h.put(&chunk);
    scalars.write_scalars(&mut h);
    h.finish()
}

fn zeros(w: &mut impl Put, mut count: usize) {
    let zero = [0; 64];
    while count != 0 {
        let len = count.min(zero.len());
        w.put(&zero[..len]);
        count -= len;
    }
}
pub use snapshot::file;

/// Generate both [`Stateful`] visitors for a fixed list of fields, including
/// dotted field paths. IDs must be constants independent of `Self` and generics.
/// Use ordinary visitors for optional blocks or delegated traversals.
/// A field constructed with the wrong ID is a programming error and panics.
///
/// ```compile_fail
/// use top_state::{MemId, MemBlock, ordered_blocks};
/// struct Ram { a: MemBlock, b: MemBlock }
/// const A: MemId = MemId { path: [0; 4], key: 1 };
/// const B: MemId = MemId { path: [0; 4], key: 2 };
/// impl Ram { ordered_blocks!(b => B, a => A); }
/// ```
#[macro_export]
macro_rules! ordered_blocks {
    ($($($field:ident).+ => $id:expr),+ $(,)?) => {
        fn blocks<F: FnMut(&$crate::MemBlock)>(&self, mut f: F) {
            const _: () = assert!($crate::MemId::ordered(&[$($id),+]), "unordered memory block IDs");
            $(
                assert_eq!(self.$($field).+.id(), $id);
                f(&self.$($field).+);
            )+
        }

        fn blocks_mut<F: FnMut(&mut $crate::MemBlock)>(&mut self, mut f: F) {
            $(
                assert_eq!(self.$($field).+.id(), $id);
                f(&mut self.$($field).+);
            )+
        }
    };
}
