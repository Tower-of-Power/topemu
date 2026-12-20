// SPDX-License-Identifier: MPL-2.0
//! Manifest and transactional store for Neo Geo durable storage (ADR-0021
//! "Durable storage", plan D9). Holds the cross-process lock across each load
//! and commit via [`Files`].
use super::{
    CabinetBody, CabinetId, CardBody, CardId, CartRamBody, CartRamKey, Cursor, FormatError,
    MANIFEST_MAGIC, VERSION, hex, member_hash, seal, unseal,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};

/// The only mutable name in the store. Every member file is immutable.
pub const MANIFEST_NAME: &str = "neogeo-saves.manifest";

/// Transactions retained per cabinet, per card and per cartridge RAM key so
/// the previous complete publication remains available for recovery.
const RETAINED: usize = 2;

/// A host file operation failed. `detail` is for display, never parsed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileError {
    pub detail: String,
}

impl FileError {
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

/// Directory abstraction implemented by the host (or [`super::MemFiles`]).
pub trait Files {
    /// Acquire the cross-process store lock, blocking.
    ///
    /// # Errors
    /// Returns [`FileError`] if the lock could not be acquired.
    fn lock(&mut self) -> Result<(), FileError>;
    /// Release the lock (best effort).
    fn unlock(&mut self);
    /// Read a whole file, or `None` when it does not exist.
    ///
    /// # Errors
    /// Returns [`FileError`] for any failure other than a missing file.
    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError>;
    /// Stage, sync, atomically rename into place and sync the directory.
    ///
    /// # Errors
    /// Returns [`FileError`] on failure; the prior file stays intact.
    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError>;
    /// Remove a file. A missing file is not an error.
    ///
    /// # Errors
    /// Returns [`FileError`] on any other failure.
    fn remove(&mut self, name: &str) -> Result<(), FileError>;
    /// List all file names in the store directory.
    ///
    /// # Errors
    /// Returns [`FileError`] if the directory could not be listed.
    fn list(&mut self) -> Result<Vec<String>, FileError>;
}

/// One committed transaction. Every member present in the transaction carries
/// `id` as its sealed generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Txn {
    pub id: u64,
    pub cabinet: Option<(CabinetId, [u8; 32])>,
    pub card: Option<(CardId, [u8; 32])>,
    /// Sorted by [`CartRamKey`] with unique keys.
    pub cart_rams: Vec<(CartRamKey, [u8; 32])>,
}

impl Txn {
    fn cabinet_name(&self) -> Option<String> {
        self.cabinet.map(|(id, _)| cabinet_name(&id, self.id))
    }
    fn card_name(&self) -> Option<String> {
        self.card.map(|(id, _)| card_name(&id, self.id))
    }
    fn cart_ram_names(&self) -> impl Iterator<Item = String> + '_ {
        self.cart_rams
            .iter()
            .map(|(key, _)| cart_ram_name(key, self.id))
    }
}

#[must_use]
fn cabinet_name(id: &CabinetId, txn: u64) -> String {
    format!("cabinet-{}-{txn:016x}.npcb", hex(&id.0))
}

#[must_use]
fn card_name(id: &CardId, txn: u64) -> String {
    format!("card-{}-{txn:016x}.npmd", hex(&id.0))
}

#[must_use]
fn cart_ram_name(key: &CartRamKey, txn: u64) -> String {
    format!("cartram-{}-{txn:016x}.npbr", hex(&key.0))
}

fn is_member(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((stem, "npcb")) => stem.starts_with("cabinet-"),
        Some((stem, "npmd")) => stem.starts_with("card-"),
        Some((stem, "npbr")) => stem.starts_with("cartram-"),
        _ => false,
    }
}

/// Store index holding every retained transaction in ascending id order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    /// Id allocated to the next committed transaction.
    pub next: u64,
    pub txns: Vec<Txn>,
}

impl Manifest {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            next: 1,
            txns: Vec::new(),
        }
    }

    /// Latest transaction that wrote `cabinet`, or `0` if none exists.
    #[must_use]
    pub fn cabinet_head(&self, cabinet: &CabinetId) -> u64 {
        self.txns
            .iter()
            .filter(|t| t.cabinet.is_some_and(|(id, _)| &id == cabinet))
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Latest transaction that wrote `card`, or `0` if none exists.
    #[must_use]
    pub fn card_head(&self, card: &CardId) -> u64 {
        self.txns
            .iter()
            .filter(|t| t.card.is_some_and(|(id, _)| &id == card))
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Latest transaction that wrote cartridge RAM `key`, or `0` if none exists.
    #[must_use]
    pub fn cart_ram_head(&self, key: &CartRamKey) -> u64 {
        self.txns
            .iter()
            .filter(|t| t.cart_rams.iter().any(|(k, _)| k == key))
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Every cabinet instance id currently referenced by the manifest, sorted.
    #[must_use]
    pub fn cabinet_ids(&self) -> Vec<CabinetId> {
        let mut ids = BTreeSet::new();
        for t in &self.txns {
            if let Some((id, _)) = t.cabinet {
                ids.insert(id);
            }
        }
        ids.into_iter().collect()
    }

    /// Every memory card id currently referenced by the manifest, sorted.
    #[must_use]
    pub fn card_ids(&self) -> Vec<CardId> {
        let mut ids = BTreeSet::new();
        for t in &self.txns {
            if let Some((id, _)) = t.card {
                ids.insert(id);
            }
        }
        ids.into_iter().collect()
    }

    /// Encode the canonical sealed manifest.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&self.next.to_be_bytes());
        body.extend_from_slice(
            &u32::try_from(self.txns.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        for t in &self.txns {
            body.extend_from_slice(&t.id.to_be_bytes());
            match t.cabinet {
                None => body.push(0),
                Some((id, hash)) => {
                    body.push(1);
                    body.extend_from_slice(&id.0);
                    body.extend_from_slice(&hash);
                }
            }
            match t.card {
                None => body.push(0),
                Some((id, hash)) => {
                    body.push(1);
                    body.extend_from_slice(&id.0);
                    body.extend_from_slice(&hash);
                }
            }
            body.extend_from_slice(
                &u32::try_from(t.cart_rams.len())
                    .unwrap_or(u32::MAX)
                    .to_be_bytes(),
            );
            for (key, hash) in &t.cart_rams {
                body.extend_from_slice(&key.0);
                body.extend_from_slice(hash);
            }
        }
        seal(MANIFEST_MAGIC, VERSION, &body, self.next)
    }

    /// Decode and validate a sealed manifest.
    ///
    /// # Errors
    /// Returns [`FormatError`] on envelope, version, ordering or invariant errors.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FormatError> {
        let sealed = unseal(MANIFEST_MAGIC, bytes)?;
        if sealed.version != VERSION {
            return Err(FormatError::Version);
        }
        let mut c = Cursor::new(sealed.body);
        let next = c.u64()?;
        let count = c.u32()?;
        let mut txns: Vec<Txn> = Vec::new();
        for _ in 0..count {
            let id = c.u64()?;
            let cabinet = match c.u8()? {
                0 => None,
                1 => Some((CabinetId(c.array::<16>()?), c.array::<32>()?)),
                _ => return Err(FormatError::Value),
            };
            let card = match c.u8()? {
                0 => None,
                1 => Some((CardId(c.array::<16>()?), c.array::<32>()?)),
                _ => return Err(FormatError::Value),
            };
            let ram_count = c.u32()?;
            let mut cart_rams: Vec<(CartRamKey, [u8; 32])> = Vec::new();
            for _ in 0..ram_count {
                let key = CartRamKey(c.array::<32>()?);
                let hash = c.array::<32>()?;
                if cart_rams.last().is_some_and(|(prev, _)| *prev >= key) {
                    return Err(FormatError::Value);
                }
                cart_rams.push((key, hash));
            }
            let ascending = txns.last().is_none_or(|last| last.id < id);
            if id == 0 || id >= next || !ascending {
                return Err(FormatError::Value);
            }
            txns.push(Txn {
                id,
                cabinet,
                card,
                cart_rams,
            });
        }
        c.finish()?;
        if sealed.generation != next || next == 0 {
            return Err(FormatError::Value);
        }
        Ok(Self { next, txns })
    }

    /// Keep the latest [`RETAINED`] transactions for every key.
    fn prune(&mut self) {
        let mut keep = BTreeSet::new();
        let mut cabinets = BTreeMap::<CabinetId, usize>::new();
        let mut cards = BTreeMap::<CardId, usize>::new();
        let mut rams = BTreeMap::<CartRamKey, usize>::new();
        for t in self.txns.iter().rev() {
            if let Some((id, _)) = t.cabinet {
                let n = cabinets.entry(id).or_default();
                if *n < RETAINED {
                    *n += 1;
                    keep.insert(t.id);
                }
            }
            if let Some((id, _)) = t.card {
                let n = cards.entry(id).or_default();
                if *n < RETAINED {
                    *n += 1;
                    keep.insert(t.id);
                }
            }
            for (key, _) in &t.cart_rams {
                let n = rams.entry(*key).or_default();
                if *n < RETAINED {
                    *n += 1;
                    keep.insert(t.id);
                }
            }
        }
        self.txns.retain(|t| keep.contains(&t.id));
    }

    fn names(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for t in &self.txns {
            out.extend(t.cabinet_name());
            out.extend(t.card_name());
            out.extend(t.cart_ram_names());
        }
        out
    }
}

/// Generation heads a writer based its images on. `0` means no transaction yet.
///
/// These are always the manifest's latest head ids, even when recovery fell
/// back to an older complete transaction, so the next commit supersedes any
/// damaged latest publication.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Expected {
    pub cabinet: Option<(CabinetId, u64)>,
    pub cards: BTreeMap<CardId, u64>,
    pub cart_rams: BTreeMap<CartRamKey, u64>,
}

impl Expected {
    #[must_use]
    pub fn card_head(&self, card: &CardId) -> u64 {
        self.cards.get(card).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn cart_ram_head(&self, key: &CartRamKey) -> u64 {
        self.cart_rams.get(key).copied().unwrap_or(0)
    }
}

/// Non-fatal conditions reported on load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Warning {
    /// Latest cabinet transaction had a missing or damaged member; recovered previous.
    CabinetRecovered,
    /// Latest memory card transaction had a missing or damaged member; recovered previous.
    CardRecovered,
    /// Latest cartridge RAM transaction had a missing or damaged member; recovered previous.
    CartRamRecovered,
    /// Orphan member files from an incomplete publication were ignored.
    StagedIncomplete,
}

/// Why a store load was refused. The store is never modified on error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadError {
    /// Corrupt manifest or no usable retained transaction for a requested key.
    Corrupt,
    Io(FileError),
}

impl From<FileError> for LoadError {
    fn from(error: FileError) -> Self {
        Self::Io(error)
    }
}

/// Sealed images selected by [`Store::load`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Loaded {
    pub cabinet: Option<Vec<u8>>,
    pub card: Option<Vec<u8>>,
    pub cart_rams: BTreeMap<CartRamKey, Vec<u8>>,
    pub expected: Expected,
    pub warnings: Vec<Warning>,
}

/// One transaction offered to [`Store::commit`].
#[derive(Clone, Copy, Debug)]
pub struct Commit<'a> {
    pub cabinet: Option<&'a CabinetBody>,
    pub card: Option<&'a CardBody>,
    /// Must be sorted by [`CartRamKey`] with unique keys.
    pub cart_rams: &'a [CartRamBody],
    pub expected: &'a Expected,
    /// Present when retrying a publication whose manifest rename outcome was unknown.
    pub retry: Option<&'a Attempt>,
}

/// Identity of an attempted publication, used to recognize a commit that landed
/// despite a transient error on the manifest ack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub id: u64,
    pub cabinet: Option<(CabinetId, [u8; 32])>,
    pub card: Option<(CardId, [u8; 32])>,
    pub cart_rams: Vec<(CartRamKey, [u8; 32])>,
}

impl Attempt {
    #[must_use]
    pub fn matches(&self, txn: &Txn) -> bool {
        self.id == txn.id
            && self.cabinet == txn.cabinet
            && self.card == txn.card
            && self.cart_rams == txn.cart_rams
    }
}

/// Result of a committed transaction and the rebased heads it leaves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Committed {
    pub id: u64,
    pub expected: Expected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitError {
    /// Another writer advanced one of the expected heads.
    Conflict,
    /// The manifest is corrupt or transaction ordering/id exhausted.
    Corrupt,
    /// A file operation failed. `attempt` is set when the manifest may have landed.
    Io {
        error: FileError,
        attempt: Option<Attempt>,
    },
}

impl From<FileError> for CommitError {
    fn from(error: FileError) -> Self {
        Self::Io {
            error,
            attempt: None,
        }
    }
}

/// Transactional store over a [`Files`] backend.
pub struct Store<F> {
    files: F,
}

type LoadedCard = (Option<Vec<u8>>, u64, Vec<Warning>);

impl<F: Files> Store<F> {
    #[must_use]
    pub const fn new(files: F) -> Self {
        Self { files }
    }

    pub fn files(&mut self) -> &mut F {
        &mut self.files
    }

    #[must_use]
    pub fn into_files(self) -> F {
        self.files
    }

    fn locked<T, E: From<FileError>>(
        &mut self,
        f: impl FnOnce(&mut F) -> Result<T, E>,
    ) -> Result<T, E> {
        self.files.lock()?;
        let result = f(&mut self.files);
        self.files.unlock();
        result
    }

    /// List all cabinet instance ids recorded in the manifest.
    ///
    /// # Errors
    /// Returns [`LoadError`] if the manifest is corrupt or unreadable.
    pub fn list_cabinets(&mut self) -> Result<Vec<CabinetId>, LoadError> {
        self.locked(|files| Ok(read_manifest(files)?.map_or_else(Vec::new, |m| m.cabinet_ids())))
    }

    /// List all memory card ids recorded in the manifest.
    ///
    /// # Errors
    /// Returns [`LoadError`] if the manifest is corrupt or unreadable.
    pub fn list_cards(&mut self) -> Result<Vec<CardId>, LoadError> {
        self.locked(|files| Ok(read_manifest(files)?.map_or_else(Vec::new, |m| m.card_ids())))
    }

    /// Load a single memory card user object and its latest head generation
    /// (for hot-swapping cards or exporting without reloading the cabinet).
    ///
    /// # Errors
    /// Returns [`LoadError`] if the manifest or every retained transaction is corrupt.
    pub fn load_card(&mut self, card: CardId) -> Result<LoadedCard, LoadError> {
        self.locked(|files| {
            let loaded = load(files, None, Some(card), &[])?;
            let head = loaded.expected.card_head(&card);
            Ok((loaded.card, head, loaded.warnings))
        })
    }

    /// Load an optional cabinet, an optional active card, and any fitted
    /// cartridge battery RAM keys.
    ///
    /// # Errors
    /// Returns [`LoadError`] if the manifest or any requested key is corrupt.
    pub fn load(
        &mut self,
        cabinet: Option<CabinetId>,
        card: Option<CardId>,
        cart_rams: &[CartRamKey],
    ) -> Result<Loaded, LoadError> {
        self.locked(|files| load(files, cabinet, card, cart_rams))
    }

    /// Commit one transaction under the store lock.
    ///
    /// # Errors
    /// Returns [`CommitError`] on head conflict, corrupt manifest or I/O error.
    #[allow(clippy::result_large_err)] // Keep the retry attempt inline in the public error.
    pub fn commit(&mut self, commit: &Commit<'_>) -> Result<Committed, CommitError> {
        self.locked(|files| publish(files, commit))
    }
}

fn read_manifest(files: &mut impl Files) -> Result<Option<Manifest>, LoadError> {
    match files.read(MANIFEST_NAME)? {
        None => Ok(None),
        Some(bytes) => Manifest::from_bytes(&bytes)
            .map(Some)
            .map_err(|_| LoadError::Corrupt),
    }
}

fn verified(
    files: &mut impl Files,
    name: &str,
    hash: &[u8; 32],
) -> Result<Option<Vec<u8>>, FileError> {
    Ok(files
        .read(name)?
        .filter(|bytes| &member_hash(bytes) == hash))
}

struct VerifiedTxn {
    cabinet: Option<Vec<u8>>,
    card: Option<Vec<u8>>,
    cart_rams: BTreeMap<CartRamKey, Vec<u8>>,
}

/// Read and verify every member referenced by `txn`. Returns `None` if any is
/// missing or fails its hash check.
fn complete(files: &mut impl Files, txn: &Txn) -> Result<Option<VerifiedTxn>, FileError> {
    let cabinet = match txn.cabinet.zip(txn.cabinet_name()) {
        None => None,
        Some(((_, hash), name)) => {
            let Some(bytes) = verified(files, &name, &hash)? else {
                return Ok(None);
            };
            Some(bytes)
        }
    };
    let card = match txn.card.zip(txn.card_name()) {
        None => None,
        Some(((_, hash), name)) => {
            let Some(bytes) = verified(files, &name, &hash)? else {
                return Ok(None);
            };
            Some(bytes)
        }
    };
    let mut cart_rams = BTreeMap::new();
    for (key, hash) in &txn.cart_rams {
        let name = cart_ram_name(key, txn.id);
        let Some(bytes) = verified(files, &name, hash)? else {
            return Ok(None);
        };
        cart_rams.insert(*key, bytes);
    }
    Ok(Some(VerifiedTxn {
        cabinet,
        card,
        cart_rams,
    }))
}

#[allow(clippy::too_many_lines)] // Validate the manifest and recover one retained transaction.
fn load(
    files: &mut impl Files,
    cabinet_id: Option<CabinetId>,
    card_id: Option<CardId>,
    ram_keys: &[CartRamKey],
) -> Result<Loaded, LoadError> {
    let mut warnings = Vec::new();
    let manifest = read_manifest(files)?;
    let present = files.list()?;
    let referenced = manifest.as_ref().map(Manifest::names).unwrap_or_default();
    if present
        .iter()
        .any(|name| is_member(name) && !referenced.contains(name))
    {
        warnings.push(Warning::StagedIncomplete);
    }
    let Some(manifest) = manifest else {
        let mut expected = Expected {
            cabinet: cabinet_id.map(|id| (id, 0)),
            cards: BTreeMap::new(),
            cart_rams: BTreeMap::new(),
        };
        if let Some(id) = card_id {
            expected.cards.insert(id, 0);
        }
        for key in ram_keys {
            expected.cart_rams.insert(*key, 0);
        }
        return Ok(Loaded {
            cabinet: None,
            card: None,
            cart_rams: BTreeMap::new(),
            expected,
            warnings,
        });
    };

    let mut expected = Expected {
        cabinet: cabinet_id.map(|id| (id, manifest.cabinet_head(&id))),
        cards: BTreeMap::new(),
        cart_rams: BTreeMap::new(),
    };
    let mut cabinet = None;
    if let Some(id) = cabinet_id {
        let chain: Vec<&Txn> = manifest
            .txns
            .iter()
            .rev()
            .filter(|t| t.cabinet.is_some_and(|(k, _)| k == id))
            .collect();
        for (rank, txn) in chain.iter().enumerate() {
            if let Some(verified) = complete(files, txn)? {
                if rank > 0 {
                    warnings.push(Warning::CabinetRecovered);
                }
                cabinet = verified.cabinet;
                break;
            }
        }
        if !chain.is_empty() && cabinet.is_none() {
            return Err(LoadError::Corrupt);
        }
    }

    let mut card = None;
    if let Some(id) = card_id {
        expected.cards.insert(id, manifest.card_head(&id));
        let chain: Vec<&Txn> = manifest
            .txns
            .iter()
            .rev()
            .filter(|t| t.card.is_some_and(|(k, _)| k == id))
            .collect();
        for (rank, txn) in chain.iter().enumerate() {
            if let Some(verified) = complete(files, txn)? {
                if rank > 0 {
                    warnings.push(Warning::CardRecovered);
                }
                card = verified.card;
                break;
            }
        }
        if !chain.is_empty() && card.is_none() {
            return Err(LoadError::Corrupt);
        }
    }

    let mut cart_rams = BTreeMap::new();
    for key in ram_keys {
        expected.cart_rams.insert(*key, manifest.cart_ram_head(key));
        let chain: Vec<&Txn> = manifest
            .txns
            .iter()
            .rev()
            .filter(|t| t.cart_rams.iter().any(|(k, _)| k == key))
            .collect();
        let mut found = None;
        for (rank, txn) in chain.iter().enumerate() {
            if let Some(mut verified) = complete(files, txn)?
                && let Some(bytes) = verified.cart_rams.remove(key)
            {
                if rank > 0 {
                    warnings.push(Warning::CartRamRecovered);
                }
                found = Some(bytes);
                break;
            }
        }
        if !chain.is_empty() && found.is_none() {
            return Err(LoadError::Corrupt);
        }
        if let Some(bytes) = found {
            cart_rams.insert(*key, bytes);
        }
    }

    Ok(Loaded {
        cabinet,
        card,
        cart_rams,
        expected,
        warnings,
    })
}

fn check_heads(manifest: &Manifest, commit: &Commit<'_>) -> bool {
    if let Some((id, head)) = commit.expected.cabinet {
        if manifest.cabinet_head(&id) != head {
            return false;
        }
    } else if let Some(cab) = commit.cabinet
        && manifest.cabinet_head(&cab.id) != 0
    {
        return false;
    }
    if let Some(cab) = commit.cabinet
        && let Some((exp_id, _)) = commit.expected.cabinet
        && cab.id != exp_id
    {
        return false;
    }
    for (id, &head) in &commit.expected.cards {
        if manifest.card_head(id) != head {
            return false;
        }
    }
    if let Some(card) = commit.card
        && !commit.expected.cards.contains_key(&card.id)
        && manifest.card_head(&card.id) != 0
    {
        return false;
    }
    for (key, &head) in &commit.expected.cart_rams {
        if manifest.cart_ram_head(key) != head {
            return false;
        }
    }
    for ram in commit.cart_rams {
        if !commit.expected.cart_rams.contains_key(&ram.key)
            && manifest.cart_ram_head(&ram.key) != 0
        {
            return false;
        }
    }
    true
}

fn rebased_expected(commit: &Commit<'_>, id: u64) -> Expected {
    let mut next = commit.expected.clone();
    if let Some(cab) = commit.cabinet {
        next.cabinet = Some((cab.id, id));
    }
    if let Some(card) = commit.card {
        next.cards.insert(card.id, id);
    }
    for ram in commit.cart_rams {
        next.cart_rams.insert(ram.key, id);
    }
    next
}

#[allow(clippy::result_large_err)] // Keep the retry attempt inline in the public error.
fn publish(files: &mut impl Files, commit: &Commit<'_>) -> Result<Committed, CommitError> {
    if commit
        .cart_rams
        .windows(2)
        .any(|pair| pair[0].key >= pair[1].key)
    {
        return Err(CommitError::Corrupt);
    }
    let mut manifest = match read_manifest(files) {
        Ok(manifest) => manifest.unwrap_or_else(Manifest::empty),
        Err(LoadError::Io(error)) => return Err(error.into()),
        Err(LoadError::Corrupt) => return Err(CommitError::Corrupt),
    };
    if let Some(attempt) = commit.retry
        && manifest.txns.iter().any(|t| attempt.matches(t))
    {
        return Ok(Committed {
            id: attempt.id,
            expected: rebased_expected(commit, attempt.id),
        });
    }
    if !check_heads(&manifest, commit) {
        return Err(CommitError::Conflict);
    }
    let id = manifest.next;
    let cabinet = match commit.cabinet {
        Some(body) => {
            let sealed = body.seal(id);
            let hash = member_hash(&sealed);
            files.replace(&cabinet_name(&body.id, id), &sealed)?;
            Some((body.id, hash))
        }
        None => None,
    };
    let card = match commit.card {
        Some(body) => {
            let sealed = body.seal(id);
            let hash = member_hash(&sealed);
            files.replace(&card_name(&body.id, id), &sealed)?;
            Some((body.id, hash))
        }
        None => None,
    };
    let mut cart_rams = Vec::with_capacity(commit.cart_rams.len());
    for body in commit.cart_rams {
        let sealed = body.seal(id);
        let hash = member_hash(&sealed);
        files.replace(&cart_ram_name(&body.key, id), &sealed)?;
        cart_rams.push((body.key, hash));
    }
    manifest.txns.push(Txn {
        id,
        cabinet,
        card,
        cart_rams: cart_rams.clone(),
    });
    manifest.next = id.checked_add(1).ok_or(CommitError::Corrupt)?;
    manifest.prune();
    let attempt = Attempt {
        id,
        cabinet,
        card,
        cart_rams,
    };
    files
        .replace(MANIFEST_NAME, &manifest.to_bytes())
        .map_err(|error| CommitError::Io {
            error,
            attempt: Some(attempt),
        })?;
    let keep = manifest.names();
    if let Ok(present) = files.list() {
        for name in present {
            if is_member(&name) && !keep.contains(&name) {
                let _ = files.remove(&name);
            }
        }
    }
    Ok(Committed {
        id,
        expected: rebased_expected(commit, id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::neogeo_persist::{
        MemFiles,
        tests::{cabinet, card},
    };
    use alloc::vec;

    fn store() -> Store<MemFiles> {
        Store::new(MemFiles::default())
    }

    fn ram(key: u8, fill: u8) -> CartRamBody {
        CartRamBody {
            key: CartRamKey([key; 32]),
            bytes: vec![fill; 32],
        }
    }

    #[test]
    fn virgin_store_loads_empty_and_first_commit_tracks_every_head() {
        let mut s = store();
        let cab_id = CabinetId([1; 16]);
        let card_id = CardId([2; 16]);
        let ram_key = CartRamKey([3; 32]);

        let loaded = s.load(Some(cab_id), Some(card_id), &[ram_key]).unwrap();
        assert_eq!(loaded.cabinet, None);
        assert_eq!(loaded.card, None);
        assert!(loaded.cart_rams.is_empty());
        assert_eq!(loaded.expected.cabinet, Some((cab_id, 0)));
        assert_eq!(loaded.expected.card_head(&card_id), 0);
        assert_eq!(loaded.expected.cart_ram_head(&ram_key), 0);

        let cab = cabinet(1, 0xaa, 0x11);
        let mc = card(2, 0x22, false);
        let cr = ram(3, 0x33);
        let done = s
            .commit(&Commit {
                cabinet: Some(&cab),
                card: Some(&mc),
                cart_rams: core::slice::from_ref(&cr),
                expected: &loaded.expected,
                retry: None,
            })
            .unwrap();
        assert_eq!(done.id, 1);
        assert_eq!(done.expected.cabinet, Some((cab_id, 1)));
        assert_eq!(done.expected.card_head(&card_id), 1);
        assert_eq!(done.expected.cart_ram_head(&ram_key), 1);
        assert_eq!(s.list_cabinets().unwrap(), vec![cab_id]);
        assert_eq!(s.list_cards().unwrap(), vec![card_id]);
        assert!(!s.files().locked);
    }

    #[test]
    fn multiple_cards_coexist_with_independent_heads() {
        let mut s = store();
        let c1 = CardId([1; 16]);
        let c2 = CardId([2; 16]);

        let l1 = s.load(None, Some(c1), &[]).unwrap();
        let b1 = card(1, 0xaa, false);
        let d1 = s
            .commit(&Commit {
                cabinet: None,
                card: Some(&b1),
                cart_rams: &[],
                expected: &l1.expected,
                retry: None,
            })
            .unwrap();
        assert_eq!(d1.id, 1);

        let l2 = s.load(None, Some(c2), &[]).unwrap();
        assert_eq!(l2.card, None);
        let b2 = card(2, 0xbb, true);
        let d2 = s
            .commit(&Commit {
                cabinet: None,
                card: Some(&b2),
                cart_rams: &[],
                expected: &l2.expected,
                retry: None,
            })
            .unwrap();
        assert_eq!(d2.id, 2);

        assert_eq!(s.list_cards().unwrap(), vec![c1, c2]);
        let (raw1, h1, w1) = s.load_card(c1).unwrap();
        assert_eq!(h1, 1);
        assert!(w1.is_empty());
        assert_eq!(CardBody::open(&raw1.unwrap()).unwrap().0, b1);

        let (raw2, h2, w2) = s.load_card(c2).unwrap();
        assert_eq!(h2, 2);
        assert!(w2.is_empty());
        assert_eq!(CardBody::open(&raw2.unwrap()).unwrap().0, b2);
    }

    #[test]
    fn corrupt_latest_member_recovers_previous_and_corrupt_manifest_refuses() {
        let mut s = store();
        let cab_id = CabinetId([1; 16]);
        let l0 = s.load(Some(cab_id), None, &[]).unwrap();
        let c1 = cabinet(1, 1, 0x10);
        let d1 = s
            .commit(&Commit {
                cabinet: Some(&c1),
                card: None,
                cart_rams: &[],
                expected: &l0.expected,
                retry: None,
            })
            .unwrap();
        let c2 = cabinet(1, 1, 0x20);
        let d2 = s
            .commit(&Commit {
                cabinet: Some(&c2),
                card: None,
                cart_rams: &[],
                expected: &d1.expected,
                retry: None,
            })
            .unwrap();
        let victim = cabinet_name(&cab_id, d2.id);
        s.files().files.get_mut(&victim).unwrap()[12] ^= 0xff;
        let recovered = s.load(Some(cab_id), None, &[]).unwrap();
        assert_eq!(recovered.warnings, vec![Warning::CabinetRecovered]);
        assert_eq!(recovered.expected.cabinet, Some((cab_id, d2.id)));
        assert_eq!(
            CabinetBody::open(&recovered.cabinet.unwrap()).unwrap().0,
            c1
        );

        // Corrupt manifest is refused without modifying any file.
        s.files().files.get_mut(MANIFEST_NAME).unwrap()[10] ^= 0xff;
        let snapshot = s.files().files.clone();
        assert_eq!(s.load(Some(cab_id), None, &[]), Err(LoadError::Corrupt));
        assert_eq!(s.files().files, snapshot);
    }

    #[test]
    fn orphan_members_emit_warning_and_retry_after_lost_ack_succeeds_once() {
        let mut s = store();
        let cab_id = CabinetId([9; 16]);
        let l0 = s.load(Some(cab_id), None, &[]).unwrap();
        let cab = cabinet(9, 1, 0x44);

        // Fail on the second replace (the manifest) after applying the rename.
        s.files().fail_at = Some(2);
        s.files().lose_ack = true;
        let err = s
            .commit(&Commit {
                cabinet: Some(&cab),
                card: None,
                cart_rams: &[],
                expected: &l0.expected,
                retry: None,
            })
            .unwrap_err();
        let CommitError::Io {
            attempt: Some(attempt),
            ..
        } = err
        else {
            panic!("expected Io error with attempt");
        };
        s.files().fail_at = None;
        s.files().lose_ack = false;

        let retried = s
            .commit(&Commit {
                cabinet: Some(&cab),
                card: None,
                cart_rams: &[],
                expected: &l0.expected,
                retry: Some(&attempt),
            })
            .unwrap();
        assert_eq!(retried.id, attempt.id);
        assert_eq!(retried.expected.cabinet, Some((cab_id, 1)));

        // Inject an orphan member file and verify load warns.
        s.files()
            .files
            .insert(cabinet_name(&cab_id, 99), vec![0; 16]);
        let reloaded = s.load(Some(cab_id), None, &[]).unwrap();
        assert!(reloaded.warnings.contains(&Warning::StagedIncomplete));
    }
}
