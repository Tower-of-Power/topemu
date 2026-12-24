// SPDX-License-Identifier: MPL-2.0
use core::num::NonZeroU64;
use top_state::{
    ChunkId, HashCache, MachineIdentity, MemBlock, MemClass, MemId, PAGE, Pod, Scratch, StateError,
    Stateful, Synced, file::*, hash, xxh64,
};
use top_time::Time;

#[derive(Clone, Copy, Pod)]
struct V1 {
    #[id(1)]
    old_name: u16,
    #[id(2)]
    retired: bool,
}
#[derive(Clone, Copy, Pod)]
#[retired(2)]
struct V2 {
    #[id(3)]
    enabled: bool,
    #[id(1)]
    renamed: u16,
}

const TAG: ChunkId = *b"TEST";
const V1_SCHEMA: Schema<V1> = Schema {
    tag: TAG,
    version: 1,
    previous: None,
};
const V2_SCHEMA: Schema<V2> = Schema {
    tag: TAG,
    version: 2,
    previous: Some(|prior, s| {
        let mut old = V1 {
            old_name: 0,
            retired: false,
        };
        prior.decode(&V1_SCHEMA, &mut old)?;
        *s = V2 {
            renamed: old.old_name,
            enabled: false,
        };
        Ok(())
    }),
};

trait Fixture: Pod {
    const SCHEMA: Schema<Self>;
    fn valid(self) -> bool;
    fn visit<V: Visitor>(&mut self, v: &mut V) -> Result<(), Error> {
        v.instance([0; 4], &Self::SCHEMA, self)
    }
}
impl Fixture for V1 {
    const SCHEMA: Schema<Self> = V1_SCHEMA;
    fn valid(self) -> bool {
        true
    }
}
impl Fixture for V2 {
    const SCHEMA: Schema<Self> = V2_SCHEMA;
    fn valid(self) -> bool {
        self.renamed != u16::MAX
    }
}

struct Toy<T> {
    st: T,
    ram: MemBlock,
    flash: MemBlock,
    unavailable: Option<usize>,
}
impl<T: Fixture> Stateful for Toy<T> {
    type Scalars = T;
    type Config = Option<usize>;
    const CHUNK: ChunkId = TAG;
    const VERSION: u16 = T::SCHEMA.version;
    fn config(&self) -> &Option<usize> {
        &self.unavailable
    }
    fn save_scalars(&self, out: &mut T) {
        *out = self.st;
    }
    fn load_scalars(&mut self, src: &T) {
        self.st = *src;
    }
    fn validate(s: &T, _: &Self::Config) -> Result<(), StateError> {
        if s.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.ram);
        f(&self.flash);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.ram);
        f(&mut self.flash);
    }
}
impl<T: Fixture> FileMachine for Toy<T> {
    fn visit<V: Visitor>(s: &mut T, v: &mut V) -> Result<(), Error> {
        s.visit(v)
    }
    fn unavailable(_: &T, cfg: &Option<usize>) -> Option<usize> {
        *cfg
    }
}
fn machine<T: Fixture>(st: T, instance: u64, epoch: u32) -> Synced<Toy<T>> {
    let id = |key| MemId { path: [0; 4], key };
    Synced::new(
        Toy {
            st,
            ram: MemBlock::new(id(1), MemClass::Volatile, PAGE + 3),
            flash: MemBlock::media_backed(id(2), vec![0xa7; 135].into_boxed_slice()),
            unavailable: None,
        },
        NonZeroU64::new(instance).unwrap(),
        &MachineIdentity {
            fingerprint: [7; 16],
            behaviour_epoch: epoch,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}
fn identity() -> Identity<'static> {
    Identity {
        major: 1,
        release: 7,
        power: PowerOn::default(),
        fields: &[IdentityField {
            name: "region",
            bytes: b"PAL",
        }],
        manifest: &[Medium {
            hash: [7; 32],
            len: 135,
        }],
    }
}
fn image<T: Fixture>(m: &Synced<Toy<T>>) -> Vec<u8> {
    let mut scratch = Scratch::new(m.sys.st);
    let mut bytes = vec![0; buffer_requirements(m, &identity(), &mut scratch).unwrap().0];
    let n = encode(m, &identity(), &mut bytes, &mut scratch).unwrap();
    bytes.truncate(n);
    bytes
}
fn read<T: Fixture>(
    m: &mut Synced<Toy<T>>,
    id: &Identity<'_>,
    b: &[u8],
    policy: MediaPolicy,
) -> Result<LoadReport, Error> {
    let mut s = Scratch::new(m.sys.st);
    decode(m, id, b, &mut s, &mut Directory::new(20), policy)
}
fn digest<T: Fixture>(m: &mut Synced<Toy<T>>) -> u64 {
    let mut s = Scratch::new(m.sys.st);
    let mut c = HashCache::new(m, &mut s);
    hash(m, &mut c, &mut s).unwrap()
}
fn v2() -> V2 {
    V2 {
        renamed: 12,
        enabled: true,
    }
}
fn random(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

#[test]
fn random_round_trips_hash_cut_and_media() {
    let mut src = machine(v2(), 1, 3);
    let mut dst = machine(v2(), 2, 3);
    let mut rng = 0x1234_5678;
    for frame in 0..512 {
        let word = random(&mut rng);
        src.sys.st = V2 {
            renamed: (word % 65535).try_into().unwrap(),
            enabled: word & 1 == 1,
        };
        let at = usize::try_from(word % 135).unwrap();
        assert!(src.sys.flash.set(at, word.to_be_bytes()[3]));
        assert!(
            src.sys
                .ram
                .set(usize::try_from(word % 4099).unwrap(), word.to_be_bytes()[1])
        );
        src.set_cut(Time::md(frame));
        let bytes = image(&src);
        assert!(!bytes.windows(32).any(|part| part == [0xa7; 32]));
        assert_eq!(
            read(&mut dst, &identity(), &bytes, MediaPolicy::Require).unwrap(),
            LoadReport {
                compatibility: Compatibility::Exact,
                tainted: false
            }
        );
        assert_eq!(digest(&mut dst), digest(&mut src));
        assert_eq!(dst.cut(), src.cut());
        assert_eq!(image(&dst), bytes);
    }
}

fn fixture_bytes(hex: &str) -> Vec<u8> {
    let hex = hex.lines().collect::<String>();
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn the_v1_container_is_refused_before_chunk_migration() {
    let bytes = fixture_bytes(include_str!("fixtures/test-v1.hex"));
    let mut new = machine(v2(), 2, 4);
    let unchanged = image(&new);
    assert_eq!(
        read(&mut new, &identity(), &bytes, MediaPolicy::Require),
        Err(Error::OlderFormat(1))
    );
    assert_eq!(image(&new), unchanged);
}

#[test]
fn old_fields_migrate_and_epoch_and_identity_control_acceptance() {
    let old = machine(
        V1 {
            old_name: 931,
            retired: true,
        },
        1,
        4,
    );
    let mut new = machine(v2(), 2, 4);
    // Independently framed v2 File with a v1 chunk: freeze the old chunk layout
    // even if the old encoder and the migration reader change together.
    let bytes = fixture_bytes(include_str!("fixtures/test-v2.hex"));
    assert_eq!(image(&old), bytes);
    assert_eq!(
        read(&mut new, &identity(), &bytes, MediaPolicy::Require)
            .unwrap()
            .compatibility,
        Compatibility::Migrated
    );
    assert_eq!(new.sys.st.renamed, 931);
    assert!(!new.sys.st.enabled);
    let newer = image(&new);
    let mut older = machine(
        V1 {
            old_name: 5,
            retired: false,
        },
        4,
        4,
    );
    assert_eq!(
        read(&mut older, &identity(), &newer, MediaPolicy::Require),
        Err(Error::Newer)
    );
    let mut later = machine(v2(), 3, 5);
    assert_eq!(
        read(&mut later, &identity(), &newer, MediaPolicy::Require)
            .unwrap()
            .compatibility,
        Compatibility::Migrated
    );
    assert_eq!(
        read(&mut new, &identity(), &image(&later), MediaPolicy::Require),
        Err(Error::Newer)
    );
    let mut id = identity();
    id.major = 2;
    assert_eq!(
        read(&mut new, &id, &newer, MediaPolicy::Require),
        Err(Error::Major)
    );
    id = identity();
    id.release -= 1;
    assert_eq!(
        read(&mut new, &id, &newer, MediaPolicy::Require),
        Err(Error::Newer)
    );
    id = identity();
    id.power.seed += 1;
    assert_eq!(
        read(&mut new, &id, &newer, MediaPolicy::Require),
        Err(Error::Identity("power-on seed"))
    );
    id = identity();
    id.fields = &[IdentityField {
        name: "region",
        bytes: b"USA",
    }];
    assert_eq!(
        read(&mut new, &id, &newer, MediaPolicy::Require),
        Err(Error::Identity("region"))
    );
    id = identity();
    id.manifest = &[Medium {
        hash: [9; 32],
        len: 135,
    }];
    assert_eq!(
        read(&mut new, &id, &newer, MediaPolicy::Require),
        Err(Error::Manifest(0))
    );
    new.sys.unavailable = Some(0);
    assert_eq!(
        read(&mut new, &identity(), &newer, MediaPolicy::Require),
        Err(Error::MediaUnavailable(0))
    );
    assert!(
        read(&mut new, &identity(), &newer, MediaPolicy::AllowUnavailable)
            .unwrap()
            .tainted
    );
}

// Helpers edit complete chunks and reseal them to exercise validation beyond
// the checksum. These fixtures consist only of generated test data.
fn chunks(b: &[u8]) -> Vec<Vec<u8>> {
    let mut b = &b[22..];
    let mut result = Vec::new();
    while !b.is_empty() {
        let n = 31 + u32::from_be_bytes(b[19..23].try_into().unwrap()) as usize;
        result.push(b[..n].to_vec());
        b = &b[n..];
    }
    result
}
fn seal(b: &mut [u8]) {
    let end = b.len() - 8;
    let sum = xxh64(0, &b[..end]);
    b[end..].copy_from_slice(&sum.to_be_bytes());
}
fn assemble(header: &[u8], mut parts: Vec<Vec<u8>>) -> Vec<u8> {
    let count = u32::try_from(parts.len() - 1).unwrap();
    let end = parts.last_mut().unwrap();
    end[23..27].copy_from_slice(&count.to_be_bytes());
    seal(end);
    [header[..22].to_vec(), parts.concat()].concat()
}

#[test]
fn hostile_buffers_and_checksumming_edits_never_commit() {
    let mut src = machine(v2(), 1, 1);
    assert!(src.sys.flash.set(132, 0x19));
    src.set_cut(Time::md(78));
    let good = image(&src);
    let parts = chunks(&good);
    let mut dst = machine(v2(), 2, 1);
    assert!(dst.sys.ram.set(2, 17));
    let baseline = digest(&mut dst);
    let cut = dst.cut();
    let mut refuse = |b: &[u8]| {
        let err = read(&mut dst, &identity(), b, MediaPolicy::Require).unwrap_err();
        assert_eq!(digest(&mut dst), baseline);
        assert_eq!(dst.cut(), cut);
        err
    };
    for len in 0..good.len() {
        refuse(&good[..len]);
    }
    refuse(&[&good[..], &[0]].concat());
    let mut rng = 0x8765_4321;
    for _ in 0..2048 {
        let mut b = good.clone();
        let n = usize::try_from(random(&mut rng) % (b.len() as u64)).unwrap();
        b[n] ^= 1;
        refuse(&b);
        for v in &mut b {
            *v = random(&mut rng).to_be_bytes()[0];
        }
        refuse(&b);
    }
    for (chunk, at, byte) in [
        (1, 23, 1),
        (1, 25, 4),
        (1, 29, 1),
        (1, 39, 2),
        (1, 11, 1),
        (3, 23, 1),
        (3, 24, 1),
        (3, 29, 0),
        (3, 30, 0x80),
    ] {
        let mut rows = parts.clone();
        rows[chunk][at] ^= if byte == 0 { 1 } else { byte };
        seal(&mut rows[chunk]);
        refuse(&assemble(&good, rows));
    }
    let mut rows = parts.clone();
    rows[1][30..32].fill(0xff);
    seal(&mut rows[1]);
    refuse(&assemble(&good, rows));
    let mut rows = parts.clone();
    rows[1][9..11].fill(0);
    seal(&mut rows[1]);
    assert!(matches!(
        refuse(&assemble(&good, rows)),
        Error::MissingMigration(..)
    ));
    let mut rows = parts.clone();
    rows.insert(2, rows[1].clone());
    assert!(matches!(
        refuse(&assemble(&good, rows)),
        Error::Duplicate(_)
    ));
    let mut rows = parts.clone();
    rows.remove(1);
    assert!(matches!(refuse(&assemble(&good, rows)), Error::Missing(_)));
    let mut rows = parts.clone();
    let mut extra = rows[1].clone();
    extra[..4].copy_from_slice(b"NOPE");
    seal(&mut extra);
    rows.insert(2, extra);
    assert!(matches!(
        refuse(&assemble(&good, rows.clone())),
        Error::Unknown(_)
    ));
    rows[2][8] = 128;
    seal(&mut rows[2]);
    rows.swap(1, 3);
    read(
        &mut dst,
        &identity(),
        &assemble(&good, rows),
        MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(digest(&mut dst), digest(&mut src));
}
#[test]
fn versioned_continuations_resolve_relative_steps_and_distinguish_revisions() {
    let key = Key {
        tag: *b"CPU ",
        path: [2, 0, 0, 0],
        kind: 1,
    };
    let c = Continuation {
        form: 17,
        digest: 0xace,
        behaviour_rev: 5,
        segment: 2,
        step: 3,
        position: 1,
    };
    for base in [14u16, 77] {
        assert_eq!(
            c.resolve(
                key,
                Some((0xace, 5)),
                |p| base.checked_add(p.step),
                |_| None
            ),
            Ok((base + 3, Compatibility::Exact))
        );
    }
    let old = (c.digest, c.behaviour_rev);
    let migrate = |p: Continuation| ((p.digest, p.behaviour_rev) == old).then_some(p.step + 1);
    assert_eq!(
        c.resolve(key, Some((0xace, 6)), |_| None, migrate),
        Ok((4, Compatibility::Migrated))
    );
    assert_eq!(
        c.resolve(key, Some((0xabc, 5)), |_| None, |p| Some(300 + p.step)),
        Ok((303, Compatibility::Migrated))
    );
    assert_eq!(
        c.resolve::<u16>(key, Some((0xace, 6)), |_| None, |_| None),
        Err(Error::Continuation(key, 17))
    );
    assert_eq!(
        c.resolve::<u16>(key, Some((0xace, 4)), |_| None, |_| None),
        Err(Error::Newer)
    );
}
#[test]
fn seed_golden_and_table_index_checks() {
    const TABLE: [u8; 3] = [0, 2, 1];
    #[derive(Clone, Copy, Pod)]
    struct Index {
        #[id(4)]
        #[index(TABLE)]
        i: u8,
    }
    let bytes: Vec<_> = (0..16)
        .map(|i| PowerOn::default().byte([1, 0, 0, 0], 1, 1, i))
        .collect();
    assert_eq!(
        bytes,
        [
            0x7c, 0x4b, 0xeb, 0x87, 0x71, 0x85, 0x02, 0xad, 0x26, 0xc9, 0xce, 0x4e, 0x47, 0x66,
            0x08, 0x92
        ]
    );
    let mut s = Index { i: 1 };
    assert!(s.get(&mut &[3][..]).is_err());
    assert!(s.get_file(&mut &[0, 4, 1, 0, 0, 0, 1, 3][..]).is_err());
    assert_eq!(s.i, 1);
    assert_eq!(Index::FIELDS[0].id, 4);
}

#[test]
fn page_fill_repeats_inside_a_page_and_differs_between_pages() {
    let power = PowerOn::default();
    let fill = |offset| power.page_byte([1, 0, 0, 0], 1, 1, offset);
    // Computed from ADR-0003 §9 and ADR-0071 §2.2 by a script, not by this code.
    for (start, golden) in [
        (0x0, 0x7c4b_eb87_7185_02ad_26c9_ce4e_4766_0892_u128),
        (0x40, 0x7c4b_eb87_7185_02ad_26c9_ce4e_4766_0892),
        (0xff0, 0x060d_8b2e_957f_552d_7e3d_3148_a249_2a8b),
        (0x1000, 0x4fae_c286_e4bc_9268_42bb_56ad_8ee3_e4dd),
        (0x12_3456, 0xee31_7a2f_67b6_2a91_8154_0999_0865_0236),
        (0xff_fff0, 0x9657_2119_8997_4475_475b_cf90_80de_5d1f),
    ] {
        let bytes: [u8; 16] = std::array::from_fn(|i| fill(start + i as u64));
        assert_eq!(bytes, golden.to_be_bytes(), "at {start:#x}");
    }
    for page in [0, 0x1000, 0xff_f000] {
        for i in 0..0x1000 {
            let expected = power.byte([1, 0, 0, 0], 1, 1, page + i % 64);
            assert_eq!(fill(page + i), expected);
        }
    }
    for (profile, value) in [(FillProfile::Zeros, 0), (FillProfile::Ones, 0xff)] {
        let power = PowerOn { profile, ..power };
        assert_eq!(power.page_byte([1, 0, 0, 0], 1, 1, 0x1234), value);
    }
}

#[test]
fn provisional_pass_has_no_hash_or_file_until_restored() {
    let mut m = machine(v2(), 1, 1);
    let bytes = image(&m);
    let mut scratch = Scratch::new(m.sys.st);
    let mut cache = HashCache::new(&m, &mut scratch);
    m.begin_provisional();
    assert_eq!(
        hash(&mut m, &mut cache, &mut scratch),
        Err(StateError::Provisional)
    );
    assert_eq!(
        encode(&m, &identity(), &mut [], &mut scratch),
        Err(Error::Scalar(StateError::Provisional))
    );
    read(&mut m, &identity(), &bytes, MediaPolicy::Require).unwrap();
    hash(&mut m, &mut cache, &mut scratch).unwrap();
}

#[derive(Clone, Copy, Pod)]
struct Core<const RELEASE: u8> {
    #[id(1)]
    entry: u16,
    #[id(2)]
    #[index(Self::TABLE)]
    pc: u16,
    #[id(3)]
    latch: u16,
}
impl<const RELEASE: u8> Core<RELEASE> {
    const BASE: u16 = if RELEASE == 0 { 10 } else { 100 };
    /// The generated table `pc` indexes. Later releases regenerate it longer.
    const TABLE: &'static [u8] = if RELEASE == 0 { &[0; 12] } else { &[0; 300] };
    fn new() -> Self {
        Self {
            entry: 0,
            pc: Self::BASE + 1,
            latch: 70,
        }
    }
    fn finish(&mut self) {
        self.latch += if self.pc >= 200 || RELEASE < 2 { 1 } else { 2 };
        self.pc = Self::BASE;
    }
}
impl<const RELEASE: u8> CpuFile for Core<RELEASE> {
    fn indices(&self) -> (u16, u16) {
        (self.entry, self.pc)
    }
    fn set_indices(&mut self, (entry, pc): (u16, u16)) {
        self.entry = entry;
        self.pc = pc;
    }
    fn address(&self, key: Key) -> Result<Continuation, Error> {
        let legacy = self.pc >= 200;
        let base = if legacy { 200 } else { Self::BASE };
        let step = self
            .pc
            .checked_sub(base)
            .filter(|s| *s < 2)
            .ok_or(Error::Continuation(key, 17))?;
        let (digest, rev) = if legacy {
            (42, 1)
        } else {
            Self::current(17).unwrap()
        };
        Ok(Continuation {
            form: 17,
            digest,
            behaviour_rev: rev,
            segment: 1,
            step,
            position: 2,
        })
    }
    fn current(form: u16) -> Option<(u64, u32)> {
        (form == 17).then_some(if RELEASE < 2 { (42, 1) } else { (43, 2) })
    }
    fn exact(a: Continuation) -> Option<(u16, u16)> {
        (a.step < 2 && a.segment == 1 && a.position == 2).then(|| (0, Self::BASE + a.step))
    }
    fn previous(&mut self, a: Continuation) -> Option<(u16, u16)> {
        if (a.form, a.digest, a.behaviour_rev, a.segment, a.position) != (17, 42, 1, 1, 2)
            || a.step >= 2
        {
            return None;
        }
        match RELEASE {
            2 => {
                self.latch = self.latch.checked_sub(1)?;
                Self::exact(a)
            }
            3 => Some((0, 200 + a.step)),
            _ => None,
        }
    }
}
impl<const R: u8> Fixture for Core<R> {
    const SCHEMA: Schema<Self> = Schema {
        tag: *b"TCPU",
        version: 1,
        previous: None,
    };
    fn valid(self) -> bool {
        self.entry == 0
    }
    fn visit<V: Visitor>(&mut self, v: &mut V) -> Result<(), Error> {
        self.visit_cpu(
            [1, 0, 0, 0],
            &Schema {
                tag: Self::SCHEMA.tag,
                version: 1,
                previous: None,
            },
            v,
        )
    }
}
#[test]
fn mid_instruction_file_executes_after_reorder_migration_or_retention() {
    // A table that grew from 12 rows to 300 is the same File layout: the
    // image holds a form-local step, never the index (ADR-0003 §6.2).
    assert_eq!(layout::<CpuImage<Core<0>>>(), layout::<CpuImage<Core<1>>>());
    let old = machine(Core::<0>::new(), 1, 1);
    let file = image(&old);
    // The same index is still refused where it is one: positional bytes.
    let mut index = Core::<0>::new();
    assert!(index.get(&mut &[0, 0, 0, 11, 0, 0][..]).is_ok());
    assert!(index.get(&mut &[0, 0, 0, 12, 0, 0][..]).is_err());
    let mut reordered = machine(Core::<1>::new(), 2, 1);
    assert_eq!(
        read(&mut reordered, &identity(), &file, MediaPolicy::Require)
            .unwrap()
            .compatibility,
        Compatibility::Exact
    );
    assert_eq!(reordered.sys.st.pc, 101);
    let mut migrated = machine(Core::<2>::new(), 3, 1);
    assert_eq!(
        read(&mut migrated, &identity(), &file, MediaPolicy::Require)
            .unwrap()
            .compatibility,
        Compatibility::Migrated
    );
    migrated.sys.st.finish();
    assert_eq!(migrated.sys.st.latch, 71);
    let mut retained = machine(Core::<3>::new(), 4, 1);
    assert_eq!(
        read(&mut retained, &identity(), &file, MediaPolicy::Require)
            .unwrap()
            .compatibility,
        Compatibility::Migrated
    );
    assert_eq!(retained.sys.st.pc, 201);
    retained.sys.st.finish();
    assert_eq!(retained.sys.st.latch, 71);
    retained.sys.st.finish();
    assert_eq!(retained.sys.st.latch, 73);
    let mut incompatible = machine(Core::<4>::new(), 5, 1);
    let before = digest(&mut incompatible);
    assert!(matches!(
        read(&mut incompatible, &identity(), &file, MediaPolicy::Require),
        Err(Error::Continuation(_, 17))
    ));
    assert_eq!(digest(&mut incompatible), before);
}

#[derive(Clone, Copy, Pod)]
#[retired(2)]
struct Added {
    #[id(1)]
    renamed: u16,
    #[id(3)]
    enabled: bool,
    #[id(4)]
    extra: u8,
}
impl Fixture for Added {
    // The defect under test: a field was added and the version was kept.
    const SCHEMA: Schema<Self> = Schema {
        tag: TAG,
        version: 2,
        previous: None,
    };
    fn valid(self) -> bool {
        true
    }
}

/// What moves a File layout digest, and what must not (ADR-0003 §2.2, §6.1).
#[test]
fn layout_digest_follows_ids_types_and_ranges_only() {
    const SHORT: [u8; 3] = [0; 3];
    const LONG: [u8; 400] = [0; 400];
    #[derive(Clone, Copy, Pod)]
    #[retired(2)]
    struct Renamed {
        #[id(1)]
        counter: u16,
        #[id(3)]
        running: bool,
    }
    #[derive(Clone, Copy, Pod)]
    #[retired(2)]
    struct Ranged {
        #[id(1)]
        #[range(0..100)]
        renamed: u16,
        #[id(3)]
        enabled: bool,
    }
    #[derive(Clone, Copy, Pod)]
    #[retired(2)]
    struct Retyped {
        #[id(1)]
        renamed: u32,
        #[id(3)]
        enabled: bool,
    }
    #[derive(Clone, Copy, Pod)]
    struct Short {
        #[id(1)]
        #[index(SHORT)]
        at: u16,
    }
    #[derive(Clone, Copy, Pod)]
    struct Long {
        #[id(1)]
        #[index(LONG)]
        at: u16,
    }
    #[derive(Clone, Copy, Pod)]
    struct Plain {
        #[id(1)]
        at: u16,
    }
    let current = layout::<V2>();
    assert_eq!(current, layout::<Renamed>(), "a rename");
    assert_ne!(current, layout::<Added>());
    assert_ne!(current, layout::<Ranged>());
    assert_ne!(current, layout::<Retyped>());
    assert_ne!(current, layout::<V1>());
    assert_eq!(layout::<Short>(), layout::<Long>(), "a table length");
    assert_ne!(layout::<Short>(), layout::<Plain>());
}

/// A struct that changed and kept its version is refused by both ends,
/// naming the chunk, before a byte is written or committed (§6.1).
#[test]
fn a_layout_changed_under_its_version_is_schema_drift() {
    let mut drifted = machine(
        Added {
            renamed: 1,
            enabled: true,
            extra: 0,
        },
        1,
        1,
    );
    let mut scratch = Scratch::new(drifted.sys.st);
    let key = Key {
        tag: TAG,
        path: [0; 4],
        kind: 1,
    };
    assert_eq!(
        encode(&drifted, &identity(), &mut [0; 4096], &mut scratch),
        Err(Error::SchemaDrift(key))
    );
    let before = digest(&mut drifted);
    assert_eq!(
        read(
            &mut drifted,
            &identity(),
            &image(&machine(v2(), 2, 1)),
            MediaPolicy::Require
        ),
        Err(Error::SchemaDrift(key))
    );
    assert_eq!(digest(&mut drifted), before);
}

/// A refusal names what it refuses (ADR-0003 §6.1, §6.3).
#[test]
fn refusals_name_the_chunk_and_a_newer_container_is_newer() {
    let good = image(&machine(v2(), 1, 1));
    let parts = chunks(&good);
    let mut dst = machine(v2(), 2, 1);
    let before = digest(&mut dst);
    let mut refuse = |b: &[u8]| {
        let err = read(&mut dst, &identity(), b, MediaPolicy::Require).unwrap_err();
        assert_eq!(digest(&mut dst), before);
        err
    };
    let scalars = Key {
        tag: TAG,
        path: [0; 4],
        kind: 1,
    };
    // A `bool` that is neither 0 nor 1, under a good checksum.
    let mut rows = parts.clone();
    let last = rows[1].len() - 9;
    rows[1][last] = 2;
    seal(&mut rows[1]);
    assert_eq!(
        refuse(&assemble(&good, rows)),
        Error::Payload(scalars, StateError::InvalidScalar)
    );
    // An unknown field id in a chunk of the current version.
    let mut rows = parts.clone();
    rows[1][24] = 9;
    seal(&mut rows[1]);
    assert_eq!(
        refuse(&assemble(&good, rows)),
        Error::Payload(scalars, StateError::Layout)
    );
    // A page the bitmap announces and the payload does not hold.
    let mut rows = parts.clone();
    rows[2][30] = 1;
    seal(&mut rows[2]);
    assert!(matches!(
        refuse(&assemble(&good, rows)),
        Error::Payload(
            Key {
                kind: 2,
                tag: [b'M', b'E', b'M', 1],
                ..
            },
            _
        )
    ));
    let mut newer = good.clone();
    newer[5] = good[5] + 1;
    assert_eq!(refuse(&newer), Error::Newer);
    newer[5] = 0;
    assert_eq!(refuse(&newer), Error::Malformed);
}

#[test]
fn image_len_uses_chunk_framing_and_preserves_a_strict_file_reader() {
    let source = machine(v2(), 1, 1);
    let exact = image(&source);
    assert_eq!(image_len(&exact), Ok(exact.len()));

    let mut dst = machine(v2(), 2, 1);
    for padding in [[0; 32], [0xa5; 32]] {
        let padded = [&exact[..], &padding].concat();
        let used = image_len(&padded).unwrap();
        assert_eq!(used, exact.len());
        assert_eq!(
            read(&mut dst, &identity(), &padded, MediaPolicy::Require),
            Err(Error::Malformed)
        );
        read(&mut dst, &identity(), &padded[..used], MediaPolicy::Require).unwrap();
    }

    for end in 0..exact.len() {
        assert!(image_len(&exact[..end]).is_err(), "truncated at {end}");
    }

    // The first chunk claims more payload than the buffer contains.
    let mut bad = exact;
    let past_buffer = u32::try_from(bad.len()).unwrap();
    bad[41..45].copy_from_slice(&past_buffer.to_be_bytes());
    assert_eq!(image_len(&bad), Err(Error::Malformed));
    // On a 32-bit host, adding frame overhead to this length would overflow.
    bad[41..45].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(image_len(&bad), Err(Error::Malformed));
}

#[test]
fn session_chunks_are_keyed_as_session_data_and_read_without_a_machine() {
    let source = machine(v2(), 1, 1);
    let mut scratch = Scratch::new(source.sys.st);
    let key = |tag: &[u8; 4], kind| Key {
        tag: *tag,
        path: [0; 4],
        kind,
    };
    let chunk = |key, payload| SessionChunk {
        key,
        version: 7,
        layout: 0x5e55,
        payload,
    };
    let thumb = chunk(key(b"THMB", 0x81), &[9, 0, 0][..]);
    let meta = chunk(key(b"META", 0x80), &b"label"[..]);
    let spare = thumb.encoded_len().unwrap() + meta.encoded_len().unwrap();
    assert_eq!(spare, 2 * 31 + 3 + 5);
    let mut bytes = vec![
        0;
        buffer_requirements(&source, &identity(), &mut scratch)
            .unwrap()
            .0
            + spare
    ];
    let mut save = |session: &[SessionChunk<'_>], out: &mut [u8]| {
        encode_with_session(&source, &identity(), out, &mut scratch, session)
    };

    // The session door writes session chunks and nothing else: a core
    // kind would bypass the layout lock, and a second END would end the
    // image early for `image_len`.
    for refused in [key(b"META", 0x7f), key(b"TEST", 1), key(b"END ", 0x80)] {
        assert_eq!(
            save(&[chunk(refused, &[][..])], &mut bytes),
            Err(Error::Unknown(refused))
        );
    }
    assert_eq!(
        save(&[thumb, meta, thumb], &mut bytes),
        Err(Error::Duplicate(thumb.key))
    );
    let plain = image(&source);
    let short = plain.len() + spare - 1;
    assert_eq!(
        save(&[thumb, meta], &mut bytes[..short]),
        Err(Error::Capacity)
    );
    let used = save(&[thumb, meta], &mut bytes).unwrap();
    assert_eq!(used, plain.len() + spare);
    assert_eq!(image_len(&bytes), Ok(used));
    let file = &bytes[..used];

    // No machine: the reader lends them in key order.
    let mut directory = Directory::new(20);
    let read_back: Vec<_> = session_chunks(file, &mut directory).unwrap().collect();
    assert_eq!(read_back, [meta, thumb]);
    assert_eq!(
        session_chunks(&plain, &mut directory).unwrap().count(),
        0,
        "a File without session chunks has none"
    );

    // It refuses what the loader refuses about the container.
    // `META` was written last, so its payload ends before its checksum
    // and the 35-byte `END ` chunk.
    let mut flipped = file.to_vec();
    flipped[used - 35 - 8 - 1] ^= 1;
    let last = chunks(file).len() - 2;
    assert!(chunks(file)[last].starts_with(b"META"));
    assert_eq!(
        session_chunks(&flipped, &mut directory).err(),
        Some(Error::Checksum(meta.key))
    );
    assert_eq!(
        session_chunks(&[file, &[0][..]].concat(), &mut directory).err(),
        Some(Error::Malformed)
    );
    assert!(session_chunks(&file[..used - 1], &mut directory).is_err());
    let few = chunks(file).len() - 2;
    assert_eq!(
        session_chunks(file, &mut Directory::new(few)).err(),
        Some(Error::Capacity)
    );
    let mut parts = chunks(file);
    let end = parts.pop().unwrap();
    parts.push(parts[last].clone());
    parts.push(end);
    assert_eq!(
        session_chunks(&assemble(file, parts), &mut directory).err(),
        Some(Error::Duplicate(meta.key))
    );

    // A load skips them, and lends the same chunks after it commits.
    let mut dst = machine(v2(), 2, 1);
    let mut s = Scratch::new(dst.sys.st);
    let (report, lent) = decode_with_session(
        &mut dst,
        &identity(),
        file,
        &mut s,
        &mut directory,
        MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(lent.collect::<Vec<_>>(), [meta, thumb]);
    assert_eq!(digest(&mut dst), digest(&mut machine(v2(), 1, 1)));
}

#[test]
#[should_panic(expected = "expected schema row: 54455354 1 000000000000000a")]
fn registration_failure_reports_the_expected_row() {
    assert_locked_layout(*b"TEST", 1, 10);
}
