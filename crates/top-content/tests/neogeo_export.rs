// SPDX-License-Identifier: MPL-2.0
//! Acceptance tests for the Neo Geo `.neo` exporter (F-NG-NEO, #958).
//!
//! Every cartridge here is synthetic: bytes from a counter pattern and a recipe
//! text the test writes. No test reads a ROM, a BIOS or a corpus file. The module
//! headers of `top_content::neogeo::{export, neo_format}` say what each case
//! must do.

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use top_content::neogeo::{
    Cartridge, Catalogue, Collection, ExportError, Exporter, ImportError, Importer, Inventory,
    MemoryStore, Needs, NeoError, NeoFile, NeoMetadata, PreparedImage, Region, RegionFault,
    Support, UNIDENTIFIED_RECIPE, Via,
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

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The six normalized regions of one synthetic cartridge.
fn regions(with_vb: bool) -> BTreeMap<Region, Vec<u8>> {
    let mut map = BTreeMap::from([
        (Region::P, pattern(1, 8)),
        (Region::S, pattern(2, 32)),
        (Region::M1, pattern(3, 4)),
        (Region::VA, pattern(4, 8)),
        (Region::C, pattern(5, 256)),
    ]);
    if with_vb {
        map.insert(Region::VB, pattern(6, 4));
    }
    map
}

/// A `.neo` file holding `regions` (P is stored word-swapped, as the format says).
fn neo_bytes(ngh: u32, regions: &BTreeMap<Region, Vec<u8>>) -> Vec<u8> {
    let neo = NeoFile {
        ngh,
        year: 1994,
        genre: 0,
        screenshot: 0,
        name: "Synth".to_owned(),
        manufacturer: "Nobody".to_owned(),
        p: regions[&Region::P].clone(),
        s: regions[&Region::S].clone(),
        m1: regions[&Region::M1].clone(),
        va: regions[&Region::VA].clone(),
        vb: regions.get(&Region::VB).cloned(),
        c: regions[&Region::C].clone(),
    };
    neo.encode().unwrap()
}

fn image(
    recipe: &str,
    ram: u32,
    regions: &BTreeMap<Region, Vec<u8>>,
) -> Result<Cartridge, top_content::neogeo::LoadError> {
    let mut image = PreparedImage::new(recipe, ram).unwrap();
    for (region, data) in regions {
        image.set_region(*region, data.clone()).unwrap();
    }
    Cartridge::from_image(image)
}

struct Spec<'a> {
    set: &'a str,
    ngh: &'a str,
    support: &'a str,
    board: &'a str,
    devices: &'a str,
    ram: u32,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            set: "synth",
            ngh: "578",
            support: "runnable",
            board: "standard",
            devices: "",
            ram: 0,
        }
    }
}

fn header(spec: &Spec<'_>) -> String {
    format!(
        "R\tneogeo.{set}.r1\t{set}\t\t\t{support}\t{board}\t{ram}\t{ngh}\t\t\t{dev}\t\tdraft",
        set = spec.set,
        support = spec.support,
        board = spec.board,
        ram = spec.ram,
        ngh = spec.ngh,
        dev = spec.devices,
    )
}

/// A recipe that pins the normalized regions and lists no steps.
fn pinned(spec: &Spec<'_>, regions: &BTreeMap<Region, Vec<u8>>) -> Vec<String> {
    let mut lines = vec![header(spec)];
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

fn catalogue(lines: &[String]) -> Catalogue {
    Catalogue::parse(&lines.join("\n")).unwrap()
}

fn export_error(
    catalogue: &Catalogue,
    cartridge: &Cartridge,
    metadata: &NeoMetadata,
) -> ExportError {
    Exporter::new(catalogue)
        .export(cartridge, metadata)
        .unwrap_err()
}

fn region_fault(error: ExportError) -> (String, &'static str, RegionFault) {
    match error {
        ExportError::Region {
            recipe,
            region,
            fault,
        } => (recipe, region, fault),
        other => panic!("expected a region refusal, got {other:?}"),
    }
}

fn regions_of(cartridge: &Cartridge) -> BTreeMap<Region, Vec<u8>> {
    Region::ALL
        .into_iter()
        .filter_map(|r| cartridge.image().region(r).map(|b| (r, b.to_vec())))
        .collect()
}

// ---------------------------------------------------------------- round trip

#[test]
fn an_identified_neo_exports_and_imports_to_the_same_regions_and_recipe() {
    for with_vb in [false, true] {
        let regions = regions(with_vb);
        let catalogue = catalogue(&pinned(&Spec::default(), &regions));
        let importer = Importer::new(&catalogue);
        let first = importer
            .import_neo(&neo_bytes(0x242, &regions))
            .unwrap()
            .cartridge;
        assert_eq!(first.recipe(), "neogeo.synth.r1");

        let bytes = Exporter::new(&catalogue)
            .export(&first, &NeoMetadata::default())
            .unwrap();
        let parsed = NeoFile::parse(&bytes).unwrap();
        // The NGH is the recipe's (578 is 0x242), and text the caller gave none for is empty.
        assert_eq!(parsed.ngh, 578);
        assert_eq!(
            (parsed.name.as_str(), parsed.year, parsed.genre),
            ("", 0, 0)
        );
        assert_eq!(parsed.vb.is_some(), with_vb);

        let second = importer.import_neo(&bytes).unwrap();
        assert_eq!(second.via, Some(Via::NormalizedHash));
        assert_eq!(second.cartridge.recipe(), first.recipe());
        assert_eq!(regions_of(&second.cartridge), regions);
        assert_eq!(second.cartridge.identity(), first.identity());
    }
}

#[test]
fn an_unidentified_neo_needs_an_ngh_and_round_trips() {
    let regions = regions(false);
    let catalogue = catalogue(&[]);
    let importer = Importer::new(&catalogue);
    let first = importer
        .import_neo(&neo_bytes(0x1234, &regions))
        .unwrap()
        .cartridge;
    assert_eq!(first.recipe(), UNIDENTIFIED_RECIPE);

    let exporter = Exporter::new(&catalogue);
    assert_eq!(
        exporter.export(&first, &NeoMetadata::default()),
        Err(ExportError::MissingNgh {
            recipe: UNIDENTIFIED_RECIPE.to_owned()
        })
    );
    let metadata = NeoMetadata {
        ngh: Some(0x1234),
        name: Some("Given".to_owned()),
        manufacturer: Some("Maker".to_owned()),
        year: Some(1999),
        genre: Some(2),
        screenshot: Some(3),
    };
    let bytes = exporter.export(&first, &metadata).unwrap();
    let parsed = NeoFile::parse(&bytes).unwrap();
    assert_eq!(parsed.ngh, 0x1234);
    assert_eq!(
        (
            parsed.name.as_str(),
            parsed.manufacturer.as_str(),
            parsed.year,
            parsed.genre,
            parsed.screenshot
        ),
        ("Given", "Maker", 1999, 2, 3)
    );
    let second = importer.import_neo(&bytes).unwrap().cartridge;
    assert_eq!(regions_of(&second), regions);
    assert_eq!(second.identity(), first.identity());
}

#[test]
fn a_cartridge_built_from_set_members_exports_what_the_recipe_declares() {
    // P is a word-swapped member and C is two lanes: the export must write the
    // normalized regions, which a `.neo` import reads back unchanged.
    let regions = regions(false);
    let member = |name: &str, data: &[u8]| {
        format!(
            "L\t{}\t{}\t{:08x}\t{name}\t\t",
            hex(&Sha1::digest(data)),
            data.len(),
            crc32fast::hash(data)
        )
    };
    let p_member = {
        let mut p = regions[&Region::P].clone();
        for pair in p.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        p
    };
    let (c1, c2): (Vec<u8>, Vec<u8>) = {
        let c = &regions[&Region::C];
        (
            c.iter().step_by(2).copied().collect(),
            c.iter().skip(1).step_by(2).copied().collect(),
        )
    };
    let lines = vec![
        header(&Spec::default()),
        "G\tP\t8\t".to_owned(),
        format!("{}WordSwap:0:8", member("p1.p1", &p_member)),
        "G\tS\t32\t".to_owned(),
        format!("{}Copy:0:32", member("s1.s1", &regions[&Region::S])),
        "G\tM1\t4\t".to_owned(),
        format!("{}Copy:0:4", member("m1.m1", &regions[&Region::M1])),
        "G\tVA\t8\t".to_owned(),
        format!("{}Copy:0:8", member("v1.v1", &regions[&Region::VA])),
        "G\tC\t256\t".to_owned(),
        format!("{}Lane2:0:128", member("c1.c1", &c1)),
        format!("{}Lane2:1:128", member("c2.c2", &c2)),
    ];
    let catalogue = catalogue(&lines);
    let store = MemoryStore::new()
        .with("p1.p1", &p_member)
        .with("s1.s1", &regions[&Region::S])
        .with("m1.m1", &regions[&Region::M1])
        .with("v1.v1", &regions[&Region::VA])
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);
    let imported = Importer::new(&catalogue)
        .import_set(None, &Collection::new("synth.zip", &store))
        .unwrap();
    let bytes = Exporter::new(&catalogue)
        .export(&imported.cartridge, &NeoMetadata::default())
        .unwrap();
    let back = NeoFile::parse(&bytes).unwrap();
    assert_eq!(back.p, regions[&Region::P]);
    assert_eq!(back.c, regions[&Region::C]);
    // The recipe pins nothing, so the file imports as a plain cartridge here, but
    // its regions are the ones the set produced.
    let again = Importer::new(&catalogue).import_neo(&bytes);
    match again {
        Err(ImportError::NeoNeedsRecipe { ngh: 578 }) => {}
        other => panic!("a recipe with an NGH and no pins must still demand a recipe: {other:?}"),
    }
}

#[test]
fn display_text_comes_from_the_caller_then_from_layer_one() {
    let regions = regions(false);
    let catalogue = catalogue(&pinned(&Spec::default(), &regions));
    let inventory = Inventory::parse(&format!(
        "S\tmame-arcade\t{rev}\tsynth\t\t\tA Synth Game\t1991\tSome Maker\nM\ts.p1\t8\t00000001\t{sha}\tP\t0\t\t\n",
        rev = "7".repeat(40),
        sha = "0".repeat(40)
    ))
    .unwrap();
    let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
    let exporter = Exporter::new(&catalogue).with_inventory(&inventory);

    let parsed = NeoFile::parse(
        &exporter
            .export(&cartridge, &NeoMetadata::default())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        (
            parsed.name.as_str(),
            parsed.manufacturer.as_str(),
            parsed.year
        ),
        ("A Synth Game", "Some Maker", 1991)
    );
    let metadata = NeoMetadata {
        name: Some("Override".to_owned()),
        year: Some(2001),
        ..NeoMetadata::default()
    };
    let parsed = NeoFile::parse(&exporter.export(&cartridge, &metadata).unwrap()).unwrap();
    assert_eq!(
        (
            parsed.name.as_str(),
            parsed.manufacturer.as_str(),
            parsed.year
        ),
        ("Override", "Some Maker", 2001)
    );
    // The NGH of the recipe wins over the caller's.
    let metadata = NeoMetadata {
        ngh: Some(1),
        ..NeoMetadata::default()
    };
    let parsed = NeoFile::parse(&exporter.export(&cartridge, &metadata).unwrap()).unwrap();
    assert_eq!(parsed.ngh, 578);
}

#[test]
fn a_recipe_without_an_ngh_takes_the_callers_or_is_refused() {
    let regions = regions(false);
    let catalogue = catalogue(&pinned(
        &Spec {
            ngh: "",
            ..Spec::default()
        },
        &regions,
    ));
    let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
    let exporter = Exporter::new(&catalogue);
    assert_eq!(
        exporter.export(&cartridge, &NeoMetadata::default()),
        Err(ExportError::MissingNgh {
            recipe: "neogeo.synth.r1".to_owned()
        })
    );
    let metadata = NeoMetadata {
        ngh: Some(77),
        ..NeoMetadata::default()
    };
    let parsed = NeoFile::parse(&exporter.export(&cartridge, &metadata).unwrap()).unwrap();
    assert_eq!(parsed.ngh, 77);
}

#[test]
fn export_is_deterministic() {
    let regions = regions(true);
    let catalogue = catalogue(&pinned(&Spec::default(), &regions));
    let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
    let exporter = Exporter::new(&catalogue);
    let metadata = NeoMetadata::default();
    assert_eq!(
        exporter.export(&cartridge, &metadata).unwrap(),
        exporter.export(&cartridge, &metadata).unwrap()
    );
}

// ------------------------------------------------------------------ refusals

#[test]
fn a_running_device_is_refused_by_name() {
    let regions = regions(false);
    let catalogue = catalogue(&pinned(
        &Spec {
            devices: "sma_rng",
            ..Spec::default()
        },
        &regions,
    ));
    let imported = Importer::new(&catalogue)
        .with_devices(&["sma_rng"])
        .import_neo(&neo_bytes(0x242, &regions))
        .unwrap();
    assert_eq!(imported.cartridge.recipe(), "neogeo.synth.r1");
    assert_eq!(
        export_error(&catalogue, &imported.cartridge, &NeoMetadata::default()),
        ExportError::Unrepresentable {
            recipe: "neogeo.synth.r1".to_owned(),
            needs: Needs::Device("sma_rng".to_owned())
        }
    );
}

#[test]
fn cartridge_ram_is_refused_whether_the_recipe_or_the_image_says_it() {
    let regions = regions(false);
    let with_ram = catalogue(&pinned(
        &Spec {
            ram: 2048,
            ..Spec::default()
        },
        &regions,
    ));
    let imported = Importer::new(&with_ram)
        .import_neo(&neo_bytes(0x242, &regions))
        .unwrap();
    assert_eq!(imported.cartridge.cart_ram_bytes(), 2048);
    assert_eq!(
        export_error(&with_ram, &imported.cartridge, &NeoMetadata::default()),
        ExportError::Unrepresentable {
            recipe: "neogeo.synth.r1".to_owned(),
            needs: Needs::CartridgeRam(2048)
        }
    );
    // An image can carry RAM its recipe does not mention.
    let plain = catalogue(&pinned(&Spec::default(), &regions));
    let cartridge = image("neogeo.synth.r1", 64, &regions).unwrap();
    assert_eq!(
        export_error(&plain, &cartridge, &NeoMetadata::default()),
        ExportError::Unrepresentable {
            recipe: "neogeo.synth.r1".to_owned(),
            needs: Needs::CartridgeRam(64)
        }
    );
    let unidentified = image(UNIDENTIFIED_RECIPE, 64, &regions).unwrap();
    assert!(matches!(
        export_error(&plain, &unidentified, &NeoMetadata::default()),
        ExportError::Unrepresentable {
            needs: Needs::CartridgeRam(64),
            ..
        }
    ));
}

#[test]
fn a_protection_input_region_is_refused() {
    let regions = regions(false);
    let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
    for name in ["M1-crypt", "MCU", "PLD"] {
        let mut lines = pinned(&Spec::default(), &regions);
        let input = pattern(9, 4);
        lines.push(format!("G\t{name}\t4\t"));
        lines.push(format!(
            "L\t{}\t4\t{:08x}\tinput.bin\t\tCopy:0:4",
            hex(&Sha1::digest(&input)),
            crc32fast::hash(&input)
        ));
        let catalogue = catalogue(&lines);
        let error = export_error(&catalogue, &cartridge, &NeoMetadata::default());
        let ExportError::Unrepresentable {
            needs: Needs::ProtectionInput(got),
            ..
        } = error
        else {
            panic!("expected a protection-input refusal for {name}, got {error:?}");
        };
        assert_eq!(got, name);
    }
}

#[test]
fn a_board_profile_a_neo_cannot_name_is_refused() {
    let regions = regions(false);
    let catalogue = catalogue(&pinned(
        &Spec {
            board: "banked",
            ..Spec::default()
        },
        &regions,
    ));
    let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
    assert_eq!(
        export_error(&catalogue, &cartridge, &NeoMetadata::default()),
        ExportError::Unrepresentable {
            recipe: "neogeo.synth.r1".to_owned(),
            needs: Needs::Board("banked".to_owned())
        }
    );
}

#[test]
fn a_recipe_that_is_not_runnable_or_not_known_is_refused() {
    let regions = regions(false);
    for (support, expected) in [
        ("listed-only", Support::ListedOnly),
        ("refused", Support::Refused),
    ] {
        let catalogue = catalogue(&pinned(
            &Spec {
                support,
                ..Spec::default()
            },
            &regions,
        ));
        let cartridge = image("neogeo.synth.r1", 0, &regions).unwrap();
        assert_eq!(
            export_error(&catalogue, &cartridge, &NeoMetadata::default()),
            ExportError::NotRunnable {
                recipe: "neogeo.synth.r1".to_owned(),
                support: expected
            }
        );
    }
    let empty = Catalogue::parse("").unwrap();
    let cartridge = image("neogeo.ghost.r1", 0, &regions).unwrap();
    assert_eq!(
        export_error(&empty, &cartridge, &NeoMetadata::default()),
        ExportError::UnknownRecipe("neogeo.ghost.r1".to_owned())
    );
}

#[test]
fn a_region_the_recipe_does_not_fully_determine_is_refused() {
    let good = regions(false);
    let catalogue_for = |lines: Vec<String>| catalogue(&lines);
    let metadata = NeoMetadata::default();

    // Another length than declared.
    let mut longer = good.clone();
    longer.insert(Region::P, pattern(1, 10));
    let catalogue = catalogue_for(pinned(&Spec::default(), &good));
    let cartridge = image("neogeo.synth.r1", 0, &longer).unwrap();
    assert_eq!(
        region_fault(export_error(&catalogue, &cartridge, &metadata)),
        (
            "neogeo.synth.r1".to_owned(),
            "P",
            RegionFault::Size {
                declared: 8,
                actual: 10
            }
        )
    );

    // Same length, other bytes than the pinned hash.
    let mut other = good.clone();
    other.insert(Region::S, pattern(77, 32));
    let cartridge = image("neogeo.synth.r1", 0, &other).unwrap();
    let (_, name, fault) = region_fault(export_error(&catalogue, &cartridge, &metadata));
    assert_eq!((name, fault), ("S", RegionFault::Pin));

    // The recipe declares V-B and the cartridge has none, and the other way round.
    let with_vb = regions(true);
    let vb_catalogue = catalogue_for(pinned(&Spec::default(), &with_vb));
    let cartridge = image("neogeo.synth.r1", 0, &good).unwrap();
    assert_eq!(
        region_fault(export_error(&vb_catalogue, &cartridge, &metadata)),
        ("neogeo.synth.r1".to_owned(), "VB", RegionFault::Missing)
    );
    let cartridge = image("neogeo.synth.r1", 0, &with_vb).unwrap();
    let (_, name, fault) = region_fault(export_error(&catalogue, &cartridge, &metadata));
    assert_eq!((name, fault), ("VB", RegionFault::Unexpected));

    // A present, empty V-B reads back as shared, so it cannot be written.
    let mut empty_vb = good.clone();
    empty_vb.insert(Region::VB, Vec::new());
    let cartridge = image(UNIDENTIFIED_RECIPE, 0, &empty_vb).unwrap();
    assert_eq!(
        region_fault(export_error(&catalogue, &cartridge, &metadata)),
        (UNIDENTIFIED_RECIPE.to_owned(), "VB", RegionFault::EmptyVb)
    );
}

#[test]
fn an_unfilled_tail_cannot_be_stored() {
    let good = regions(false);
    let member = pattern(8, 4);
    let mut lines = vec![header(&Spec::default())];
    for (region, data) in &good {
        if *region == Region::P {
            // The member fills the first half of an 8-byte P.
            lines.push("G\tP\t8\t".to_owned());
            lines.push(format!(
                "L\t{}\t4\t{:08x}\tp.p\t\tCopy:0:4",
                hex(&Sha1::digest(&member)),
                crc32fast::hash(&member)
            ));
        } else {
            lines.push(format!(
                "G\t{}\t{}\t{}",
                region.name(),
                data.len(),
                sha256_hex(data)
            ));
        }
    }
    let catalogue = catalogue(&lines);
    let cartridge = image("neogeo.synth.r1", 0, &good).unwrap();
    assert_eq!(
        region_fault(export_error(
            &catalogue,
            &cartridge,
            &NeoMetadata::default()
        )),
        (
            "neogeo.synth.r1".to_owned(),
            "P",
            RegionFault::UnfilledTail {
                declared: 8,
                filled: 4
            }
        )
    );
}

#[test]
fn refusals_say_what_is_missing_in_words() {
    let message = ExportError::Unrepresentable {
        recipe: "neogeo.synth.r1".to_owned(),
        needs: Needs::Device("sma_rng".to_owned()),
    }
    .to_string();
    assert!(message.contains("neogeo.synth.r1"), "{message}");
    assert!(message.contains("running device sma_rng"), "{message}");
    assert!(message.contains("cannot represent"), "{message}");
    let message = ExportError::Neo(NeoError::EmptyVb).to_string();
    assert!(message.contains("empty V-B"), "{message}");
}
