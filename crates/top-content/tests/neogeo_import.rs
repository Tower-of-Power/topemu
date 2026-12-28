// SPDX-License-Identifier: MPL-2.0
//! Acceptance tests for the Neo Geo catalogue importer (F-NG-CONTENT, #889).
//!
//! Every archive here is synthetic: bytes from a counter pattern, a recipe text
//! the test writes next to them. No test reads a ROM, a BIOS or a corpus file.
//! The module headers of `top_content::neogeo::{catalogue, recipe, import}` say
//! what each case must do.

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use top_content::neogeo::{
    Catalogue, Collection, Conflict, DirStore, ImportError, Importer, Inventory, MemberStore,
    MemoryStore, NeoError, PreparedImage, Region, UNIDENTIFIED_RECIPE, Unsupported, Via, ZipStore,
};

// ----------------------------------------------------------------- helpers

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add(u8::try_from(i % 251).unwrap().wrapping_mul(7)))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn sha1_hex(bytes: &[u8]) -> String {
    hex(&Sha1::digest(bytes))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&sha256(bytes))
}

fn step(name: &str, data: &[u8], op: &str, flags: &str) -> String {
    format!(
        "L\t{}\t{}\t{:08x}\t{name}\t{flags}\t{op}",
        sha1_hex(data),
        data.len(),
        crc32fast::hash(data)
    )
}

#[derive(Default)]
struct Recipe<'a> {
    set: &'a str,
    parent: &'a str,
    bios: &'a str,
    support: &'a str,
    ngh: &'a str,
    alias_of: &'a str,
    transforms: &'a str,
    devices: &'a str,
    cart_ram: u32,
}

fn header(r: &Recipe<'_>) -> String {
    let support = if r.support.is_empty() {
        "runnable"
    } else {
        r.support
    };
    format!(
        "R\tneogeo.{set}.r1\t{set}\t{parent}\t{bios}\t{support}\tstandard\t{ram}\t{ngh}\t{alias}\t{tr}\t{dev}\t\tdraft",
        set = r.set,
        parent = r.parent,
        bios = r.bios,
        ram = r.cart_ram,
        ngh = r.ngh,
        alias = r.alias_of,
        tr = r.transforms,
        dev = r.devices,
    )
}

/// The members every synthetic cartridge is made of.
struct Parts {
    a_p1: Vec<u8>,
    b_p1: Vec<u8>,
    s1: Vec<u8>,
    m1: Vec<u8>,
    v1: Vec<u8>,
    c1: Vec<u8>,
    c2: Vec<u8>,
}

impl Parts {
    fn new() -> Self {
        Self {
            a_p1: pattern(1, 8),
            b_p1: pattern(2, 8),
            s1: pattern(3, 32),
            m1: pattern(4, 4),
            v1: pattern(5, 8),
            c1: pattern(6, 128),
            c2: pattern(7, 128),
        }
    }

    /// A recipe whose P is `p1`, with the shared members in every region.
    fn recipe(&self, r: &Recipe<'_>, p1_name: &str, p1: &[u8]) -> Vec<String> {
        vec![
            header(r),
            "G\tP\t8\t".to_owned(),
            step(p1_name, p1, "WordSwap:0:8", ""),
            "G\tS\t32\t".to_owned(),
            step("s1.s1", &self.s1, "Copy:0:32", ""),
            "G\tM1\t4\t".to_owned(),
            step("m1.m1", &self.m1, "Copy:0:4", ""),
            "G\tVA\t8\t".to_owned(),
            step("v1.v1", &self.v1, "Copy:0:8", ""),
            "G\tC\t256\t".to_owned(),
            step("c1.c1", &self.c1, "Lane2:0:128", ""),
            step("c2.c2", &self.c2, "Lane2:1:128", ""),
        ]
    }

    /// The normalized regions the recipe above must produce for `p1`.
    fn expected(&self, p1: &[u8]) -> BTreeMap<Region, Vec<u8>> {
        let mut p = p1.to_vec();
        for pair in p.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        let mut c = vec![0; 256];
        for k in 0..128 {
            c[2 * k] = self.c1[k];
            c[2 * k + 1] = self.c2[k];
        }
        BTreeMap::from([
            (Region::P, p),
            (Region::S, self.s1.clone()),
            (Region::M1, self.m1.clone()),
            (Region::VA, self.v1.clone()),
            (Region::C, c),
        ])
    }

    /// Every member of the parent set `alpha`, named as its archive names them.
    fn alpha_archive(&self) -> MemoryStore {
        self.shared(MemoryStore::new().with("a-p1.p1", &self.a_p1))
    }

    fn shared(&self, store: MemoryStore) -> MemoryStore {
        store
            .with("s1.s1", &self.s1)
            .with("m1.m1", &self.m1)
            .with("v1.v1", &self.v1)
            .with("c1.c1", &self.c1)
            .with("c2.c2", &self.c2)
    }
}

/// The catalogue text of the parent `alpha` and its clone `alphb`.
fn family(parts: &Parts) -> String {
    let root = Recipe {
        set: "alpha",
        ..Recipe::default()
    };
    let clone = Recipe {
        set: "alphb",
        parent: "alpha",
        ..Recipe::default()
    };
    let mut lines = parts.recipe(&root, "a-p1.p1", &parts.a_p1);
    lines.extend(parts.recipe(&clone, "b-p1.p1", &parts.b_p1));
    lines.join("\n")
}

fn regions_of(got: &top_content::neogeo::Imported) -> BTreeMap<Region, Vec<u8>> {
    let image = got.cartridge.image();
    Region::ALL
        .into_iter()
        .filter_map(|region| image.region(region).map(|bytes| (region, bytes.to_vec())))
        .collect()
}

fn is_conflict_recipes(error: &ImportError, via: Via, ids: &[&str]) -> bool {
    matches!(error, ImportError::Conflict(Conflict::Recipes { via: v, candidates })
        if *v == via && candidates.iter().map(String::as_str).eq(ids.iter().copied()))
}

// ------------------------------------------------------ layouts: the three

#[test]
fn a_non_merged_set_imports_with_its_regions_normalized() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let archive = parts.alpha_archive();
    let got = importer
        .import_set(None, &Collection::new("Alpha.ZIP", &archive))
        .unwrap();
    assert_eq!(got.via, Some(Via::SetName));
    assert_eq!(got.cartridge.recipe(), "neogeo.alpha.r1");
    assert_eq!(regions_of(&got), parts.expected(&parts.a_p1));
}

#[test]
fn a_split_clone_takes_its_shared_members_from_the_parent_archive() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let clone = MemoryStore::new().with("b-p1.p1", &parts.b_p1);
    let parent = parts.alpha_archive();
    let collection = Collection::new("alphb.zip", &clone).with_parent("alpha.zip", &parent);
    let got = importer.import_set(None, &collection).unwrap();
    assert_eq!(got.cartridge.recipe(), "neogeo.alphb.r1");
    assert_eq!(regions_of(&got), parts.expected(&parts.b_p1));
}

#[test]
fn the_layout_does_not_change_the_compatibility_identity() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let clone = MemoryStore::new().with("b-p1.p1", &parts.b_p1);
    let parent = parts.alpha_archive();
    let split = importer
        .import_set(
            None,
            &Collection::new("alphb.zip", &clone).with_parent("alpha", &parent),
        )
        .unwrap();
    let full = parts.shared(MemoryStore::new().with("b-p1.p1", &parts.b_p1));
    let non_merged = importer
        .import_set(None, &Collection::new("alphb.zip", &full))
        .unwrap();
    let merged = parts.shared(
        MemoryStore::new()
            .with("alpha/a-p1.p1", &parts.a_p1)
            .with("alphb/b-p1.p1", &parts.b_p1),
    );
    let from_merged = importer
        .import_set(Some("alphb"), &Collection::new("games.zip", &merged))
        .unwrap();
    assert_eq!(split.cartridge.identity(), non_merged.cartridge.identity());
    assert_eq!(split.cartridge.identity(), from_merged.cartridge.identity());
    assert_eq!(
        split.cartridge.image().encode(),
        from_merged.cartridge.image().encode()
    );
}

#[test]
fn a_merged_archive_holds_several_playable_sets_and_the_caller_names_one() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let merged = parts.shared(
        MemoryStore::new()
            .with("alpha/a-p1.p1", &parts.a_p1)
            .with("alphb/b-p1.p1", &parts.b_p1),
    );
    let collection = Collection::new("games.zip", &merged);
    let error = importer.identify(None, &collection).unwrap_err();
    assert!(
        is_conflict_recipes(
            &error,
            Via::MemberHash,
            &["neogeo.alpha.r1", "neogeo.alphb.r1"]
        ),
        "{error:?}"
    );
    let by_set = importer.import_set(Some("alpha"), &collection).unwrap();
    assert_eq!(regions_of(&by_set), parts.expected(&parts.a_p1));
    let by_id = importer
        .import_set(Some("neogeo.alphb.r1"), &collection)
        .unwrap();
    assert_eq!(by_id.via, Some(Via::Id));
    assert_eq!(regions_of(&by_id), parts.expected(&parts.b_p1));
}

#[test]
fn a_renamed_archive_is_found_by_its_member_hashes() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let renamed = parts.shared(MemoryStore::new().with("whatever.bin", &parts.b_p1));
    let got = importer
        .import_set(None, &Collection::new("My Game (USA).zip", &renamed))
        .unwrap();
    assert_eq!(got.via, Some(Via::MemberHash));
    assert_eq!(got.cartridge.recipe(), "neogeo.alphb.r1");
}

#[test]
fn a_name_decides_before_the_hashes_are_looked_at() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    // The archive is called alphb and holds alpha's bytes: the name wins and
    // the missing member is reported, instead of the set being guessed.
    let archive = parts.alpha_archive();
    let error = importer
        .import_set(None, &Collection::new("alphb.zip", &archive))
        .unwrap_err();
    assert!(
        matches!(error, ImportError::MissingMember { ref member, .. } if member == "b-p1.p1"),
        "{error:?}"
    );
}

#[test]
fn a_typed_name_that_selects_nothing_falls_through_to_the_member_hashes() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let renamed = parts.shared(MemoryStore::new().with("whatever.bin", &parts.b_p1));
    let got = importer
        .import_set(Some("typo"), &Collection::new("x.zip", &renamed))
        .unwrap();
    assert_eq!(got.via, Some(Via::MemberHash));
    assert_eq!(got.cartridge.recipe(), "neogeo.alphb.r1");
}

#[test]
fn an_unknown_archive_with_unknown_contents_is_not_identified() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let stranger = MemoryStore::new().with("x.bin", &pattern(9, 16));
    let error = importer
        .import_set(None, &Collection::new("stranger.zip", &stranger))
        .unwrap_err();
    assert!(matches!(error, ImportError::NotIdentified), "{error:?}");
    let typed = importer
        .import_set(Some("nothing"), &Collection::new("alpha.zip", &stranger))
        .unwrap_err();
    assert!(matches!(typed, ImportError::NotIdentified), "{typed:?}");
}

// ------------------------------------------------------- the typed errors

#[test]
fn a_missing_parent_archive_is_named() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let clone = MemoryStore::new().with("b-p1.p1", &parts.b_p1);
    let error = importer
        .import_set(None, &Collection::new("alphb.zip", &clone))
        .unwrap_err();
    match error {
        ImportError::MissingParent { recipe, parent } => {
            assert_eq!(
                (recipe.as_str(), parent.as_str()),
                ("neogeo.alphb.r1", "alpha")
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_parent_archive_that_lacks_the_member_is_a_missing_member() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let clone = MemoryStore::new().with("b-p1.p1", &parts.b_p1);
    let thin_parent = MemoryStore::new().with("a-p1.p1", &parts.a_p1);
    let collection = Collection::new("alphb.zip", &clone).with_parent("alpha", &thin_parent);
    let error = importer.import_set(None, &collection).unwrap_err();
    match error {
        ImportError::MissingMember {
            recipe,
            member,
            sha1,
        } => {
            assert_eq!(recipe, "neogeo.alphb.r1");
            assert_eq!(member, "s1.s1");
            assert_eq!(sha1_hex(&parts.s1), hex(&sha1));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_member_of_the_right_name_and_other_bytes_is_a_hash_mismatch() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let wrong = pattern(99, 8);
    let archive = parts.shared(MemoryStore::new().with("a-p1.p1", &wrong));
    let error = importer
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap_err();
    match error {
        ImportError::HashMismatch {
            member,
            archive,
            expected,
            actual,
        } => {
            assert_eq!(
                (member.as_str(), archive.as_str()),
                ("a-p1.p1", "alpha.zip")
            );
            assert_eq!(<[u8; 20]>::from(Sha1::digest(&parts.a_p1)), expected);
            assert_eq!(<[u8; 20]>::from(Sha1::digest(&wrong)), actual);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_member_of_the_right_name_and_another_size_is_a_size_mismatch() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let archive = parts.shared(MemoryStore::new().with("a-p1.p1", &pattern(1, 6)));
    let error = importer
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap_err();
    assert!(
        matches!(error, ImportError::SizeMismatch { ref member, expected: 8, actual: 6 } if member == "a-p1.p1"),
        "{error:?}"
    );
}

#[test]
fn the_name_is_ignored_when_the_hash_decides() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    // Every member has an unrelated name. One name is used twice with
    // different bytes: the entry that matches the hash is the one taken.
    let archive = MemoryStore::new()
        .with("one", &pattern(50, 8))
        .with("one", &parts.a_p1)
        .with("two", &parts.s1)
        .with("three", &parts.m1)
        .with("four", &parts.v1)
        .with("five", &parts.c1)
        .with("six", &parts.c2);
    let got = importer
        .import_set(Some("alpha"), &Collection::new("x.zip", &archive))
        .unwrap();
    assert_eq!(regions_of(&got), parts.expected(&parts.a_p1));
}

#[test]
fn conflicting_members_with_no_match_are_a_conflict_not_a_guess() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let archive = parts.shared(
        MemoryStore::new()
            .with("a-p1.p1", &pattern(40, 8))
            .with("sub/a-p1.p1", &pattern(41, 8)),
    );
    let error = importer
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap_err();
    match error {
        ImportError::Conflict(Conflict::Members {
            recipe,
            member,
            archive,
            entries,
        }) => {
            assert_eq!(recipe, "neogeo.alpha.r1");
            assert_eq!(member, "a-p1.p1");
            assert_eq!(archive, "alpha.zip");
            assert_eq!(entries, ["a-p1.p1", "sub/a-p1.p1"]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_recipes_at_one_alias_are_a_conflict_listing_both() {
    let parts = Parts::new();
    let text = format!("A\tshared\talphb\nA\tshared\talpha\n{}", family(&parts));
    let catalogue = Catalogue::parse(&text).unwrap();
    let importer = Importer::new(&catalogue);
    let archive = parts.alpha_archive();
    let error = importer
        .import_set(Some("shared"), &Collection::new("alpha.zip", &archive))
        .unwrap_err();
    assert!(
        is_conflict_recipes(&error, Via::Alias, &["neogeo.alpha.r1", "neogeo.alphb.r1"]),
        "{error:?}"
    );
}

#[test]
fn a_bios_archive_is_the_last_place_a_member_is_looked_for() {
    let parts = Parts::new();
    let bios_member = pattern(60, 32);
    let recipe = Recipe {
        set: "gamma",
        bios: "neogeo",
        ..Recipe::default()
    };
    let lines = [
        header(&recipe),
        "G\tP\t8\t".to_owned(),
        step("g-p1.p1", &parts.a_p1, "WordSwap:0:8", ""),
        "G\tS\t32\t".to_owned(),
        step("sfix.sfix", &bios_member, "Copy:0:32", ""),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &parts.m1, "Copy:0:4", ""),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &parts.v1, "Copy:0:8", ""),
        "G\tC\t256\t".to_owned(),
        step("c1.c1", &parts.c1, "Lane2:0:128", ""),
        step("c2.c2", &parts.c2, "Lane2:1:128", ""),
    ];
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let importer = Importer::new(&catalogue);
    let set = MemoryStore::new()
        .with("g-p1.p1", &parts.a_p1)
        .with("m1.m1", &parts.m1)
        .with("v1.v1", &parts.v1)
        .with("c1.c1", &parts.c1)
        .with("c2.c2", &parts.c2);
    let without = importer
        .import_set(None, &Collection::new("gamma.zip", &set))
        .unwrap_err();
    assert!(
        matches!(without, ImportError::MissingBios { ref bios, .. } if bios == "neogeo"),
        "{without:?}"
    );
    let bios = MemoryStore::new().with("sfix.sfix", &bios_member);
    let with = importer
        .import_set(
            None,
            &Collection::new("gamma.zip", &set).with_bios("neogeo.zip", &bios),
        )
        .unwrap();
    assert_eq!(regions_of(&with)[&Region::S], bios_member);
}

// --------------------------------------------------- support and devices

fn unsupported(error: ImportError) -> Unsupported {
    match error {
        ImportError::RecipeUnsupported { reason, .. } => reason,
        other => panic!("{other:?}"),
    }
}

fn with_header(parts: &Parts, recipe: &Recipe<'_>) -> Catalogue {
    let lines = parts.recipe(recipe, "a-p1.p1", &parts.a_p1);
    Catalogue::parse(&lines.join("\n")).unwrap()
}

#[test]
fn support_levels_and_missing_capabilities_are_typed_refusals() {
    let parts = Parts::new();
    let archive = parts.alpha_archive();
    let collection = Collection::new("alpha.zip", &archive);
    let reason = |recipe: Recipe<'_>, devices: &[&str]| {
        let catalogue = with_header(&parts, &recipe);
        let importer = Importer::new(&catalogue).with_devices(devices);
        importer.import_set(None, &collection).map(|_| ())
    };
    assert_eq!(
        unsupported(
            reason(
                Recipe {
                    set: "alpha",
                    support: "listed-only",
                    ..Recipe::default()
                },
                &[]
            )
            .unwrap_err()
        ),
        Unsupported::ListedOnly
    );
    assert_eq!(
        unsupported(
            reason(
                Recipe {
                    set: "alpha",
                    support: "refused",
                    ..Recipe::default()
                },
                &[]
            )
            .unwrap_err()
        ),
        Unsupported::Refused
    );
    assert_eq!(
        unsupported(
            reason(
                Recipe {
                    set: "alpha",
                    transforms: "cmc42",
                    ..Recipe::default()
                },
                &[]
            )
            .unwrap_err()
        ),
        Unsupported::Transform("cmc42".to_owned())
    );
    assert_eq!(
        unsupported(
            reason(
                Recipe {
                    set: "alpha",
                    devices: "sma-id",
                    ..Recipe::default()
                },
                &[]
            )
            .unwrap_err()
        ),
        Unsupported::Device("sma-id".to_owned())
    );
    assert!(
        reason(
            Recipe {
                set: "alpha",
                devices: "sma-id",
                ..Recipe::default()
            },
            &["sma-id"]
        )
        .is_ok()
    );
}

#[test]
fn a_protection_input_region_makes_a_set_unsupported() {
    let parts = Parts::new();
    let recipe = Recipe {
        set: "alpha",
        ..Recipe::default()
    };
    let mut lines = parts.recipe(&recipe, "a-p1.p1", &parts.a_p1);
    let crypt = pattern(70, 16);
    lines.push("G\tM1-crypt\t16\t".to_owned());
    lines.push(step("m1c.m1", &crypt, "Copy:0:16", ""));
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let archive = parts.shared(
        MemoryStore::new()
            .with("a-p1.p1", &parts.a_p1)
            .with("m1c.m1", &crypt),
    );
    let error = Importer::new(&catalogue)
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap_err();
    assert_eq!(unsupported(error), Unsupported::ExtraRegion("M1-crypt"));
}

#[test]
fn a_set_the_inventory_knows_and_no_recipe_covers_is_identified_unsupported() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let inventory = Inventory::parse(&format!(
        "S\tmame-arcade\t{rev}\tghost\t\tneogeo\tA Ghost\t1990\tNobody\nM\tg.p1\t8\t00000001\t{sha}\tP\t0\t\t\n",
        rev = "7".repeat(40),
        sha = "0".repeat(40)
    ))
    .unwrap();
    let importer = Importer::new(&catalogue).with_inventory(&inventory);
    let stranger = MemoryStore::new().with("x.bin", &pattern(9, 16));
    let error = importer
        .import_set(None, &Collection::new("ghost.zip", &stranger))
        .unwrap_err();
    assert_eq!(unsupported(error), Unsupported::NoRecipe);
}

#[test]
fn the_shipped_catalogue_lists_every_set_and_supports_none_unreviewed() {
    let catalogue = top_content::neogeo::recipe::builtin().unwrap();
    let inventory = top_content::neogeo::inventory::builtin().unwrap();
    let importer = Importer::new(catalogue).with_inventory(inventory);
    // The name selects the listed-only cthd2003 bootleg recipe (#972) even with
    // synthetic archive contents.
    let archive = MemoryStore::new().with("x.bin", &pattern(1, 8));
    let error = importer
        .import_set(None, &Collection::new("cthd2003.zip", &archive))
        .unwrap_err();
    assert_eq!(unsupported(error), Unsupported::ListedOnly);
}

// ------------------------------------------------------------- operations

/// A one-region recipe over `member`, padded with filler regions that satisfy
/// the loader's required regions.
fn ops_catalogue(
    declared: u32,
    member: &[u8],
    ops: &str,
    flags: &str,
    extra: &[String],
) -> Catalogue {
    let parts = Parts::new();
    let recipe = Recipe {
        set: "ops",
        ..Recipe::default()
    };
    let mut lines = vec![
        header(&recipe),
        format!("G\tP\t{declared}\t"),
        step("m.bin", member, ops, flags),
    ];
    lines.extend(extra.iter().cloned());
    lines.extend([
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &parts.s1, "Copy:0:32", ""),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &parts.m1, "Copy:0:4", ""),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &parts.v1, "Copy:0:8", ""),
        "G\tC\t128\t".to_owned(),
        step("c1.c1", &parts.c1, "Copy:0:128", ""),
    ]);
    Catalogue::parse(&lines.join("\n")).unwrap()
}

fn ops_archive(member: &[u8]) -> MemoryStore {
    let parts = Parts::new();
    MemoryStore::new()
        .with("m.bin", member)
        .with("s1.s1", &parts.s1)
        .with("m1.m1", &parts.m1)
        .with("v1.v1", &parts.v1)
        .with("c1.c1", &parts.c1)
}

fn import_p(catalogue: &Catalogue, archive: &MemoryStore) -> Vec<u8> {
    let got = Importer::new(catalogue)
        .import_set(None, &Collection::new("ops.zip", archive))
        .unwrap();
    got.cartridge.p().to_vec()
}

#[test]
fn the_four_interleaves_place_bytes_where_the_layout_spec_says() {
    let m: Vec<u8> = (1..=8).collect();
    let archive = ops_archive(&m);
    // Lane2: byte k goes to offset + 2k.
    let lane2 = import_p(&ops_catalogue(16, &m, "Lane2:1:8", "", &[]), &archive);
    assert_eq!(lane2, [0, 1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8]);
    // Lane4: byte k goes to offset + 4k.
    let lane4 = import_p(&ops_catalogue(32, &m, "Lane4:2:8", "", &[]), &archive);
    assert_eq!(lane4[2], 1);
    assert_eq!(lane4[6], 2);
    assert_eq!(lane4[30], 8);
    assert_eq!(lane4.iter().filter(|b| **b != 0).count(), 8);
    // WordSwap: the bytes of each 16-bit word are exchanged.
    let swap = import_p(&ops_catalogue(8, &m, "WordSwap:0:8", "", &[]), &archive);
    assert_eq!(swap, [2, 1, 4, 3, 6, 5, 8, 7]);
    // WordLane4: word k goes to offset + 4k, bytes exchanged.
    let word4 = import_p(&ops_catalogue(16, &m, "WordLane4:2:8", "", &[]), &archive);
    assert_eq!(word4, [0, 0, 2, 1, 0, 0, 4, 3, 0, 0, 6, 5, 0, 0, 8, 7]);
}

#[test]
fn continue_skip_reload_and_fill_follow_the_recipe() {
    let m: Vec<u8> = (1..=12).collect();
    let archive = ops_archive(&m);
    // First four bytes, skip four, then the last four at 8. Lane2 inherited.
    let cont = import_p(
        &ops_catalogue(16, &m, "Lane2:0:4,Skip:4,Continue:8:4", "", &[]),
        &archive,
    );
    assert_eq!(cont, [1, 0, 2, 0, 3, 0, 4, 0, 9, 0, 10, 0, 11, 0, 12, 0]);
    // The same member again from its first byte.
    let reload = import_p(
        &ops_catalogue(16, &m, "Copy:0:12,Reload:12:4", "", &[]),
        &archive,
    );
    assert_eq!(&reload[..12], &m[..]);
    assert_eq!(&reload[12..], &m[..4]);
    // A fill step over a later range, and a later write replaces an earlier one.
    let fill = vec![
        "L\t\t4\t\t\t\tFill:12:4:170".to_owned(),
        "L\t\t2\t\t\t\tFill:0:2:1".to_owned(),
    ];
    let catalogue = ops_catalogue(16, &m, "Copy:0:12", "", &fill);
    assert_eq!(
        import_p(&catalogue, &archive),
        [1, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 170, 170, 170, 170]
    );
}

#[test]
fn a_no_dump_member_leaves_its_range_zero_and_a_bad_dump_is_accepted() {
    let m: Vec<u8> = (1..=8).collect();
    let nodump = "L\t\t8\t\tsram.v1\tno-dump\tCopy:8:8".to_owned();
    let catalogue = ops_catalogue(16, &m, "Copy:0:8", "bad-dump", &[nodump]);
    let archive = ops_archive(&m);
    let p = import_p(&catalogue, &archive);
    assert_eq!(&p[..8], &m[..]);
    assert_eq!(&p[8..], &[0; 8]);
}

#[test]
fn a_pinned_normalized_hash_is_enforced() {
    let m: Vec<u8> = (1..=8).collect();
    let archive = ops_archive(&m);
    let good = sha256_hex(&m);
    let text = |hash: &str| {
        let parts = Parts::new();
        let recipe = Recipe {
            set: "ops",
            ..Recipe::default()
        };
        let mut out = vec![
            header(&recipe),
            format!("G\tP\t8\t{hash}"),
            step("m.bin", &m, "Copy:0:8", ""),
        ];
        out.extend([
            "G\tS\t32\t".to_owned(),
            step("s1.s1", &parts.s1, "Copy:0:32", ""),
            "G\tM1\t4\t".to_owned(),
            step("m1.m1", &parts.m1, "Copy:0:4", ""),
            "G\tVA\t8\t".to_owned(),
            step("v1.v1", &parts.v1, "Copy:0:8", ""),
            "G\tC\t128\t".to_owned(),
            step("c1.c1", &parts.c1, "Copy:0:128", ""),
        ]);
        Catalogue::parse(&out.join("\n")).unwrap()
    };
    let ok = text(&good);
    assert!(
        Importer::new(&ok)
            .import_set(None, &Collection::new("ops.zip", &archive))
            .is_ok()
    );
    let bad = text(&sha256_hex(b"other"));
    let error = Importer::new(&bad)
        .import_set(None, &Collection::new("ops.zip", &archive))
        .unwrap_err();
    assert!(
        matches!(error, ImportError::NormalizedMismatch { region: "P", .. }),
        "{error:?}"
    );
}

// -------------------------------------------------------------------- .neo

fn neo_file(parts: &Parts, ngh: u32, with_vb: bool) -> (Vec<u8>, BTreeMap<Region, Vec<u8>>) {
    let mut stored_p = parts.a_p1.clone();
    for pair in stored_p.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }
    let c: Vec<u8> = parts.c1.iter().chain(parts.c2.iter()).copied().collect();
    let vb = if with_vb { vec![0xee; 4] } else { Vec::new() };
    let sizes = [
        stored_p.len(),
        parts.s1.len(),
        parts.m1.len(),
        parts.v1.len(),
        vb.len(),
        c.len(),
    ];
    let mut out = vec![0_u8; 4096];
    out[..4].copy_from_slice(b"NEO\x01");
    for (i, size) in sizes.iter().enumerate() {
        out[4 + 4 * i..8 + 4 * i].copy_from_slice(&u32::try_from(*size).unwrap().to_le_bytes());
    }
    out[40..44].copy_from_slice(&ngh.to_le_bytes());
    out[44..52].copy_from_slice(b"Synth ok");
    for part in [&stored_p, &parts.s1, &parts.m1, &parts.v1, &vb, &c] {
        out.extend_from_slice(part);
    }
    let mut regions = BTreeMap::from([
        (Region::P, parts.a_p1.clone()),
        (Region::S, parts.s1.clone()),
        (Region::M1, parts.m1.clone()),
        (Region::VA, parts.v1.clone()),
        (Region::C, c),
    ]);
    if with_vb {
        regions.insert(Region::VB, vb);
    }
    (out, regions)
}

/// A recipe pinning the normalized regions of `regions`.
fn pinned(
    set: &str,
    ngh: &str,
    support: &str,
    regions: &BTreeMap<Region, Vec<u8>>,
    ram: u32,
) -> Vec<String> {
    let recipe = Recipe {
        set,
        ngh,
        support,
        cart_ram: ram,
        ..Recipe::default()
    };
    let mut lines = vec![header(&recipe)];
    for (region, data) in regions {
        lines.push(format!(
            "G\t{}\t{}\t{}",
            region.name(),
            data.len(),
            sha256_hex(data)
        ));
    }
    lines
}

#[test]
fn a_neo_file_no_recipe_knows_is_an_unidentified_plain_cartridge() {
    let parts = Parts::new();
    let (file, regions) = neo_file(&parts, 0x1234, false);
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let got = Importer::new(&catalogue).import_neo(&file).unwrap();
    assert_eq!(got.cartridge.recipe(), UNIDENTIFIED_RECIPE);
    assert_eq!(got.cartridge.cart_ram_bytes(), 0);
    assert_eq!(got.via, None);
    assert_eq!(got.title.as_deref(), Some("Synth ok"));
    assert_eq!(regions_of(&got), regions);
    assert_eq!(got.cartridge.vb(), None);
}

#[test]
fn a_neo_file_is_identified_by_the_hashes_of_its_normalized_regions() {
    let parts = Parts::new();
    let (file, regions) = neo_file(&parts, 0x242, false);
    let mut lines = pinned("neo", "578", "runnable", &regions, 2048);
    lines.push("A\tsomething\tneo".to_owned());
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let got = Importer::new(&catalogue).import_neo(&file).unwrap();
    assert_eq!(got.via, Some(Via::NormalizedHash));
    assert_eq!(got.cartridge.recipe(), "neogeo.neo.r1");
    assert_eq!(got.cartridge.cart_ram_bytes(), 2048);
    assert_eq!(regions_of(&got), regions);
}

#[test]
fn a_neo_file_whose_ngh_a_recipe_carries_must_match_that_recipe() {
    let parts = Parts::new();
    // The recipe pins another P: the file is the same game id with other bytes.
    let (_, mut other) = neo_file(&parts, 0x242, false);
    other.insert(Region::S, pattern(77, 32));
    let (file, _) = neo_file(&parts, 0x242, false);
    let catalogue =
        Catalogue::parse(&pinned("neo", "578", "runnable", &other, 0).join("\n")).unwrap();
    let error = Importer::new(&catalogue).import_neo(&file).unwrap_err();
    assert!(
        matches!(error, ImportError::NeoNeedsRecipe { ngh: 0x242 }),
        "{error:?}"
    );
    // A different NGH is a different game: no recipe carries it.
    let (stranger, _) = neo_file(&parts, 0x999, false);
    assert!(Importer::new(&catalogue).import_neo(&stranger).is_ok());
}

#[test]
fn an_identified_neo_still_needs_a_runnable_recipe() {
    let parts = Parts::new();
    let (file, regions) = neo_file(&parts, 0x242, false);
    let catalogue =
        Catalogue::parse(&pinned("neo", "", "listed-only", &regions, 0).join("\n")).unwrap();
    let error = Importer::new(&catalogue).import_neo(&file).unwrap_err();
    assert_eq!(unsupported(error), Unsupported::ListedOnly);
}

#[test]
fn two_recipes_pinning_the_same_regions_are_a_conflict() {
    let parts = Parts::new();
    let (file, regions) = neo_file(&parts, 0x242, false);
    let mut lines = pinned("one", "", "runnable", &regions, 0);
    lines.extend(pinned("two", "", "runnable", &regions, 0));
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let error = Importer::new(&catalogue).import_neo(&file).unwrap_err();
    assert!(
        is_conflict_recipes(
            &error,
            Via::NormalizedHash,
            &["neogeo.one.r1", "neogeo.two.r1"]
        ),
        "{error:?}"
    );
    // The same cartridge under two names is one identity when the recipes are linked.
    let mut linked = pinned("one", "", "runnable", &regions, 0);
    let two = Recipe {
        set: "two",
        alias_of: "one",
        ..Recipe::default()
    };
    linked.push(header(&two));
    for (region, data) in &regions {
        linked.push(format!(
            "G\t{}\t{}\t{}",
            region.name(),
            data.len(),
            sha256_hex(data)
        ));
    }
    let catalogue = Catalogue::parse(&linked.join("\n")).unwrap();
    let got = Importer::new(&catalogue).import_neo(&file).unwrap();
    assert_eq!(got.cartridge.recipe(), "neogeo.one.r1");
}

#[test]
fn a_separate_v2_changes_which_recipe_matches() {
    let parts = Parts::new();
    let (shared_file, shared) = neo_file(&parts, 0x242, false);
    let (separate_file, separate) = neo_file(&parts, 0x242, true);
    let mut lines = pinned("shared", "", "runnable", &shared, 0);
    lines.extend(pinned("separate", "", "runnable", &separate, 0));
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let importer = Importer::new(&catalogue);
    assert_eq!(
        importer
            .import_neo(&shared_file)
            .unwrap()
            .cartridge
            .recipe(),
        "neogeo.shared.r1"
    );
    let got = importer.import_neo(&separate_file).unwrap();
    assert_eq!(got.cartridge.recipe(), "neogeo.separate.r1");
    assert_eq!(got.cartridge.vb(), Some(&[0xee; 4][..]));
}

#[test]
fn damaged_neo_files_are_typed_errors() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let (mut file, _) = neo_file(&parts, 1, false);
    file.push(0);
    assert!(matches!(
        importer.import_neo(&file).unwrap_err(),
        ImportError::Neo(NeoError::SizeMismatch { .. })
    ));
    assert!(matches!(
        importer.import_neo(&[0; 100]).unwrap_err(),
        ImportError::Neo(NeoError::Truncated)
    ));
    // Single regions of the loader's required set stay required.
    let (full, _) = neo_file(&parts, 1, false);
    let mut empty_s = full.clone();
    empty_s[8..12].copy_from_slice(&0_u32.to_le_bytes());
    let drop_from = 4096 + 8;
    empty_s.drain(drop_from..drop_from + 32);
    assert!(matches!(
        importer.import_neo(&empty_s).unwrap_err(),
        ImportError::Image(_)
    ));
}

#[test]
fn import_file_dispatches_on_the_magic() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let (neo, regions) = neo_file(&parts, 5, false);
    assert_eq!(regions_of(&importer.import_file(&neo).unwrap()), regions);
    let mut image = PreparedImage::new("synthetic.dispatch", 0).unwrap();
    for (region, data) in &regions {
        image.set_region(*region, data.clone()).unwrap();
    }
    let prepared = importer.import_file(&image.encode()).unwrap();
    assert_eq!(prepared.cartridge.recipe(), "synthetic.dispatch");
    assert!(matches!(
        importer
            .import_file(b"PK\x03\x04 not for this entry point")
            .unwrap_err(),
        ImportError::NotIdentified
    ));
}

// ------------------------------------------------- real files: zip, folder

#[test]
fn zip_and_folder_stores_list_and_read_their_entries() {
    use zip::{ZipWriter, write::SimpleFileOptions};
    let parts = Parts::new();
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("alpha.zip");
    let mut writer = ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
    writer
        .add_directory("folder/", SimpleFileOptions::default())
        .unwrap();
    for (name, data) in [
        ("a-p1.p1", &parts.a_p1),
        ("s1.s1", &parts.s1),
        ("m1.m1", &parts.m1),
        ("v1.v1", &parts.v1),
        ("folder/c1.c1", &parts.c1),
        ("c2.c2", &parts.c2),
    ] {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
    let zip = ZipStore::open(&zip_path).unwrap();
    let names: Vec<&str> = zip.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "a-p1.p1",
            "s1.s1",
            "m1.m1",
            "v1.v1",
            "folder/c1.c1",
            "c2.c2"
        ]
    );
    assert_eq!(zip.entries()[0].size, 8);
    assert_eq!(zip.entries()[0].crc32, crc32fast::hash(&parts.a_p1));
    assert_eq!(zip.read(4).unwrap(), parts.c1);

    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let got = Importer::new(&catalogue)
        .import_set(None, &Collection::new("alpha.zip", &zip))
        .unwrap();
    assert_eq!(regions_of(&got), parts.expected(&parts.a_p1));

    // Loose files: a BIOS set unpacked in a folder. Sub-folders are not entries.
    let loose = dir.path().join("loose");
    std::fs::create_dir(&loose).unwrap();
    std::fs::write(loose.join("sfix.sfix"), &parts.s1).unwrap();
    std::fs::create_dir(loose.join("nested")).unwrap();
    std::fs::write(loose.join("nested").join("ignored"), b"x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(loose.join("sfix.sfix"), loose.join("link")).unwrap();
    let store = DirStore::open(&loose).unwrap();
    assert_eq!(store.entries().len(), 1);
    assert_eq!(store.entries()[0].name, "sfix.sfix");
    assert_eq!(store.read(0).unwrap(), parts.s1);
    assert!(store.read(1).is_err());
}

#[test]
fn a_missing_or_broken_archive_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(ZipStore::open(&dir.path().join("absent.zip")).is_err());
    let bad = dir.path().join("bad.zip");
    std::fs::write(&bad, b"this is not a zip").unwrap();
    assert!(ZipStore::open(&bad).is_err());
}

#[test]
fn the_same_inputs_give_the_same_image_every_time() {
    let parts = Parts::new();
    let catalogue = Catalogue::parse(&family(&parts)).unwrap();
    let importer = Importer::new(&catalogue);
    let archive = parts.alpha_archive();
    let first = importer
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap();
    let second = importer
        .import_set(None, &Collection::new("alpha.zip", &archive))
        .unwrap();
    assert_eq!(
        first.cartridge.image().encode(),
        second.cartridge.image().encode()
    );
}

#[test]
fn kof98_p_transform_runs_before_normalized_hash_check() {
    use top_content::neogeo::kof98;

    let parts = Parts::new();
    let raw_p = pattern(9, kof98::P_BYTES);
    let mut expected_p = raw_p.clone();
    kof98::descramble_p(&mut expected_p).unwrap();
    let p_len = kof98::P_BYTES;
    let lines = vec![
        header(&Recipe {
            set: "kof98syn",
            transforms: kof98::TRANSFORM_TOKEN,
            devices: "kof98-overlay",
            ..Recipe::default()
        }),
        format!("G\tP\t{p_len}\t{}", sha256_hex(&expected_p)),
        step("kof98-p.p1", &raw_p, &format!("Copy:0:{p_len}"), ""),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &parts.s1, "Copy:0:32", ""),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &parts.m1, "Copy:0:4", ""),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &parts.v1, "Copy:0:8", ""),
        "G\tC\t256\t".to_owned(),
        step("c1.c1", &parts.c1, "Lane2:0:128", ""),
        step("c2.c2", &parts.c2, "Lane2:1:128", ""),
    ];
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let archive = parts.shared(MemoryStore::new().with("kof98-p.p1", &raw_p));
    let collection = Collection::new("kof98syn.zip", &archive);

    // Without offering the runtime overlay device, the set is refused by device.
    let err = Importer::new(&catalogue)
        .import_set(None, &collection)
        .unwrap_err();
    assert_eq!(
        unsupported(err),
        Unsupported::Device("kof98-overlay".to_owned())
    );

    // With the device offered, kof98-p runs and satisfies the pinned normalized SHA-256.
    let got = Importer::new(&catalogue)
        .with_devices(&["kof98-overlay"])
        .import_set(None, &collection)
        .unwrap();
    assert_eq!(got.cartridge.p(), expected_p.as_slice());

    // A kof98-p recipe whose P region is not 6 MiB fails with a typed SizeMismatch.
    let bad_lines = parts.recipe(
        &Recipe {
            set: "badkof98",
            transforms: kof98::TRANSFORM_TOKEN,
            ..Recipe::default()
        },
        "a-p1.p1",
        &parts.a_p1,
    );
    let bad_cat = Catalogue::parse(&bad_lines.join("\n")).unwrap();
    let bad_archive = parts.alpha_archive();
    let err = Importer::new(&bad_cat)
        .import_set(None, &Collection::new("badkof98.zip", &bad_archive))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::SizeMismatch {
            expected,
            actual: 8,
            ..
        } if expected == u64::try_from(kof98::P_BYTES).unwrap()
    ));
}

#[test]
fn pvc_p_transform_runs_before_normalized_hash_check() {
    use top_content::neogeo::pvc;

    let parts = Parts::new();
    let p_len = pvc::PVC_P_8M_BYTES;
    let raw_p = pattern(11, p_len);
    let mut expected_p = raw_p.clone();
    pvc::apply_pvc_p(&mut expected_p, pvc::PvcTransform::Mslug5).unwrap();
    let lines = vec![
        header(&Recipe {
            set: "pvcsyn",
            transforms: pvc::PvcTransform::Mslug5.token(),
            devices: "pvc",
            ..Recipe::default()
        }),
        format!("G\tP\t{p_len}\t{}", sha256_hex(&expected_p)),
        step("pvc-p.p1", &raw_p, &format!("Copy:0:{p_len}"), ""),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &parts.s1, "Copy:0:32", ""),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &parts.m1, "Copy:0:4", ""),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &parts.v1, "Copy:0:8", ""),
        "G\tC\t256\t".to_owned(),
        step("c1.c1", &parts.c1, "Lane2:0:128", ""),
        step("c2.c2", &parts.c2, "Lane2:1:128", ""),
    ];
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let archive = parts.shared(MemoryStore::new().with("pvc-p.p1", &raw_p));
    let collection = Collection::new("pvcsyn.zip", &archive);

    // Without offering the runtime PVC device, the set is refused by device.
    let err = Importer::new(&catalogue)
        .import_set(None, &collection)
        .unwrap_err();
    assert_eq!(unsupported(err), Unsupported::Device("pvc".to_owned()));

    // With the device offered, pvc-p-mslug5 runs and satisfies the pinned normalized SHA-256.
    let got = Importer::new(&catalogue)
        .with_devices(&["pvc"])
        .import_set(None, &collection)
        .unwrap();
    assert_eq!(got.cartridge.p(), expected_p.as_slice());

    // A pvc-p recipe whose P region has the wrong size fails with a typed SizeMismatch.
    let bad_lines = parts.recipe(
        &Recipe {
            set: "badpvc",
            transforms: pvc::PvcTransform::Kof2003.token(),
            ..Recipe::default()
        },
        "a-p1.p1",
        &parts.a_p1,
    );
    let bad_cat = Catalogue::parse(&bad_lines.join("\n")).unwrap();
    let bad_archive = parts.alpha_archive();
    let err = Importer::new(&bad_cat)
        .import_set(None, &Collection::new("badpvc.zip", &bad_archive))
        .unwrap_err();
    assert!(matches!(
        err,
        ImportError::SizeMismatch {
            expected,
            actual: 8,
            ..
        } if expected == u64::try_from(pvc::PVC_P_9M_BYTES).unwrap()
    ));
}

#[test]
fn single_source_bootleg_graphics_follow_lane_assembly_and_precede_hash_checks() {
    use top_content::neogeo::{CmcChip, CmcTitle, apply_cmc_c};

    let parts = Parts::new();
    let archive = parts.alpha_archive();
    let catalogue = top_content::neogeo::recipe::builtin().unwrap();
    for (set, sprite_token) in [("garoubl", "boot-c-a6"), ("mslug3b6", "cmc42-c-ad")] {
        let row = catalogue.by_set(set).unwrap();
        assert_eq!(row.transforms, ["boot-s-d0-d5", sprite_token]);
        assert_eq!(row.board, "standard");
        assert!(row.devices.is_empty());
        let err = Importer::new(catalogue)
            .import_set(Some(set), &Collection::new("alpha.zip", &archive))
            .unwrap_err();
        assert_eq!(unsupported(err), Unsupported::ListedOnly);

        // Only the synthetic cartridge is runnable. Use the actual recipe
        // tokens with a different name and no parent or runtime devices.
        let mut lines = parts.recipe(
            &Recipe {
                set: "alpha",
                transforms: &row.transforms.join(","),
                ..Recipe::default()
            },
            "a-p1.p1",
            &parts.a_p1,
        );
        let mut expected = parts.expected(&parts.a_p1);
        let fix = expected.get_mut(&Region::S).unwrap();
        for byte in &mut *fix {
            *byte = (*byte & 0xde) | ((*byte & 1) << 5) | ((*byte & 0x20) >> 5);
        }
        fix.resize(64, 0);
        lines[3] = format!("G\tS\t64\t{}", sha256_hex(fix));
        let sprites = expected.get_mut(&Region::C).unwrap();
        if set == "garoubl" {
            for (i, byte) in sprites.iter_mut().enumerate() {
                let lane = if i % 2 == 0 { &parts.c1 } else { &parts.c2 };
                *byte = lane[(i / 2) ^ 32];
            }
        } else {
            apply_cmc_c(sprites, CmcChip::Cmc42, CmcTitle::Mslug3.key()).unwrap();
        }
        lines[9] = format!("G\tC\t256\t{}", sha256_hex(sprites));
        let synthetic = Catalogue::parse(&lines.join("\n")).unwrap();
        let got = Importer::new(&synthetic)
            .import_set(None, &Collection::new("alpha.zip", &archive))
            .unwrap();
        assert_eq!(regions_of(&got), expected, "{set}");
    }
}

#[test]
fn bootleg_graphics_reject_duplicate_conflicting_or_missing_inputs() {
    let parts = Parts::new();
    let archive = parts.alpha_archive();
    for transforms in [
        "boot-s-d0-d5,boot-s-d0-d5",
        "boot-c-a6,boot-c-a6",
        "boot-c-a6,cmc42-c-ad",
        "cmc42-c-ad,cmc-s,boot-s-d0-d5",
        "boot-s-d0-d5",
        "boot-c-a6",
    ] {
        let mut lines = parts.recipe(
            &Recipe {
                set: "alpha",
                transforms,
                ..Recipe::default()
            },
            "a-p1.p1",
            &parts.a_p1,
        );
        match transforms {
            "boot-s-d0-d5" => lines.retain(|line| !line.contains("s1.s1")),
            "boot-c-a6" => lines.truncate(9),
            _ => {}
        }
        let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
        let error = Importer::new(&catalogue)
            .import_set(None, &Collection::new("alpha.zip", &archive))
            .unwrap_err();
        assert!(
            matches!(error, ImportError::BadRecipe { .. }),
            "{transforms}"
        );
    }
}

#[test]
fn normalized_neo_skips_bootleg_graphics_wiring() {
    let (file, regions) = neo_file(&Parts::new(), 0x242, false);
    let mut lines = pinned("neo", "578", "runnable", &regions, 0);
    lines[0] = header(&Recipe {
        set: "neo",
        ngh: "578",
        transforms: "boot-s-d0-d5,boot-c-a6",
        ..Recipe::default()
    });
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let got = Importer::new(&catalogue).import_neo(&file).unwrap();
    assert_eq!(got.via, Some(Via::NormalizedHash));
    assert_eq!(regions_of(&got), regions);
}
