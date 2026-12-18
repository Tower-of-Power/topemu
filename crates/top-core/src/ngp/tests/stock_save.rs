// SPDX-License-Identifier: MPL-2.0
//! `CART1b`. A real game's flash save through the stock BIOS. Media-gated: the
//! checks need the two stock World BIOS images and one cartridge per model,
//! none of which is in the repository. Without `NGP_BIOS_DIR` and
//! `NGP_CART_DIR` the tests print a skip line and pass.
//!
//! `NGP_BIOS_DIR` holds `ngp.bin` and `ngpc.bin` (the images that
//! `stock_video` names by SHA-1). `NGP_CART_DIR` holds `mono.bin` and
//! `color.bin`, the two cartridges named by SHA-1 in [`GAMES`]. Each is checked
//! against its pinned hash before anything runs. Only hashes are printed.
//!
//! The script is the stock virgin boot (Power held from field 90 to 119, one A
//! press every 60 fields from field 330 through the language and clock
//! prompts and the logo, the last at field 1650), then one A press every 20
//! fields from field 1710 once the game runs. Both games find no save in a pristine cartridge and write
//! one the first time they start (Flash §§3-6 and the BIOS call table of the
//! system header). Each test then checks, with the pristine cartridge as the
//! base:
//!
//! 1. the BIOS entry points `VECT_FLASHWRITE` and `VECT_FLASHERS` were
//!    entered (instruction fetches at the call-table targets, which a direct
//!    jump would also count), and every flash mutation after field 1500 was
//!    issued by an instruction inside the 64 KiB BIOS image. Only effects
//!    that reach the array are watched, through the canonical chip-select
//!    windows, which the test checks still hold at field 1500 and at the end:
//!    the save goes through the stock routines and never by a successful
//!    direct command stream from the game;
//! 2. the live arrays differ from the normalized base in exactly the blocks
//!    the D9 diff names, byte for byte, and no durable diff existed at field
//!    1500, before the game started (bus traffic before it is not watched);
//! 3. the diff is non-empty, bound to the resolved chip geometry (a save of
//!    another geometry is refused), and its body decodes back to itself;
//! 4. a positional snapshot and a File round trip restore the arrays, the
//!    diff and the machine hash, and both continue identically;
//! 5. a machine booted from the diff and run through the same script reaches
//!    the same arrays and the same diff without programming anything again,
//!    so the game accepted the save it had written. The Color game's second
//!    boot still erases the blank top block once (see U-1355).
//!
//! The pinned digests prove stability of this emulator against these media,
//! not correctness against hardware. U-1355 records what is still open.
use super::*;
use crate::ngp::debugger::{InstructionByte, TraceObserver};
use top_cart::ngp::{Chip, Density, Evidence, FlashSave, FlashSaveError, SaveIdentity, Timing};

/// `VECT_FLASHWRITE`, `VECT_FLASHALLERS` and `VECT_FLASHERS` in the BIOS
/// call table at `$FFFE00 + 4 * id`.
const FLASH_VECTORS: [usize; 3] = [6, 7, 8];
/// The game starts after the logo. Observation starts a little before it.
const TRACE_FROM: u64 = 1500;
/// From here on the script presses A every 20 fields instead of every 60.
const MASH_FROM: u64 = 1700;

/// What the run of one game must reproduce.
struct Pins {
    /// `(chip, block, length)` of every diff record.
    records: &'static [(u8, u16, usize)],
    /// SHA-256 of the D9 body (`FlashSave::to_body`).
    body: &'static str,
    /// Entries to FLASHWRITE, FLASHALLERS and FLASHERS after `TRACE_FROM`.
    entries: [u64; 3],
    /// Flash writes after `TRACE_FROM`.
    writes: usize,
    /// The same entries on the boot that starts from the diff.
    resume: [u64; 3],
    /// The machine hash at the final cut.
    state: u64,
}

struct Game {
    model: Model,
    bios: &'static str,
    cart: &'static str,
    /// SHA-1 of the cartridge image, the only name the game has here.
    sha1: &'static str,
    fields: u64,
    pins: Pins,
}

const GAMES: [Game; 2] = [
    Game {
        model: Model::Ngp,
        bios: "ngp.bin",
        cart: "mono.bin",
        sha1: "30e8a0264922a050d3d674df4043c7d67ebde62b",
        fields: 1800,
        pins: Pins {
            records: &[(0, 16, 0x2000)],
            body: "c4dca7fc51abd3bdb3e008deb96169a6261e4541c1b291ca4611b6a3f9a4e067",
            entries: [1, 0, 2],
            writes: 1072,
            resume: [0, 0, 0],
            state: 0x1a92_c527_40cd_7071,
        },
    },
    Game {
        model: Model::Ngpc,
        bios: "ngpc.bin",
        cart: "color.bin",
        sha1: "0d137a2cac0a03ab55dfeb4dbaf3929477cfb5d0",
        fields: 1920,
        pins: Pins {
            records: &[(0, 16, 0x2000)],
            body: "be1375cbd6c93cbd3de425b550d459872d2d78933ad93bf127b39987a8de514f",
            entries: [1, 0, 3],
            writes: 2507,
            resume: [0, 0, 1],
            state: 0xd8a1_838d_4626_9a69,
        },
    },
];

/// Flash mutations and BIOS entries seen from the instruction stream.
#[derive(Default)]
struct Watch {
    pc: u32,
    targets: [u32; 3],
    entries: [u64; 3],
    /// `(pc of the writing instruction, address, value)`.
    writes: Vec<(u32, u32, u32)>,
}

impl Observer for Watch {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    fn apply(&mut self, _: u16, event: &Apply) {
        let a = event.addr;
        let flash = (0x20_0000..0x40_0000).contains(&a) || (0x80_0000..0xa0_0000).contains(&a);
        if event.class == Class::Change && flash {
            self.writes.push((self.pc, a, event.written));
        }
    }
    fn reserve(&mut self, _: u16, _: &Reservation) {}
    fn event(&mut self, _: u8, _: &Event) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for Watch {
    type Mark = (usize, [u64; 3]);
    fn mark(&mut self) -> Self::Mark {
        (self.writes.len(), self.entries)
    }
    fn rewind(&mut self, m: &Self::Mark) {
        self.writes.truncate(m.0);
        self.entries = m.1;
    }
}

impl TraceObserver for Watch {
    fn instruction_byte(&mut self, byte: InstructionByte<'_>) {
        if byte.offset == 0 {
            self.pc = byte.pc;
            for (entries, target) in self.entries.iter_mut().zip(self.targets) {
                *entries += u64::from(byte.pc == target);
            }
        }
    }
}

fn cart(image: &[u8]) -> Cartridge {
    Cartridge {
        image: image.into(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

/// The BIOS entry of each flash call: the low 24 bits of its table slot.
fn flash_targets(bios: &[u8]) -> [u32; 3] {
    FLASH_VECTORS.map(|id| {
        let at = 0xfe00 + 4 * id;
        u32::from_le_bytes([bios[at], bios[at + 1], bios[at + 2], 0])
    })
}

fn boot(game: &Game, bios: &[u8], image: &[u8], saved: Option<&FlashSave>) -> System<Ngp> {
    let start = Start {
        rtc: Inputs::fixed(rtc::FIXED),
        profile: None,
    };
    let mut s = System::ngp_boot_saved(
        game.model,
        bios.into(),
        Some(cart(image)),
        &start,
        saved,
        NonZeroU64::MIN,
    )
    .unwrap();
    s.submit_ngp(Time::ngp(90 * Grid::FIELD), Input::Power(true))
        .unwrap();
    s.submit_ngp(Time::ngp(120 * Grid::FIELD), Input::Power(false))
        .unwrap();
    s
}

/// Submit the A presses that start before field `to`.
fn presses(s: &mut System<Ngp>, next: &mut u64, to: u64) {
    while *next < to {
        let at = *next;
        s.submit_ngp(Time::ngp(at * Grid::FIELD), Input::Pad(0x10))
            .unwrap();
        s.submit_ngp(Time::ngp((at + 6) * Grid::FIELD), Input::Pad(0))
            .unwrap();
        *next += if at >= MASH_FROM { 20 } else { 60 };
    }
}

/// Play the script to `game.fields` in 60-field cuts, untraced up to
/// `TRACE_FROM` and watched after it. `before` runs on the cut at
/// `TRACE_FROM`.
fn play(game: &Game, s: &mut System<Ngp>, bios: &[u8], before: impl FnOnce(&System<Ngp>)) -> Watch {
    let mut watch = Watch {
        targets: flash_targets(bios),
        ..Watch::default()
    };
    let mut next = 330;
    let mut before = Some(before);
    for field in (60..=game.fields).step_by(60) {
        presses(s, &mut next, field);
        let target = Time::ngp(field * Grid::FIELD);
        if field <= TRACE_FROM {
            run(s, target.edge);
            if field == TRACE_FROM {
                assert_canonical_selects(s);
                before.take().unwrap()(s);
            }
        } else {
            assert_eq!(
                s.run_ngp_traced(&mut watch, target, &mut s.slot()),
                RunOutcome::Reached(target)
            );
        }
    }
    assert_canonical_selects(s);
    watch
}

fn sha256_hex(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write;
    let mut out = alloc::string::String::new();
    for byte in Sha256::digest(bytes) {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

/// The usual BIOS-programmed chip-select mapping the watched windows assume.
fn assert_canonical_selects(s: &System<Ngp>) {
    let cs = s.machine.sys.board.selects;
    assert_eq!(
        (cs.select(0x20_0000), cs.select(0x80_0000)),
        (0, 1),
        "the flash windows watched by the test are the live ones"
    );
}

fn arrays(s: &System<Ngp>) -> [Option<Vec<u8>>; 2] {
    [0, 1].map(|select| {
        s.machine.sys.memory.flash[select]
            .as_ref()
            .map(|m| m.bytes().to_vec())
    })
}

#[allow(clippy::too_many_lines)] // One game, one story: script, array, diff, restore, resume.
fn stock_flash_save(game: &Game) {
    let (Some(bios_dir), Some(cart_dir)) = (
        std::env::var_os("NGP_BIOS_DIR"),
        std::env::var_os("NGP_CART_DIR"),
    ) else {
        std::println!(
            "SKIPPED stock_flash_save {:?}: NGP_BIOS_DIR or NGP_CART_DIR is not set, private media checks were not run",
            game.model
        );
        return;
    };
    let bios = std::fs::read(std::path::Path::new(&bios_dir).join(game.bios)).unwrap();
    let image = std::fs::read(std::path::Path::new(&cart_dir).join(game.cart)).unwrap();
    assert_eq!(bios.len(), BIOS_LEN);
    assert_eq!(
        alloc::format!("{:x}", sha1::Sha1::digest(&image)),
        game.sha1
    );
    let (profile, identity) = cart(&image).save_identity().unwrap();
    let base = normalize(&profile, &image);

    // The script, with the pristine check taken just before the game runs.
    let mut s = boot(game, &bios, &image, None);
    let watch = play(game, &mut s, &bios, |s| {
        let pristine = s.ngp_flash_save().unwrap();
        assert!(
            pristine.records.is_empty(),
            "the BIOS leaves the flash alone"
        );
    });

    // 1. Through the stock BIOS routines, and only through them.
    let outside: Vec<_> = watch.writes.iter().filter(|w| w.0 < 0xff_0000).collect();
    assert!(
        outside.is_empty(),
        "the game wrote the flash itself: {outside:x?}"
    );
    assert!(watch.entries[0] > 0, "FLASHWRITE was entered");
    assert!(watch.entries[2] > 0, "FLASHERS was entered");
    assert!(!watch.writes.is_empty());

    // 2. The arrays hold the change the diff names.
    let save = s.ngp_flash_save().unwrap();
    assert!(!save.records.is_empty(), "the game saved");
    let live = arrays(&s);
    let mut changed = 0;
    for record in &save.records {
        let select = usize::from(record.chip);
        let density = profile.chip(select).unwrap().density;
        let (start, len) = density
            .block(u8::try_from(record.block).expect("block fits the density"))
            .unwrap();
        let (start, len) = (start as usize, len as usize);
        assert_eq!(record.data.len(), len, "the physical block length");
        let now = &live[select].as_ref().unwrap()[start..start + len];
        let was = &base[select].as_ref().unwrap()[start..start + len];
        assert_eq!(now, record.data.as_slice(), "the diff is the array");
        assert_ne!(now, was, "the block changed");
        changed += now.iter().zip(was).filter(|(a, b)| a != b).count();
    }
    assert!(changed > 0);
    for select in 0..2 {
        let Some(array) = &live[select] else { continue };
        let base = base[select].as_ref().unwrap();
        let named = |at: usize| {
            save.spans(&profile).any(|(chip, start, data)| {
                chip == select && (start..start + data.len()).contains(&at)
            })
        };
        let strays = (0..array.len()).filter(|&at| array[at] != base[at] && !named(at));
        assert_eq!(strays.count(), 0, "no change outside the diff");
    }

    // 3. Bound to the resolved geometry.
    assert_eq!(save.identity, identity);
    let body = save.to_body();
    assert_eq!(
        FlashSave::from_body(&body, &identity, &profile).as_ref(),
        Ok(&save)
    );
    let wider = Cartridge {
        evidence: Evidence::Explicit([Some(Chip::toshiba(Density::Mbit16)), None]),
        ..cart(&image)
    };
    let (_, other) = wider.save_identity().unwrap();
    assert_ne!(other.geometry, identity.geometry);
    // Only the geometry digest differs from the true identity.
    let swapped = SaveIdentity {
        geometry: other.geometry,
        ..identity
    };
    assert_eq!(
        FlashSave::from_body(&body, &swapped, &profile),
        Err(FlashSaveError::Identity)
    );
    let capture = s.ngp_capture(7);
    let member = capture.cart.unwrap();
    assert_eq!(
        (member.key, member.body),
        (flash_key(&identity), body.clone())
    );

    // 4. Restore: positional snapshot and File, then both continue.
    let mut positional = boot(game, &bios, &image, None);
    positional
        .load_ngp_positional(&snapshot(&s), &mut positional.state_scratch())
        .unwrap();
    let mut file = boot(game, &bios, &image, None);
    let mut scratch = s.state_scratch();
    let (len, _) = s.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let used = s.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(used);
    let mut scratch = file.state_scratch();
    let (_, chunks) = file.ngp_file_requirements(&mut scratch).unwrap();
    file.load_ngp_file(&bytes, &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    let state = hash(&mut s);
    for restored in [&mut positional, &mut file] {
        assert_eq!(arrays(restored), live);
        assert_eq!(restored.ngp_flash_save().as_ref(), Some(&save));
        assert_eq!(hash(restored), state);
    }
    let later = (game.fields + 60) * Grid::FIELD;
    run(&mut s, later);
    for restored in [&mut positional, &mut file] {
        run(restored, later);
        assert_eq!(hash(restored), hash(&mut s));
        assert_eq!(
            restored.ngp_flash_save().as_ref(),
            s.ngp_flash_save().as_ref()
        );
    }

    // 5. The game accepts its own save: nothing is erased or programmed again.
    let mut resumed = boot(game, &bios, &image, Some(&save));
    assert_eq!(arrays(&resumed), live);
    assert_ne!(resumed.ngp_flash_record(), [0; 32]);
    let again = play(game, &mut resumed, &bios, |s| {
        assert_eq!(s.ngp_flash_save().as_ref(), Some(&save));
    });
    assert_eq!(
        (again.entries[0], again.entries[1]),
        (0, 0),
        "the second boot found the save and programmed nothing"
    );
    assert_eq!(arrays(&resumed), live);
    assert_eq!(resumed.ngp_flash_save().as_ref(), Some(&save));

    // The pins.
    let records: Vec<_> = save
        .records
        .iter()
        .map(|r| (r.chip, r.block, r.data.len()))
        .collect();
    let body_hash = sha256_hex(&body);
    std::println!(
        "{:?} {} records {records:?} body {body_hash} entries {:?} resume {:?} writes {} state {state:016x}",
        game.model,
        game.sha1,
        watch.entries,
        again.entries,
        watch.writes.len(),
    );
    assert_eq!(records, game.pins.records, "{:?}", game.model);
    assert_eq!(body_hash, game.pins.body, "{:?}", game.model);
    assert_eq!(watch.entries, game.pins.entries, "{:?}", game.model);
    assert_eq!(again.entries, game.pins.resume, "{:?}", game.model);
    assert_eq!(watch.writes.len(), game.pins.writes, "{:?}", game.model);
    assert_eq!(state, game.pins.state, "{:?}", game.model);
}

#[test]
fn stock_flash_save_mono() {
    stock_flash_save(&GAMES[0]);
}

#[test]
fn stock_flash_save_color() {
    stock_flash_save(&GAMES[1]);
}
