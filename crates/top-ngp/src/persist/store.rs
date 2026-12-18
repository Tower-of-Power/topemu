// SPDX-License-Identifier: MPL-2.0
//! The manifest and the transactional store (see the module header of
//! [`super`]). The store works through [`Files`] and holds the store lock for
//! the whole of a load or a commit.
use super::{
    CartBody, Cursor, FormatError, MANIFEST_MAGIC, ProfileBody, VERSION, member_hash, seal, unseal,
};
use alloc::{format, string::String, vec::Vec};

/// The only mutable name in the store. Members are immutable.
pub const MANIFEST_NAME: &str = "ngp-saves.manifest";

/// Transactions retained per profile and per cartridge key. The second one is
/// the previous complete publication that recovery falls back to.
const RETAINED: usize = 2;

/// A host file operation failed. The detail is for the user, never parsed.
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

/// The directory the store lives in. Every method acts on a plain name inside
/// that directory.
pub trait Files {
    /// Take the cross-process store lock, blocking.
    ///
    /// # Errors
    /// The lock could not be taken.
    fn lock(&mut self) -> Result<(), FileError>;
    /// Release the lock. Best effort.
    fn unlock(&mut self);
    /// The whole file, or `None` if it does not exist.
    ///
    /// # Errors
    /// Any failure other than a missing file.
    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, FileError>;
    /// Stage, sync, rename into place and sync the directory.
    ///
    /// # Errors
    /// Any step failed. The previous contents of `name` stay valid.
    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), FileError>;
    /// Remove a file. A missing file is not an error.
    ///
    /// # Errors
    /// Any other failure.
    fn remove(&mut self, name: &str) -> Result<(), FileError>;
    /// Every file name in the directory.
    ///
    /// # Errors
    /// The directory could not be listed.
    fn list(&mut self) -> Result<Vec<String>, FileError>;
}

/// One committed pair. The profile member and, when present, the flash
/// member both carry `id` as their generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Txn {
    pub id: u64,
    pub model: u8,
    pub profile: [u8; 32],
    /// The cartridge key and the hash of its member. `None` is the explicit
    /// empty member of a no-cartridge session.
    pub cart: Option<([u8; 32], [u8; 32])>,
}

impl Txn {
    fn profile_name(&self) -> String {
        profile_name(self.model, self.id)
    }
    fn cart_name(&self) -> Option<String> {
        self.cart.map(|(key, _)| cart_name(&key, self.id))
    }
}

fn hex(bytes: &[u8]) -> String {
    use core::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[must_use]
fn profile_name(model: u8, id: u64) -> String {
    format!("profile-{model:02x}-{id:016x}.nprf")
}

#[must_use]
fn cart_name(key: &[u8; 32], id: u64) -> String {
    format!("flash-{}-{id:016x}.npfd", hex(key))
}

fn is_member(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((stem, "nprf")) => stem.starts_with("profile-"),
        Some((stem, "npfd")) => stem.starts_with("flash-"),
        _ => false,
    }
}

/// The store index: every retained transaction in ascending id order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    /// The id the next transaction takes.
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

    /// Latest transaction that wrote the profile of `model`, 0 for none.
    #[must_use]
    pub fn profile_head(&self, model: u8) -> u64 {
        self.txns
            .iter()
            .filter(|t| t.model == model)
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// Latest transaction that wrote the cartridge `key`, 0 for none.
    #[must_use]
    pub fn cart_head(&self, key: &[u8; 32]) -> u64 {
        self.txns
            .iter()
            .filter(|t| t.cart.is_some_and(|(k, _)| &k == key))
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
    }

    /// The canonical sealed manifest.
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
            body.push(t.model);
            body.extend_from_slice(&t.profile);
            match t.cart {
                None => body.push(0),
                Some((key, hash)) => {
                    body.push(1);
                    body.extend_from_slice(&key);
                    body.extend_from_slice(&hash);
                }
            }
        }
        seal(MANIFEST_MAGIC, VERSION, &body, self.next)
    }

    /// Decode and validate a manifest: ascending unique ids below `next`.
    ///
    /// # Errors
    /// Any defect of the envelope, the version or the transaction list.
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
            let model = c.u8()?;
            let profile = c.array::<32>()?;
            let cart = match c.u8()? {
                0 => None,
                1 => Some((c.array::<32>()?, c.array::<32>()?)),
                _ => return Err(FormatError::Value),
            };
            let ascending = txns.last().is_none_or(|last| last.id < id);
            if model > 1 || id == 0 || id >= next || !ascending {
                return Err(FormatError::Value);
            }
            txns.push(Txn {
                id,
                model,
                profile,
                cart,
            });
        }
        c.finish()?;
        if sealed.generation != next || next == 0 {
            return Err(FormatError::Value);
        }
        Ok(Self { next, txns })
    }

    /// Keep the latest [`RETAINED`] transactions of every key.
    fn prune(&mut self) {
        let mut keep = alloc::collections::BTreeSet::new();
        let mut models = alloc::collections::BTreeMap::<u8, usize>::new();
        let mut keys = alloc::collections::BTreeMap::<[u8; 32], usize>::new();
        for t in self.txns.iter().rev() {
            let n = models.entry(t.model).or_default();
            if *n < RETAINED {
                *n += 1;
                keep.insert(t.id);
            }
            if let Some((key, _)) = t.cart {
                let n = keys.entry(key).or_default();
                if *n < RETAINED {
                    *n += 1;
                    keep.insert(t.id);
                }
            }
        }
        self.txns.retain(|t| keep.contains(&t.id));
    }

    fn names(&self) -> alloc::collections::BTreeSet<String> {
        let mut out = alloc::collections::BTreeSet::new();
        for t in &self.txns {
            out.insert(t.profile_name());
            out.extend(t.cart_name());
        }
        out
    }
}

/// The head ids a writer based its images on. Zero means "no transaction yet".
/// These are the manifest's latest ids, even when recovery loaded older
/// members, so the next commit supersedes whatever was damaged.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Expected {
    pub profile: u64,
    pub cart: u64,
}

/// What a load found worth telling the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Warning {
    /// The latest transaction of the profile had a missing, corrupt or
    /// mismatched member; the previous complete one was loaded.
    ProfileRecovered,
    /// The same for the cartridge's flash save.
    CartRecovered,
    /// Members of a publication that never completed were found and ignored.
    StagedIncomplete,
}

/// Why the store was refused. Nothing was overwritten.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadError {
    /// The manifest, or every retained transaction of a key, is unusable.
    Corrupt,
    Io(FileError),
}

impl From<FileError> for LoadError {
    fn from(error: FileError) -> Self {
        Self::Io(error)
    }
}

/// The images a load selected, still sealed. Decode them with
/// [`ProfileBody::open`] and the cartridge format.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Loaded {
    pub profile: Option<Vec<u8>>,
    pub cart: Option<Vec<u8>>,
    pub expected: Expected,
    pub warnings: Vec<Warning>,
}

/// One transaction to publish.
#[derive(Clone, Copy, Debug)]
pub struct Commit<'a> {
    pub profile: &'a ProfileBody,
    pub cart: Option<&'a CartBody>,
    pub expected: Expected,
    /// Set by the writer after an error whose outcome is unknown.
    pub retry: Option<Attempt>,
}

/// What a failed publication tried, to recognize it if it did land.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt {
    pub id: u64,
    pub profile: [u8; 32],
    pub cart: Option<[u8; 32]>,
}

/// A durable transaction and the heads it leaves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Committed {
    pub id: u64,
    pub expected: Expected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitError {
    /// Another writer advanced one of the heads since this writer's load.
    Conflict,
    /// The manifest is unusable. It is not overwritten.
    Corrupt,
    /// A file operation failed. `attempt` is set when the manifest may or may
    /// not have been published.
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

pub struct Store<F> {
    files: F,
}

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

    /// Read the profile of `model` and, if `cart` is given, the flash save
    /// of that cartridge key.
    ///
    /// # Errors
    /// A corrupt store (never modified) or a failed read.
    pub fn load(&mut self, model: u8, cart: Option<[u8; 32]>) -> Result<Loaded, LoadError> {
        self.locked(|files| load(files, model, cart))
    }

    /// Publish one transaction.
    ///
    /// # Errors
    /// A conflict, a corrupt manifest or a failed file operation.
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

/// Read one member and check it against the manifest's hash.
fn verified(
    files: &mut impl Files,
    name: &str,
    hash: &[u8; 32],
) -> Result<Option<Vec<u8>>, FileError> {
    Ok(files
        .read(name)?
        .filter(|bytes| &member_hash(bytes) == hash))
}

/// Both members of `txn`, or `None` if either is missing or damaged.
/// The sealed profile member and the sealed flash member, if the pair has one.
type Pair = (Vec<u8>, Option<Vec<u8>>);

fn complete(files: &mut impl Files, txn: &Txn) -> Result<Option<Pair>, FileError> {
    let Some(profile) = verified(files, &txn.profile_name(), &txn.profile)? else {
        return Ok(None);
    };
    match txn.cart.zip(txn.cart_name()) {
        None => Ok(Some((profile, None))),
        Some(((_, hash), name)) => {
            Ok(verified(files, &name, &hash)?.map(|cart| (profile, Some(cart))))
        }
    }
}

fn load(files: &mut impl Files, model: u8, cart: Option<[u8; 32]>) -> Result<Loaded, LoadError> {
    let mut warnings = Vec::new();
    let manifest = read_manifest(files)?;
    let present = files.list()?;
    let referenced = manifest.as_ref().map(Manifest::names).unwrap_or_default();
    // Anything a crashed publication left behind and the manifest never named.
    if present
        .iter()
        .any(|name| is_member(name) && !referenced.contains(name))
    {
        warnings.push(Warning::StagedIncomplete);
    }
    let Some(manifest) = manifest else {
        return Ok(Loaded {
            profile: None,
            cart: None,
            expected: Expected::default(),
            warnings,
        });
    };
    let expected = Expected {
        profile: manifest.profile_head(model),
        cart: cart.as_ref().map_or(0, |key| manifest.cart_head(key)),
    };
    let mut profile = None;
    let chain: Vec<&Txn> = manifest
        .txns
        .iter()
        .rev()
        .filter(|t| t.model == model)
        .collect();
    for (rank, txn) in chain.iter().enumerate() {
        if let Some((bytes, _)) = complete(files, txn)? {
            if rank > 0 {
                warnings.push(Warning::ProfileRecovered);
            }
            profile = Some(bytes);
            break;
        }
    }
    if !chain.is_empty() && profile.is_none() {
        return Err(LoadError::Corrupt);
    }
    let mut flash = None;
    if let Some(key) = cart {
        let chain: Vec<&Txn> = manifest
            .txns
            .iter()
            .rev()
            .filter(|t| t.cart.is_some_and(|(k, _)| k == key))
            .collect();
        for (rank, txn) in chain.iter().enumerate() {
            if let Some((_, Some(bytes))) = complete(files, txn)? {
                if rank > 0 {
                    warnings.push(Warning::CartRecovered);
                }
                flash = Some(bytes);
                break;
            }
        }
        if !chain.is_empty() && flash.is_none() {
            return Err(LoadError::Corrupt);
        }
    }
    Ok(Loaded {
        profile,
        cart: flash,
        expected,
        warnings,
    })
}

fn publish(files: &mut impl Files, commit: &Commit<'_>) -> Result<Committed, CommitError> {
    let model = commit.profile.model;
    let mut manifest = match read_manifest(files) {
        Ok(manifest) => manifest.unwrap_or_else(Manifest::empty),
        Err(LoadError::Io(error)) => return Err(error.into()),
        Err(LoadError::Corrupt) => return Err(CommitError::Corrupt),
    };
    let heads = |id: u64| Expected {
        profile: id,
        cart: if commit.cart.is_some() {
            id
        } else {
            commit.expected.cart
        },
    };
    // An earlier attempt whose outcome was unknown may have landed.
    if let Some(attempt) = commit.retry
        && manifest.txns.iter().any(|t| {
            t.id == attempt.id
                && t.model == model
                && t.profile == attempt.profile
                && t.cart.map(|(_, hash)| hash) == attempt.cart
        })
    {
        return Ok(Committed {
            id: attempt.id,
            expected: heads(attempt.id),
        });
    }
    if manifest.profile_head(model) != commit.expected.profile
        || commit
            .cart
            .is_some_and(|cart| manifest.cart_head(&cart.key) != commit.expected.cart)
    {
        return Err(CommitError::Conflict);
    }
    let id = manifest.next;
    let profile = commit.profile.seal(id);
    let profile_hash = member_hash(&profile);
    files.replace(&profile_name(model, id), &profile)?;
    let cart = match commit.cart {
        Some(body) => {
            let sealed = body.seal(id);
            let hash = member_hash(&sealed);
            files.replace(&cart_name(&body.key, id), &sealed)?;
            Some((body.key, hash))
        }
        None => None,
    };
    manifest.txns.push(Txn {
        id,
        model,
        profile: profile_hash,
        cart,
    });
    manifest.next = id.checked_add(1).ok_or(CommitError::Corrupt)?;
    manifest.prune();
    let attempt = Attempt {
        id,
        profile: profile_hash,
        cart: cart.map(|(_, hash)| hash),
    };
    files
        .replace(MANIFEST_NAME, &manifest.to_bytes())
        .map_err(|error| CommitError::Io {
            error,
            attempt: Some(attempt),
        })?;
    // Everything the manifest no longer names is an orphan or a pruned
    // generation. Failing to remove one is harmless: the next load ignores it.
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
        expected: heads(id),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::persist::MemFiles as Mem;
    use crate::persist::tests::profile;
    use alloc::vec;

    pub(crate) fn cart(key: u8, fill: u8) -> CartBody {
        CartBody {
            key: [key; 32],
            body: vec![fill; 40],
        }
    }

    fn store() -> Store<Mem> {
        Store::new(Mem::default())
    }

    fn commit_all(
        store: &mut Store<Mem>,
        profile: &ProfileBody,
        cart: Option<&CartBody>,
        expected: Expected,
    ) -> Result<Committed, CommitError> {
        store.commit(&Commit {
            profile,
            cart,
            expected,
            retry: None,
        })
    }

    #[test]
    fn a_virgin_store_loads_empty_and_the_first_commit_names_both_heads() {
        let mut s = store();
        let loaded = s.load(1, Some([7; 32])).unwrap();
        assert_eq!(loaded.profile, None);
        assert_eq!(loaded.cart, None);
        assert_eq!(loaded.expected, Expected::default());
        let p = profile(1, 1);
        let c = cart(7, 9);
        let done = commit_all(&mut s, &p, Some(&c), loaded.expected).unwrap();
        assert_eq!(done.id, 1);
        assert_eq!(
            done.expected,
            Expected {
                profile: 1,
                cart: 1
            }
        );
        let again = s.load(1, Some([7; 32])).unwrap();
        assert_eq!(ProfileBody::open(&again.profile.unwrap()), Ok((p, 1)));
        assert!(again.cart.is_some());
        assert!(again.warnings.is_empty());
        assert!(!s.files().locked);
    }

    #[test]
    fn a_saves_b_advances_the_shared_profile_and_a_keeps_its_own_flash() {
        let mut s = store();
        let (pa, ca) = (profile(1, 1), cart(0xa, 1));
        let a = commit_all(&mut s, &pa, Some(&ca), Expected::default()).unwrap();
        // Game B opens, sees the profile written by A and saves.
        let b0 = s.load(1, Some([0xb; 32])).unwrap();
        assert_eq!(
            b0.expected,
            Expected {
                profile: 1,
                cart: 0
            }
        );
        let (pb, cb) = (profile(1, 2), cart(0xb, 2));
        let b = commit_all(&mut s, &pb, Some(&cb), b0.expected).unwrap();
        assert_eq!(b.id, 2);
        // A reopens: the newer shared profile and A's older flash coexist.
        let a1 = s.load(1, Some([0xa; 32])).unwrap();
        assert_eq!(
            a1.expected,
            Expected {
                profile: 2,
                cart: 1
            }
        );
        assert_eq!(ProfileBody::open(&a1.profile.unwrap()).unwrap().0, pb);
        let (_, generation) = {
            let bytes = a1.cart.unwrap();
            let sealed = unseal(crate::persist::FLASH_MAGIC, &bytes).unwrap();
            assert_eq!(sealed.body, &ca.body[..]);
            (sealed.body.len(), sealed.generation)
        };
        assert_eq!(generation, 1);
        // B's flash is untouched too.
        let b1 = s.load(1, Some([0xb; 32])).unwrap();
        assert_eq!(
            b1.expected,
            Expected {
                profile: 2,
                cart: 2
            }
        );
        assert!(a.id < b.id);
    }

    #[test]
    fn a_stale_head_conflicts_and_changes_nothing() {
        let mut s = store();
        let first = commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(1, 1)),
            Expected::default(),
        )
        .unwrap();
        // Another session saves the same cartridge.
        let other = commit_all(&mut s, &profile(1, 2), Some(&cart(1, 2)), first.expected).unwrap();
        let before = s.files().files.clone();
        let stale = commit_all(&mut s, &profile(1, 3), Some(&cart(1, 3)), first.expected);
        assert_eq!(stale, Err(CommitError::Conflict));
        assert_eq!(s.files().files, before);
        // Each head is compared on its own.
        let half = Expected {
            profile: other.expected.profile,
            cart: first.expected.cart,
        };
        assert_eq!(
            commit_all(&mut s, &profile(1, 4), Some(&cart(1, 4)), half),
            Err(CommitError::Conflict)
        );
        let half = Expected {
            profile: first.expected.profile,
            cart: other.expected.cart,
        };
        assert_eq!(
            commit_all(&mut s, &profile(1, 4), Some(&cart(1, 4)), half),
            Err(CommitError::Conflict)
        );
        assert!(commit_all(&mut s, &profile(1, 4), Some(&cart(1, 4)), other.expected).is_ok());
    }

    #[test]
    fn a_no_cartridge_commit_leaves_every_cartridge_head_alone() {
        let mut s = store();
        let a = commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(1, 1)),
            Expected::default(),
        )
        .unwrap();
        let reset = commit_all(
            &mut s,
            &profile(1, 0),
            None,
            Expected {
                profile: a.expected.profile,
                cart: 0,
            },
        )
        .unwrap();
        assert_eq!(reset.id, 2);
        assert_eq!(reset.expected.cart, 0);
        let loaded = s.load(1, Some([1; 32])).unwrap();
        assert_eq!(
            loaded.expected,
            Expected {
                profile: 2,
                cart: 1
            }
        );
        assert!(loaded.cart.is_some());
    }

    #[test]
    fn the_two_models_have_independent_profiles() {
        let mut s = store();
        let c = commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(1, 1)),
            Expected::default(),
        )
        .unwrap();
        let m = s.load(0, Some([1; 32])).unwrap();
        assert_eq!(m.profile, None);
        assert_eq!(
            m.expected,
            Expected {
                profile: 0,
                cart: 1
            }
        );
        // The mono profile commits against its own head 0 and the shared cart head.
        let done = commit_all(
            &mut s,
            &profile(0, 5),
            Some(&cart(1, 5)),
            Expected {
                profile: 0,
                cart: c.expected.cart,
            },
        );
        assert!(done.is_ok());
    }

    #[test]
    fn a_damaged_latest_member_recovers_the_previous_complete_publication() {
        for victim in ["profile", "flash"] {
            for corrupt in [true, false] {
                let mut s = store();
                let one = commit_all(
                    &mut s,
                    &profile(1, 1),
                    Some(&cart(1, 1)),
                    Expected::default(),
                )
                .unwrap();
                let two =
                    commit_all(&mut s, &profile(1, 2), Some(&cart(1, 2)), one.expected).unwrap();
                let name = s
                    .files()
                    .files
                    .keys()
                    .find(|n| n.starts_with(victim) && n.contains("0000000000000002"))
                    .unwrap()
                    .clone();
                if corrupt {
                    s.files().files.get_mut(&name).unwrap()[20] ^= 1;
                } else {
                    s.files().files.remove(&name);
                }
                let loaded = s.load(1, Some([1; 32])).unwrap();
                assert!(loaded.warnings.contains(&Warning::ProfileRecovered));
                assert!(loaded.warnings.contains(&Warning::CartRecovered));
                assert_eq!(
                    ProfileBody::open(&loaded.profile.unwrap()).unwrap().0,
                    profile(1, 1)
                );
                // The next commit supersedes the damaged transaction.
                assert_eq!(loaded.expected, two.expected);
                let fixed =
                    commit_all(&mut s, &profile(1, 3), Some(&cart(1, 3)), loaded.expected).unwrap();
                assert_eq!(fixed.id, 3);
                assert!(s.load(1, Some([1; 32])).unwrap().warnings.is_empty());
            }
        }
    }

    #[test]
    fn a_store_with_nothing_usable_is_refused_and_left_alone() {
        let mut s = store();
        commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(1, 1)),
            Expected::default(),
        )
        .unwrap();
        // Corrupt the only profile member.
        let name = s
            .files()
            .files
            .keys()
            .find(|n| n.starts_with("profile"))
            .unwrap()
            .clone();
        s.files().files.get_mut(&name).unwrap()[30] ^= 4;
        let before = s.files().files.clone();
        assert_eq!(s.load(1, None), Err(LoadError::Corrupt));
        // A corrupt manifest is refused too, for loads and commits.
        s.files().files.get_mut(MANIFEST_NAME).unwrap()[10] ^= 1;
        let damaged = s.files().files.clone();
        assert_eq!(s.load(1, None), Err(LoadError::Corrupt));
        assert_eq!(
            commit_all(&mut s, &profile(1, 9), None, Expected::default()),
            Err(CommitError::Corrupt)
        );
        assert_eq!(s.files().files, damaged);
        s.files().files.get_mut(MANIFEST_NAME).unwrap()[10] ^= 1;
        assert_eq!(s.files().files, before);
    }

    #[test]
    fn orphans_of_a_crashed_publication_are_ignored_and_reported() {
        let mut s = store();
        let one = commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(1, 1)),
            Expected::default(),
        )
        .unwrap();
        // A crash after staging both members, before the manifest.
        s.files().files.insert(profile_name(1, 2), vec![1, 2, 3]);
        s.files()
            .files
            .insert(cart_name(&[1; 32], 2), vec![4, 5, 6]);
        let loaded = s.load(1, Some([1; 32])).unwrap();
        assert_eq!(loaded.warnings, vec![Warning::StagedIncomplete]);
        assert_eq!(loaded.expected, one.expected);
        // The next commit reuses the id, overwrites the orphans and cleans up.
        let two = commit_all(&mut s, &profile(1, 2), Some(&cart(1, 2)), loaded.expected).unwrap();
        assert_eq!(two.id, 2);
        assert!(s.load(1, Some([1; 32])).unwrap().warnings.is_empty());
        // A first publication that crashed before the manifest is a virgin store.
        let mut fresh = store();
        fresh.files().files.insert(profile_name(1, 1), vec![9]);
        let loaded = fresh.load(1, None).unwrap();
        assert_eq!(loaded.profile, None);
        assert_eq!(loaded.warnings, vec![Warning::StagedIncomplete]);
    }

    #[test]
    fn a_failure_after_each_publication_step_leaves_one_complete_pair() {
        // Count the mutating operations of a clean second commit.
        let ops = {
            let mut s = store();
            let one = commit_all(
                &mut s,
                &profile(1, 1),
                Some(&cart(1, 1)),
                Expected::default(),
            )
            .unwrap();
            let before = s.files().ops;
            commit_all(&mut s, &profile(1, 2), Some(&cart(1, 2)), one.expected).unwrap();
            s.files().ops - before
        };
        assert!(ops >= 3, "two members and the manifest");
        for lose_ack in [false, true] {
            for step in 1..=ops {
                let mut s = store();
                let one = commit_all(
                    &mut s,
                    &profile(1, 1),
                    Some(&cart(1, 1)),
                    Expected::default(),
                )
                .unwrap();
                s.files().ops = 0;
                s.files().fail_at = Some(step);
                s.files().lose_ack = lose_ack;
                let new_profile = profile(1, 2);
                let new_cart = cart(1, 2);
                let first = s.commit(&Commit {
                    profile: &new_profile,
                    cart: Some(&new_cart),
                    expected: one.expected,
                    retry: None,
                });
                s.files().fail_at = None;
                // Whatever happened, a load sees exactly the old or the new pair.
                let seen = s.load(1, Some([1; 32])).unwrap();
                let got = ProfileBody::open(&seen.profile.unwrap()).unwrap().0;
                assert!(got == profile(1, 1) || got == new_profile, "step {step}");
                let flash = seen.cart.unwrap();
                let body = unseal(crate::persist::FLASH_MAGIC, &flash)
                    .unwrap()
                    .body
                    .to_vec();
                assert_eq!(
                    body == cart(1, 2).body,
                    got == new_profile,
                    "pair at step {step}"
                );
                // A retry with the same captured bytes finishes the job once.
                let retry = match &first {
                    Err(CommitError::Io { attempt, .. }) => *attempt,
                    other => {
                        assert!(other.is_ok());
                        None
                    }
                };
                let done = if first.is_ok() {
                    first.clone().unwrap()
                } else {
                    s.commit(&Commit {
                        profile: &new_profile,
                        cart: Some(&new_cart),
                        expected: one.expected,
                        retry,
                    })
                    .unwrap()
                };
                assert_eq!(done.id, 2, "step {step} ack lost {lose_ack}");
                let end = s.load(1, Some([1; 32])).unwrap();
                assert_eq!(
                    ProfileBody::open(&end.profile.unwrap()).unwrap().0,
                    new_profile
                );
                assert_eq!(s.files().files.keys().filter(|n| is_member(n)).count(), 4);
            }
        }
    }

    #[test]
    fn retention_keeps_two_transactions_per_key_and_their_partners() {
        let mut s = store();
        let mut expected = Expected::default();
        for fill in 1..=5 {
            expected = commit_all(&mut s, &profile(1, fill), Some(&cart(1, fill)), expected)
                .unwrap()
                .expected;
        }
        let m = Manifest::from_bytes(&s.files().files[MANIFEST_NAME]).unwrap();
        assert_eq!(m.txns.iter().map(|t| t.id).collect::<Vec<_>>(), vec![4, 5]);
        assert_eq!(m.next, 6);
        assert_eq!(s.files().files.keys().filter(|n| is_member(n)).count(), 4);
        // Game A's old transaction survives while game B only ever advances
        // the profile: A's flash partner stays available.
        let mut s = store();
        let a = commit_all(
            &mut s,
            &profile(1, 1),
            Some(&cart(0xa, 1)),
            Expected::default(),
        )
        .unwrap();
        let mut prof = a.expected.profile;
        for fill in 2..=4 {
            prof = commit_all(
                &mut s,
                &profile(1, fill),
                Some(&cart(0xb, fill)),
                Expected {
                    profile: prof,
                    cart: if fill == 2 { 0 } else { prof },
                },
            )
            .unwrap()
            .id;
        }
        let loaded = s.load(1, Some([0xa; 32])).unwrap();
        assert!(loaded.cart.is_some() && loaded.warnings.is_empty());
        assert_eq!(
            loaded.expected,
            Expected {
                profile: 4,
                cart: 1
            }
        );
    }

    #[test]
    fn manifest_validation_rejects_bad_ids() {
        let ok = Manifest {
            next: 3,
            txns: vec![
                Txn {
                    id: 1,
                    model: 0,
                    profile: [1; 32],
                    cart: None,
                },
                Txn {
                    id: 2,
                    model: 1,
                    profile: [2; 32],
                    cart: Some(([3; 32], [4; 32])),
                },
            ],
        };
        assert_eq!(Manifest::from_bytes(&ok.to_bytes()), Ok(ok.clone()));
        for bad in [
            Manifest {
                next: 2,
                ..ok.clone()
            },
            Manifest {
                next: 3,
                txns: vec![ok.txns[1].clone(), ok.txns[0].clone()],
            },
            Manifest {
                next: 3,
                txns: vec![Txn {
                    id: 0,
                    ..ok.txns[0].clone()
                }],
            },
            Manifest {
                next: 3,
                txns: vec![Txn {
                    model: 2,
                    ..ok.txns[0].clone()
                }],
            },
        ] {
            assert_eq!(
                Manifest::from_bytes(&bad.to_bytes()),
                Err(FormatError::Value)
            );
        }
    }
}
