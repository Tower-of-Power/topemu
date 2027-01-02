// SPDX-License-Identifier: MPL-2.0
//! A movie of any family, opened from the movie itself and the user's files
//! (ADR-0042 §2.4).
//!
//! Each family rebuilds its machine from a manifest with its own `from_movie`.
//! This module is the one place that knows which family that is and what it is
//! called with, so a host opens every movie the same way.
//!
//! # Adding a family
//!
//! One line in [`FAMILIES`]: the core key that the family writes in
//! `ReplayLaw::core`, and the function below the table that turns [`Files`]
//! into its session. That function asks for the images by the roles of the
//! manifest and hands the session to [`Files::machine`].
//!
//! # Contract
//!
//! 1. **Media** are the user's files, one per medium in the order of the
//!    manifest, console by console. A medium that is there twice is one file,
//!    and so are the sides of one `LaserDisc` and the regions of the cartridge
//!    in one Neo Geo slot. Some media are no file of their own
//!    ([`Family::without_file`]) and are not asked for. An arcade set can be a
//!    folder, and its disc is looked for beside it, as at a normal start.
//! 2. **Firmware** is looked up by its digest in the user's firmware folder. A
//!    file that stores the image in another form is converted first. A missing
//!    image is no error yet: a family that has a free replacement built in
//!    starts without it.
//! 3. The powered machine is compared with the row of the movie before it runs.
//!    Every refusal also names each file whose digest is not the movie's, with
//!    both digests, and each firmware image that was not found.
//! 4. No save file of the user is written. One is read: the game that a CPS-3
//!    installed from its disc, which a movie has by digest alone. It comes from
//!    [`ReplayFiles::saves`].
//! 5. **Cards** of an e-Reader follow the media, for a movie that swipes any.
//!    The movie has only their digests. One file can hold several strips, so
//!    fewer files than strips are enough, and their order does not matter. A
//!    refusal names every strip that is in none of the files, with the field of
//!    its first swipe.

mod cards;
mod report;

use std::{
    cell::RefCell,
    error::Error,
    fmt::{self, Write as _},
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest as _, Sha256};
use top_content::{
    ImportOptions, Source, StreamOptions,
    firmware::{identity::local_first, images, snes::chips},
    mmi::{MmiError, MmiSet},
};
use top_core::{CdMedia, pippin::DiscSet};
use top_workbench::{Console, DigestScheme, Manifest, Medium, MovieStart, SeatManifest};

pub use report::{Report, inspect};

use super::{
    a2600, a5200, a7800, channelf, gb, gba, jag, ld, lynx, mcd, md, neogeo, nes, ngp, odyssey, pce,
    pcfx, sms, snes, x32,
};
use crate::{
    FrameReceiver, MonotonicClock, Runtime, RuntimeOptions, RuntimeSession,
    family::arcade,
    movie::{self, BenchMovie, Mismatch, MovieRefusal},
};

/// Every family whose movies can be opened.
const FAMILIES: &[Family] = &[
    Family::new("md", md),
    Family::new("a2600", a2600),
    Family::new("a5200", a5200),
    Family::new("a7800", a7800).without_file(&[a7800::BUPCHIP]),
    Family::new("arcade", arcade)
        .without_file(&[arcade::DISC, arcade::CPS3_FLASH])
        .from_folder(),
    Family::new("channelf", channelf),
    Family::new("gb", gb),
    Family::new("gb-link", gb_pair),
    Family::new("gb-dmg07", gb_quad),
    Family::new("gba", gba).with_cards(),
    Family::new("gba-link", gba_link),
    Family::new("jag", jaguar),
    Family::new("lynx", lynx),
    Family::new("lynx-link", lynx_link),
    Family::new("mcd", mega_cd),
    Family::new("32xcd", x32_cd),
    Family::new("mld", mega_ld).in_one_file(mcd::LD_SIDE),
    Family::new("neogeo", neogeo).in_one_file_per_slot(),
    Family::new("nes", nes),
    Family::new("ngp", ngp),
    Family::new("odyssey", odyssey).without_file(&[odyssey::CARD]),
    Family::new("pce", pce).in_one_file(pce::LD_SIDE),
    Family::new("pcfx", pc_fx),
    Family::new("pippin", pippin),
    Family::new("sms", sms),
    Family::new("snes", snes),
    Family::new("32x", x32),
];

fn md(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, md::CARTRIDGE)?;
    let fitted_cartridge = files.image(0, md::FITTED_CARTRIDGE)?;
    let card = files.image(0, md::CARD)?;
    let tmss = files.firmware(0, md::TMSS);
    let svp = files.firmware(0, md::SVP);
    let media = md::MdMedia {
        cartridge: &cartridge,
        fitted_cartridge: &fitted_cartridge,
        card: &card,
        tmss: &tmss,
        svp: &svp,
    };
    let user = top_session::MdSettings::default();
    files.machine(md::from_movie(files.movie, media, &user)?)
}

fn arcade(files: &Files<'_>) -> Opened {
    let set = files.media(0, arcade::SET).next();
    let (Some(set), Some(path)) = (set, files.path(0, arcade::SET)) else {
        return Err(Mismatch::Medium(arcade::SET.into()).into());
    };
    let name = files.console(0).map_or("", |row| row.name.as_str());
    let start = arcade::movie_start(path, files.given.firmware, name)?;
    files.check(set, start.chips_digest(), path);
    files.compare(&mut start.rebuild(files.movie, files.given.saves)?)?;
    // The cores of some boards stay on one thread, so the one of the runtime
    // builds the board again.
    let (movie, saves) = (files.movie.clone(), files.given.saves.map(Path::to_owned));
    Ok(ReplayMachine(Box::new(move |options| {
        Runtime::spawn_with(MonotonicClock::default(), None, options, move |_| {
            start.rebuild(&movie, saves.as_deref())
        })
    })))
}

fn a2600(files: &Files<'_>) -> Opened {
    use top_core::a2600::{Config, TapeMedia};

    let bios = files.firmware(0, a2600::BIOS);
    let cartridge = files.image(0, a2600::CARTRIDGE)?;
    let tape = files.image(0, a2600::TAPE)?;
    let tape = if tape.starts_with(b"RIFF") {
        TapeMedia::Wav(tape.into())
    } else {
        TapeMedia::A26(tape.into())
    };
    let media = if files.has(0, a2600::TAPE) {
        a2600::A2600Media::Supercharger {
            tape: &tape,
            bios: &bios,
        }
    } else {
        a2600::A2600Media::Cartridge(&cartridge)
    };
    let user = top_session::A2600Settings::new(Config::default());
    files.machine(a2600::from_movie(files.movie, media, &user)?)
}

fn a5200(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, a5200::CARTRIDGE)?;
    let firmware = files.firmware(0, a5200::BIOS);
    let media = a5200::A5200Media {
        cartridge: &cartridge,
        firmware: some(&firmware),
    };
    files.machine(a5200::from_movie(files.movie, media)?)
}

fn a7800(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, a7800::CARTRIDGE)?;
    let bios = files.firmware(0, a7800::BIOS);
    let hsc_rom = files.firmware(0, a7800::HSC_ROM);
    let path = files.path(0, a7800::CARTRIDGE);
    let music = a7800::manifest_music(files.row, &cartridge, path)?;
    let media = a7800::A7800Media {
        cartridge: &cartridge,
        bios: &bios,
        hsc_rom: some(&hsc_rom),
        bupchip: music.as_ref(),
    };
    files.machine(a7800::from_movie(files.movie, media)?)
}

fn channelf(files: &Files<'_>) -> Opened {
    use top_content::firmware::channelf::SLOTS;
    use top_core::channelf::{Firmware, load_cartridge};

    let [first, second] = SLOTS.map(|slot| files.firmware(0, slot.key()));
    let firmware = Firmware::new(some(&first), some(&second))
        .map_err(|error| format!("the Channel F firmware is not complete: {error:?}"))?;
    let none = Path::new("");
    let (model, firmware, _) = channelf::from_movie(files.movie, &firmware, none, none)?;
    let cartridge = files.image(0, "cartridge")?;
    let cartridge = some(&cartridge).map(load_cartridge).transpose()?;
    let boot = top_session::channelf::ChannelFBoot {
        model,
        firmware,
        cartridge,
    };
    let session = top_session::ChannelFSession::boot(boot, NonZeroU64::MIN)
        .map_err(|error| format!("the Channel F does not start: {error:?}"))?;
    files.machine(session)
}

fn gb(files: &Files<'_>) -> Opened {
    let [console] = &files.gb()?[..] else {
        return Err(MovieRefusal::Mismatch(movie::Mismatch::Consoles).into());
    };
    files.machine(gb::from_movie(files.movie, console.media())?)
}

fn gb_pair(files: &Files<'_>) -> Opened {
    let [first, second] = &files.gb()?[..] else {
        return Err(MovieRefusal::Mismatch(movie::Mismatch::Consoles).into());
    };
    let media = [first.media(), second.media()];
    let pair = gb::link::from_pair_movie(files.movie, media)?;
    files.machine(crate::session::linked_gb(pair))
}

fn gb_quad(files: &Files<'_>) -> Opened {
    let consoles = files.gb()?;
    let media: Vec<_> = consoles.iter().map(GbFiles::media).collect();
    let quad = gb::link::from_quad_movie(files.movie, &media)?;
    files.machine(crate::gb_quad::LinkedGbQuad::without_saves(quad))
}

/// A Game Boy Advance with a Game Pak or a multiboot program. The open BIOS is
/// part of this program, so only a movie of the stock one needs a file.
fn gba(files: &Files<'_>) -> Opened {
    use gba::replay;

    let role = if files.has(0, replay::MULTIBOOT) {
        replay::MULTIBOOT
    } else {
        replay::CARTRIDGE
    };
    let mut desktop = replay::from_movie(files.movie, gba_media(files, 0, role)?)?;
    let given = files.given.media.get(file_count(&files.media)..);
    for card in cards::find(cards::strips(files.movie), given.unwrap_or_default())? {
        desktop
            .attach_gba_card(&card)
            .map_err(|_| "the movie swipes a card on a board without an e-Reader")?;
    }
    files.machine(desktop)
}

fn gba_media(files: &Files<'_>, console: usize, role: &str) -> io::Result<gba::replay::GbaMedia> {
    let stock = files.console(console).is_some_and(gba::replay::needs_bios);
    let bios = stock.then(|| files.firmware(console, gba::replay::BIOS));
    Ok(gba::replay::GbaMedia {
        image: files.image(console, role)?,
        bios: bios.filter(|image| !image.is_empty()),
    })
}

/// A console without a Game Pak needs no file.
fn gba_link(files: &Files<'_>) -> Opened {
    use gba::replay::{CARTRIDGE, link};

    let media = (0..files.row.consoles.len())
        .map(|console| gba_media(files, console, CARTRIDGE))
        .collect::<io::Result<_>>()?;
    files.machine(link::from_link_movie(files.movie, media)?)
}

/// A Jaguar with a cartridge. The boot ROM of `TopEmu` is part of this program,
/// and the wave ROM is always a file. Both are looked up first, so that a
/// refusal names each missing one.
fn jaguar(files: &Files<'_>) -> Opened {
    use jag::replay;

    let row = files.console(0);
    let row = row.ok_or(replay::ReplayLaunchError::Unsupported)?;
    let recorded = replay::RecordedFirmware::of(row);
    let recorded = recorded.ok_or(replay::ReplayLaunchError::Unsupported)?;
    let boot_rom = if recorded.needs_boot_rom() {
        files.firmware(0, replay::BOOT_ROM)
    } else {
        Vec::new()
    };
    let wave_rom = files.firmware(0, replay::WAVE_ROM);
    let cartridge = replay::cartridge(row, &files.image(0, replay::CARTRIDGE)?)?;
    let firmware = recorded.resolve(some(&boot_rom), some(&wave_rom))?;
    let host = jag::JagLaunch::bare(firmware, cartridge);
    files.machine(replay::from_movie(files.movie, host)?)
}

fn lynx(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, lynx::CARTRIDGE)?;
    let boot = files.firmware(0, lynx::BOOT);
    let media = lynx::LynxMedia {
        cartridge: &cartridge,
        boot: some(&boot),
    };
    files.machine(lynx::from_movie(files.movie, media, None)?)
}

fn lynx_link(files: &Files<'_>) -> Opened {
    let consoles = (0..files.row.consoles.len())
        .map(|console| {
            let cartridge = files.image(console, lynx::CARTRIDGE)?;
            Ok((cartridge, files.firmware(console, lynx::BOOT)))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let media: Vec<_> = consoles
        .iter()
        .map(|(cartridge, boot)| lynx::LynxMedia {
            cartridge,
            boot: some(boot),
        })
        .collect();
    let link = lynx::from_link_movie(files.movie, &media)?;
    files.machine(crate::session::linked_lynx(link))
}

/// An AES or an MVS. Each slot with a cartridge has one file.
fn neogeo(files: &Files<'_>) -> Opened {
    use top_content::firmware::neogeo::{Role, core_image};

    let row = files.console(0).and_then(neogeo::board);
    let (board, slots) = row.ok_or(neogeo::ReplayLaunchError::Unsupported)?;
    // The movie has the images as the board reads them. A file stores the words
    // of the BIOS low byte first, and more of the L0 than the board uses. All
    // four are looked up first, so that a refusal names each missing one.
    let [bios, sm1, sfix, l0] = std::array::from_fn(|index| {
        let (role, name) = (Role::ALL[index], neogeo::FIRMWARE[index]);
        let stored = |_: &Medium, size| {
            let mut lengths = role.stored_lengths().iter();
            lengths.any(|&length| length as u64 == size)
        };
        files.firmware_from(0, name, stored, |medium, file| {
            let image = core_image(role, file)?;
            (sha256(&image) == medium.digest).then(|| image.into())
        })
    });
    let cartridges = (0..slots)
        .map(|slot| neogeo_cartridge(files, slot))
        .collect::<io::Result<Vec<_>>>()?;
    let [sm1, sfix] = [sm1, sfix].map(|image| some(&image).map(Into::into));
    let firmware = top_session::NeoGeoFirmware::new(board, bios.into(), sm1, sfix, l0.into())
        .map_err(|error| format!("the Neo Geo firmware is not complete: {error:?}"))?;
    let media = neogeo::NeoGeoMedia {
        firmware,
        cartridges,
    };
    files.machine(neogeo::from_movie(files.movie, media)?)
}

/// The cartridge in a slot, counted from 0. `None` when the slot is empty.
fn neogeo_cartridge(files: &Files<'_>, slot: usize) -> io::Result<Option<neogeo::Cartridge>> {
    use top_content::neogeo::{import_path, recipe};

    let role = |region| neogeo::region_role(slot, region);
    let Some(path) = files.path(0, &role(neogeo::REGIONS[0])) else {
        return Ok(None);
    };
    let imported = import_path(path, files.given.firmware).map_err(|error| at(path, &error))?;
    let cartridge = imported.cartridge.to_core_cartridge(recipe::builtin().ok());
    for (region, image) in neogeo::REGIONS.into_iter().zip(neogeo::regions(&cartridge)) {
        let medium = files.media(0, &role(region)).next();
        if let (Some(medium), Some(image)) = (medium, image) {
            files.check(medium, sha256(image), path);
        }
    }
    Ok(Some(cartridge))
}

fn odyssey(files: &Files<'_>) -> Opened {
    files.machine(odyssey::from_movie(files.movie)?)
}

/// A `HuCard`, a CD-ROM² system or the NEC PAC of a `LaserActive`.
fn pce(files: &Files<'_>) -> Opened {
    let hucard = match files.media(0, pce::HUCARD).next() {
        None => Vec::new(),
        Some(medium) => hucard(&files.image(0, pce::HUCARD)?, medium)?,
    };
    let firmware = files.firmware(0, pce::FIRMWARE);
    if let Some(mmi) = files.laser_disc(0)? {
        let media = pce::PceLdMedia {
            firmware: &firmware,
            mmi,
            hucard: some(&hucard),
        };
        files.machine(pce::from_ld_movie(files.movie, &media)?)
    } else if files.boots_with(0, pce::CD_UNIT) {
        let discs = files.discs(0, pce::DISC)?;
        let media = pce::PceCdMedia {
            firmware: &firmware,
            discs: &discs,
        };
        files.machine(pce::from_cd_movie(files.movie, media)?)
    } else {
        files.machine(pce::from_movie(
            files.movie,
            pce::PceMedia { rom: &hucard },
        )?)
    }
}

/// The card as the console takes it: in the order of the processor, without a
/// copier header. The player can choose the order of the file, so the one that
/// gives the movie's card counts. Without one it is the order of a plain start.
fn hucard(file: &[u8], medium: &Medium) -> Result<Vec<u8>, top_content::pce::HuCardError> {
    use top_content::pce::{Encoding, Options, prepare_hucard};

    let read = |encoding| {
        let options = Options {
            encoding,
            ..Options::default()
        };
        prepare_hucard(file, options, &[]).map(|card| card.rom)
    };
    [Encoding::CpuOrder, Encoding::BitReversed]
        .into_iter()
        .filter_map(|encoding| read(Some(encoding)).ok())
        .find(|rom| sha256(rom) == medium.digest)
        .map_or_else(|| read(None), Ok)
}

/// A PC-FX or a PC-FXGA, with its discs or with the files of a direct upload.
fn pc_fx(files: &Files<'_>) -> Opened {
    use top_content::{firmware::pcfx::resolve_for_board, pcfx::HuExeProgram};

    let start = files.console(0).and_then(pcfx::RecordedStart::of);
    let start = start.ok_or(pcfx::ReplayLaunchError::Unsupported)?;
    // It is looked up first, so that a refusal of a disc names it too.
    let bios = files.firmware(0, pcfx::BIOS);
    let program = if files.has(0, pcfx::PROGRAM) {
        let images = files.uploads(0, pcfx::PROGRAM)?;
        Some(HuExeProgram::parse(images).map_err(io::Error::other)?)
    } else {
        None
    };
    let discs = files.discs(0, pcfx::DISC)?;
    let bios = (!bios.is_empty()).then(|| bios.into_boxed_slice());
    let bios = bios.ok_or(movie::Mismatch::Firmware(pcfx::BIOS.into()))?;
    let bios = resolve_for_board(start.board, bios).map_err(|error| error.to_string())?;
    let media = pcfx::PcfxMedia {
        bios,
        discs,
        program,
    };
    files.machine(pcfx::from_movie(files.movie, media)?)
}

fn pippin(files: &Files<'_>) -> Opened {
    let discs = files.discs(0, "disc")?;
    let discs = if discs.is_empty() {
        DiscSet::default()
    } else {
        DiscSet::new(discs.into()).ok_or("the movie has more discs than the tray takes")?
    };
    let folder = files.given.firmware;
    files.machine(crate::family::pippin::Console::from_movie(
        files.movie,
        folder,
        discs,
    )?)
}

/// A Master System or a Game Gear.
fn sms(files: &Files<'_>) -> Opened {
    use top_session::{SmsBios, SmsBoard, SmsSettings};

    let cartridge = files.image(0, sms::CARTRIDGE)?;
    let image = files.firmware(0, sms::BIOS);
    let bios = sms::movie_bios(files.movie)
        .zip(some(&image))
        .map(|((board, _), image)| SmsBios::new(board, image.into()))
        .transpose()
        .map_err(|error| format!("the boot ROM does not fit the console: {error:?}"))?;
    let media = sms::SmsMedia {
        cartridge: &cartridge,
        bios: bios.as_ref(),
    };
    // The movie names the board. Only the picture settings come from here.
    let user = SmsSettings::new(SmsBoard::Sms2ExportNtsc);
    files.machine(sms::from_movie(files.movie, media, &user)?)
}

fn snes(files: &Files<'_>) -> Opened {
    let cartridge = match files.media(0, snes::CARTRIDGE).next() {
        None => Vec::new(),
        Some(medium) => snes_program(files.image(0, snes::CARTRIDGE)?, medium),
    };
    let ipl = files.firmware(0, snes::IPL);
    let [chip_program, chip_data] = [snes::CHIP_PROGRAM, snes::CHIP_DATA]
        .map(|role| files.firmware_from(0, role, |_, size| chips::is_stored(size), chip_image));
    let media = snes::SnesMedia {
        cartridge: &cartridge,
        ipl: &ipl,
        chip_program: &chip_program,
        chip_data: &chip_data,
    };
    files.machine(snes::from_movie(files.movie, media)?)
}

/// The image of a cartridge chip, which a file can store in another word order
/// or beside the other one.
fn chip_image(medium: &Medium, file: &[u8]) -> Option<Vec<u8>> {
    chips::stored_images(file)
        .into_iter()
        .find(|image| sha256(image) == medium.digest)
}

/// The program as the console takes it: in the order of the bus, without a
/// copier header. A file that no layout fits is left as it is, and the refusal
/// names it.
fn snes_program(file: Vec<u8>, medium: &Medium) -> Vec<u8> {
    use top_content::snes::{SnesLoadOptions, resolve_snes_bytes};

    let program = tail(&file, medium);
    if sha256(program) == medium.digest {
        return program.to_vec();
    }
    resolve_snes_bytes(&file, &SnesLoadOptions::default())
        .map_or(file, |content| content.rom.into())
}

/// A cartridge or a disk.
fn nes(files: &Files<'_>) -> Opened {
    let role = if files.has(0, nes::DISK) {
        nes::DISK
    } else {
        nes::CARTRIDGE
    };
    let image = files.image(0, role)?;
    let bios = files.firmware(0, nes::BIOS);
    let media = nes::NesMedia {
        image: &image,
        bios: &bios,
    };
    files.machine(nes::from_movie(files.movie, media)?)
}

fn ngp(files: &Files<'_>) -> Opened {
    let stock = files.console(0).is_some_and(ngp::needs_bios);
    let bios = stock.then(|| files.firmware(0, ngp::BIOS));
    let media = ngp::NgpMedia {
        image: files.image(0, ngp::CARTRIDGE)?,
        bios: bios.map(Vec::into_boxed_slice),
    };
    files.machine(ngp::from_movie(files.movie, media)?)
}

/// The boot ROMs of a 32X. All three are looked up first, so that a refusal
/// names each missing one.
fn adapter(files: &Files<'_>) -> Result<top_session::S32xFirmware, x32::ReplayLaunchError> {
    fn sized<const N: usize>(
        (role, image): (&'static str, Vec<u8>),
    ) -> Result<Box<[u8; N]>, x32::ReplayLaunchError> {
        image
            .try_into()
            .map_err(|_| x32::ReplayLaunchError::MissingMedia(role))
    }

    let [vectors, master, slave] =
        [x32::VECTORS, x32::MASTER, x32::SLAVE].map(|role| (role, files.firmware(0, role)));
    Ok(top_session::S32xFirmware {
        overlay: sized(vectors)?,
        master: sized(master)?,
        slave: sized(slave)?,
    })
}

/// A 32X with a cartridge.
fn x32(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, x32::CARTRIDGE)?;
    let tmss = files.firmware(0, x32::TMSS);
    let firmware = adapter(files)?;
    let media = x32::X32Media {
        cartridge: &cartridge,
        tmss: &tmss,
        firmware: &firmware,
    };
    let user = top_session::MdSettings::default();
    files.machine(x32::from_movie(files.movie, media, &user)?)
}

/// A Mega CD, booted from its disc or from a cartridge.
fn mega_cd(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, mcd::CARTRIDGE)?;
    let [bios, tmss, svp] = [mcd::BIOS, mcd::TMSS, mcd::SVP].map(|role| files.firmware(0, role));
    let discs = files.discs(0, mcd::DISC)?;
    let media = mcd::McdMedia {
        cartridge: &cartridge,
        tmss: &tmss,
        svp: &svp,
        bios: &bios,
        adapter: None,
        discs: &discs,
    };
    let user = top_session::MdSettings::default();
    files.machine(mcd::from_movie(files.movie, media, &user)?)
}

/// A 32X CD, booted from its disc or from a cartridge.
fn x32_cd(files: &Files<'_>) -> Opened {
    let cartridge = files.image(0, mcd::CARTRIDGE)?;
    let [bios, tmss] = [mcd::BIOS, mcd::TMSS].map(|role| files.firmware(0, role));
    let adapter = adapter(files)?;
    let discs = files.discs(0, mcd::DISC)?;
    let media = mcd::McdMedia {
        cartridge: &cartridge,
        tmss: &tmss,
        svp: &[],
        bios: &bios,
        adapter: Some(&adapter),
        discs: &discs,
    };
    let user = top_session::MdSettings::default();
    files.machine(mcd::from_x32_movie(files.movie, media, &user)?)
}

/// The Sega PAC of a `LaserActive`.
fn mega_ld(files: &Files<'_>) -> Opened {
    let bios = files.firmware(0, mcd::BIOS);
    let mmi = files.laser_disc(0)?;
    let media = mcd::MldMedia { bios: &bios, mmi };
    let user = top_session::MdSettings::default();
    files.machine(mcd::from_ld_movie(files.movie, media, &user)?)
}

/// What the user supplies to open a movie.
#[derive(Clone, Copy, Debug)]
pub struct ReplayFiles<'a> {
    /// One file for each of the media files in [`Report`], in that order. A
    /// card file with several strips is given once.
    pub media: &'a [PathBuf],
    /// The firmware folder. An image is found in it by its digest.
    pub firmware: &'a Path,
    /// A folder on disk for parts of a `LaserDisc` archive. Not in memory.
    pub staging: &'a Path,
    /// The player's save files, for the game that a CPS-3 installed from its
    /// disc. Nothing else is read there, and nothing is written.
    pub saves: Option<&'a Path>,
}

/// A machine that was checked against its movie and has not run.
pub struct ReplayMachine(Box<dyn FnOnce(RuntimeOptions) -> io::Result<Started> + Send>);

type Started = (Runtime, FrameReceiver);
type Opened = Result<ReplayMachine, Box<dyn Error>>;

impl fmt::Debug for ReplayMachine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplayMachine").finish_non_exhaustive()
    }
}

impl ReplayMachine {
    /// Start the runtime of the machine, paused and with no save file.
    /// [`MovieCommand::Play`](crate::movie::MovieCommand::Play) then plays the
    /// movie on it.
    ///
    /// # Errors
    /// Returns the errors of [`Runtime::spawn_with`].
    pub fn spawn(self, options: RuntimeOptions) -> io::Result<Started> {
        (self.0)(options)
    }
}

/// Why a movie does not open, in one text for the user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayError(String);

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for ReplayError {}

/// Power on the machine that `movie` was made on.
///
/// # Errors
/// Refuses a movie that is damaged, is not bound to one machine or starts from
/// a state kept elsewhere, a family that is not in the list, a wrong number of
/// media, media that are not files, and a machine that is not the movie's. The text names what differs,
/// with the digest that the movie holds and the one that was found.
pub fn open(movie: &BenchMovie, given: ReplayFiles<'_>) -> Result<ReplayMachine, ReplayError> {
    let (family, row) = target(movie).map_err(ReplayError)?;
    let media = family.media(row);
    let count = file_count(&media);
    let strips = family.strips(movie);
    if !(count..=count + strips.len()).contains(&given.media.len()) {
        let cards = if strips.is_empty() {
            String::new()
        } else {
            format!(", then the file(s) of {} card strip(s),", strips.len())
        };
        let mut text = format!(
            "the movie needs {count} media file(s){cards} and {} were given",
            given.media.len()
        );
        for (number, medium) in first_of_each_file(&media) {
            let _ = write!(text, "; {}. {}", number + 1, expected(medium));
        }
        cards::list(&mut text, count + 1, &strips);
        return Err(ReplayError(text));
    }
    // A device has no end and a pipe can block, so neither is opened.
    if let Some(path) =
        (given.media.iter()).find(|path| !path.is_file() && !(family.from_folder && path.is_dir()))
    {
        return Err(ReplayError(format!(
            "there is no media file at {}",
            path.display()
        )));
    }
    let files = Files {
        movie,
        row,
        media,
        given,
        notes: RefCell::default(),
    };
    (family.open)(&files).map_err(|error| {
        let mut text = error.to_string();
        for note in files.notes.borrow().iter() {
            let _ = write!(text, ". {note}");
        }
        ReplayError(text)
    })
}

/// Whether a movie swipes e-Reader cards, so that it plays only with their
/// files.
#[must_use]
pub fn has_cards(movie: &BenchMovie) -> bool {
    !cards::strips(movie).is_empty()
}

/// The core keys whose movies [`open`] accepts.
pub fn cores() -> impl Iterator<Item = &'static str> {
    FAMILIES.iter().map(|family| family.core)
}

/// The family and the machine of a movie that [`open`] can start.
fn target(movie: &BenchMovie) -> Result<(&'static Family, &SeatManifest), String> {
    let Manifest::Bound { identity, seats } = &movie.manifest else {
        return Err("the movie does not say which machine it was made on".into());
    };
    movie
        .check()
        .map_err(|defect| MovieRefusal::Defect(defect).to_string())?;
    let [row] = &seats[..] else {
        return Err(MovieRefusal::Bench.to_string());
    };
    if !identity.cables.is_empty() {
        return Err(MovieRefusal::Bench.to_string());
    }
    movie::check_digests(&movie.manifest).map_err(|error| error.to_string())?;
    if let MovieStart::Reference { sha256, .. } = &movie.start {
        return Err(format!(
            "{}: SHA-256 {}",
            MovieRefusal::StartElsewhere,
            hex(sha256)
        ));
    }
    let turns = movie.end.saturating_sub(movie.start.turns());
    if turns > movie::MAX_MOVIE_TURNS {
        return Err(format!(
            "it declares {turns} fields, more than the limit of {}",
            movie::MAX_MOVIE_TURNS
        ));
    }
    let family = FAMILIES
        .iter()
        .find(|family| family.core == row.law.core)
        .ok_or_else(|| {
            format!(
                "movies of {} cannot be opened yet; the families are {}",
                row.law.core,
                cores().collect::<Vec<_>>().join(", ")
            )
        })?;
    Ok((family, row))
}

/// How the movies of one core are opened.
struct Family {
    /// `ReplayLaw::core` of its movies.
    core: &'static str,
    open: fn(&Files<'_>) -> Opened,
    without_file: &'static [&'static str],
    from_folder: bool,
    in_one_file: Option<&'static str>,
    in_one_file_per_slot: bool,
    with_cards: bool,
}

impl Family {
    const fn new(core: &'static str, open: fn(&Files<'_>) -> Opened) -> Self {
        Self {
            core,
            open,
            without_file: &[],
            from_folder: false,
            in_one_file: None,
            in_one_file_per_slot: false,
            with_cards: false,
        }
    }

    /// Media of these roles are not files of their own.
    const fn without_file(mut self, roles: &'static [&'static str]) -> Self {
        self.without_file = roles;
        self
    }

    /// A medium can be a folder of files.
    const fn from_folder(mut self) -> Self {
        self.from_folder = true;
        self
    }

    /// All media of this role in one console come in one file.
    const fn in_one_file(mut self, role: &'static str) -> Self {
        self.in_one_file = Some(role);
        self
    }

    /// The media of one slot in one console come in one file. The part of the
    /// role before the dot names the slot.
    const fn in_one_file_per_slot(mut self) -> Self {
        self.in_one_file_per_slot = true;
        self
    }

    /// The player can swipe cards, which are files too.
    const fn with_cards(mut self) -> Self {
        self.with_cards = true;
        self
    }

    fn strips(&self, movie: &BenchMovie) -> Vec<cards::Strip> {
        if self.with_cards {
            cards::strips(movie)
        } else {
            Vec::new()
        }
    }

    /// Whether two media of one console come in one file.
    fn share_a_file(&self, first: &str, second: &str) -> bool {
        fn slot(role: &str) -> &str {
            role.split_once('.').map_or(role, |(slot, _)| slot)
        }

        (first == second && self.in_one_file == Some(first))
            || (self.in_one_file_per_slot && slot(first) == slot(second))
    }

    /// The media that come from files, each with the number of its file.
    fn media<'a>(&self, row: &'a SeatManifest) -> Vec<Placed<'a>> {
        let mut media: Vec<Placed<'a>> = Vec::new();
        for (console, consoles) in row.consoles.iter().enumerate() {
            for medium in &consoles.media {
                if self.without_file.contains(&medium.role.as_str()) {
                    continue;
                }
                let shared = media.iter().find(|placed| {
                    placed.medium == medium
                        || (placed.console == console
                            && self.share_a_file(&placed.medium.role, &medium.role))
                });
                let file = shared.map_or_else(|| file_count(&media), |placed| placed.file);
                media.push(Placed {
                    console,
                    medium,
                    file,
                });
            }
        }
        media
    }
}

/// A medium of the movie and the file it comes from.
struct Placed<'a> {
    console: usize,
    medium: &'a Medium,
    file: usize,
}

fn file_count(media: &[Placed<'_>]) -> usize {
    media
        .iter()
        .map(|placed| placed.file + 1)
        .max()
        .unwrap_or(0)
}

fn first_of_each_file<'a>(media: &[Placed<'a>]) -> impl Iterator<Item = (usize, &'a Medium)> {
    (0..file_count(media)).filter_map(|file| {
        let placed = media.iter().find(|placed| placed.file == file)?;
        Some((file, placed.medium))
    })
}

/// What a family opens its movie with.
struct Files<'a> {
    movie: &'a BenchMovie,
    row: &'a SeatManifest,
    media: Vec<Placed<'a>>,
    given: ReplayFiles<'a>,
    /// What is not as the movie says. It explains a refusal, and is dropped
    /// when the machine is the movie's after all.
    notes: RefCell<Vec<String>>,
}

/// The images of one Game Boy.
struct GbFiles {
    cartridge: Vec<u8>,
    boot: Vec<u8>,
}

impl GbFiles {
    fn media(&self) -> gb::GbMedia<'_> {
        gb::GbMedia {
            cartridge: &self.cartridge,
            boot: &self.boot,
        }
    }
}

impl<'a> Files<'a> {
    fn console(&self, console: usize) -> Option<&'a Console> {
        self.row.consoles.get(console)
    }

    fn placed(&self, console: usize, role: &str) -> impl Iterator<Item = &Placed<'a>> {
        self.media
            .iter()
            .filter(move |placed| placed.console == console && placed.medium.role == role)
    }

    fn media(&self, console: usize, role: &str) -> impl Iterator<Item = &'a Medium> {
        self.placed(console, role).map(|placed| placed.medium)
    }

    /// Whether the movie has a medium of this role, with a file or without.
    fn has(&self, console: usize, role: &str) -> bool {
        self.console(console)
            .is_some_and(|row| row.media.iter().any(|medium| medium.role == role))
    }

    fn boots_with(&self, console: usize, key: &str) -> bool {
        self.console(console)
            .is_some_and(|row| row.boot.iter().any(|(name, _)| name == key))
    }

    /// The file of the medium, when the movie has it.
    fn path(&self, console: usize, role: &str) -> Option<&'a Path> {
        let placed = self.placed(console, role).next()?;
        self.given.media.get(placed.file).map(PathBuf::as_path)
    }

    /// The bytes of a cartridge, a card or a tape, out of its archive. Empty
    /// when the movie has no such medium.
    fn image(&self, console: usize, role: &str) -> io::Result<Vec<u8>> {
        let (Some(medium), Some(path)) =
            (self.media(console, role).next(), self.path(console, role))
        else {
            return Ok(Vec::new());
        };
        let (bytes, _) = Source::file(path)
            .read_library_payload()
            .map_err(|error| at(path, &error))?;
        if medium.scheme == DigestScheme::Sha256 && !holds(&bytes, medium) {
            self.check(medium, sha256(&bytes), path);
        }
        Ok(bytes)
    }

    /// The files of a direct upload, in the order of the movie.
    fn uploads(&self, console: usize, role: &str) -> io::Result<Vec<Vec<u8>>> {
        self.placed(console, role)
            .map(|placed| {
                let path = &self.given.media[placed.file];
                let bytes = std::fs::read(path).map_err(|error| at(path, &error))?;
                self.check(placed.medium, sha256(&bytes), path);
                Ok(bytes)
            })
            .collect()
    }

    /// The discs of this role, in the order of the movie.
    fn discs(&self, console: usize, role: &str) -> io::Result<Vec<CdMedia>> {
        self.placed(console, role)
            .map(|placed| {
                let path = &self.given.media[placed.file];
                let options = ImportOptions::new();
                let disc = top_content::stream_disc(path, &options, &StreamOptions::default())
                    .map_err(|error| at(path, &error))?;
                self.check(placed.medium, disc.fingerprint(), path);
                Ok(disc.into_parts().0)
            })
            .collect()
    }

    /// The set with the sides of a `LaserDisc`, when the movie has one.
    fn laser_disc(&self, console: usize) -> Result<Option<Arc<MmiSet>>, MmiError> {
        let Some(path) = self.path(console, ld::LD_SIDE) else {
            return Ok(None);
        };
        let mmi = MmiSet::open(path, self.given.staging)?;
        let sides = ld::side_media_from_mmi(&mmi);
        for (side, found) in self.media(console, ld::LD_SIDE).zip(sides) {
            self.check(side, found.digest, path);
        }
        Ok(Some(Arc::new(mmi)))
    }

    /// The firmware image that the movie names, from the user's folder. Empty
    /// when it names none or the folder does not hold it.
    fn firmware(&self, console: usize, role: &str) -> Vec<u8> {
        // Another copy of the image can have the header of a copier.
        let wanted =
            |medium: &Medium, len| len == medium.size || len == medium.size.saturating_add(512);
        self.firmware_from(console, role, wanted, |medium, file| {
            holds(file, medium).then(|| tail(file, medium).to_vec())
        })
    }

    /// [`Self::firmware`] for images that files store in a form of their own.
    /// `wanted` says by its size whether a file is read, and `read` gives the
    /// image of the movie when the file has it.
    fn firmware_from(
        &self,
        console: usize,
        role: &str,
        wanted: impl Fn(&Medium, u64) -> bool,
        read: impl Fn(&Medium, &[u8]) -> Option<Vec<u8>>,
    ) -> Vec<u8> {
        let row = self.console(console);
        let Some(medium) =
            row.and_then(|row| row.firmware.iter().find(|medium| medium.role == role))
        else {
            return Vec::new();
        };
        let find = || {
            let mut found = None;
            let wanted = |len| wanted(medium, len);
            let _ = images::visit(self.given.firmware, wanted, |image| {
                if found.is_none() {
                    found = image.bytes().and_then(|bytes| read(medium, bytes));
                }
            });
            found
        };
        let found = local_first(find, Option::is_some);
        if found.is_none() {
            self.notes.borrow_mut().push(format!(
                "The movie's firmware {} is not in {}",
                expected(medium),
                self.given.firmware.display()
            ));
        }
        found.unwrap_or_default()
    }

    fn gb(&self) -> io::Result<Vec<GbFiles>> {
        (0..self.row.consoles.len())
            .map(|console| {
                Ok(GbFiles {
                    cartridge: self.image(console, gb::CARTRIDGE)?,
                    boot: self.firmware(console, gb::BOOT_ROM),
                })
            })
            .collect()
    }

    /// Note a file that is not the movie's.
    fn check(&self, medium: &Medium, digest: [u8; 32], path: &Path) {
        if digest != medium.digest {
            self.notes.borrow_mut().push(format!(
                "The movie's medium is {}; {} has {} {}",
                expected(medium),
                path.display(),
                scheme(medium),
                hex(&digest)
            ));
        }
    }

    /// The first difference between `session` and the movie's machine.
    fn compare(&self, session: &mut dyn RuntimeSession) -> Result<(), Box<dyn Error>> {
        let live = movie::seat_manifest(session, &self.row.system, &[])
            .ok_or(MovieRefusal::CannotRecord)?;
        Ok(movie::compare(self.row, &live)?)
    }

    /// The end of every family's function: `session` is the movie's machine,
    /// or the first difference is the error.
    fn machine<S: RuntimeSession + Send + 'static>(&self, mut session: S) -> Opened {
        self.compare(&mut session)?;
        Ok(ReplayMachine(Box::new(move |options| {
            Runtime::spawn_with(MonotonicClock::default(), None, options, move |_| {
                Ok(session)
            })
        })))
    }
}

fn some(bytes: &[u8]) -> Option<&[u8]> {
    (!bytes.is_empty()).then_some(bytes)
}

fn at(path: &Path, error: &dyn fmt::Display) -> io::Error {
    io::Error::other(format!("{}: {error}", path.display()))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The last bytes of a file, as many as the medium has. The headers of
/// cartridge files and of copiers stand before the image, and a manifest
/// leaves them out.
fn tail<'b>(bytes: &'b [u8], medium: &Medium) -> &'b [u8] {
    let size = usize::try_from(medium.size).unwrap_or(usize::MAX);
    &bytes[bytes.len().saturating_sub(size)..]
}

/// Whether a file is this medium, with a header or without.
fn holds(bytes: &[u8], medium: &Medium) -> bool {
    [bytes, tail(bytes, medium)]
        .into_iter()
        .any(|bytes| sha256(bytes) == medium.digest)
}

fn expected(medium: &Medium) -> String {
    format!(
        "{}, {} {} ({} bytes)",
        medium.role,
        scheme(medium),
        hex(&medium.digest),
        medium.size
    )
}

const fn scheme(medium: &Medium) -> &'static str {
    match medium.scheme {
        DigestScheme::Sha256 => "SHA-256",
        DigestScheme::Fingerprint => "fingerprint",
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use top_workbench::{BenchLog, ReplayLaw};

    use super::*;

    /// A PC-FX takes only a retail BIOS, so the files of a direct upload are
    /// read here without the console that they are for.
    #[test]
    fn the_files_of_a_direct_upload_are_read_in_the_order_of_the_movie() {
        let medium = |bytes: &[u8]| Medium {
            role: pcfx::PROGRAM.into(),
            scheme: DigestScheme::Sha256,
            digest: sha256(bytes),
            size: bytes.len() as u64,
        };
        // A file that is there twice is given once.
        let uploaded: [&[u8]; 3] = [b"library", b"program", b"library"];
        let row = SeatManifest {
            system: "test".into(),
            law: ReplayLaw {
                core: "pcfx".into(),
                profile: "exact".into(),
                epoch: 0,
                schema: 0,
                field_cut: 0,
            },
            entries: Vec::new(),
            consoles: vec![Console {
                media: uploaded.map(medium).into(),
                ..Console::default()
            }],
        };
        let movie = BenchMovie {
            manifest: Manifest::Unbound,
            start: MovieStart::Reference {
                sha256: [0; 32],
                turns: 0,
            },
            end: 0,
            log: BenchLog::default(),
            anchors: Vec::new(),
            keyframes: Vec::new(),
            counters: None,
            metadata: Vec::new(),
            others: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let [library, program] = [0, 1].map(|index| {
            let path = dir.path().join(format!("{index}.ex"));
            std::fs::write(&path, uploaded[index]).unwrap();
            path
        });
        let mut families = FAMILIES.iter();
        let family = families.find(|family| family.core == "pcfx").unwrap();
        let read = |media: &[PathBuf]| {
            let files = Files {
                movie: &movie,
                row: &row,
                media: family.media(&row),
                given: ReplayFiles {
                    media,
                    firmware: dir.path(),
                    staging: dir.path(),
                    saves: None,
                },
                notes: RefCell::default(),
            };
            assert_eq!(file_count(&files.media), 2);
            let images = files.uploads(0, pcfx::PROGRAM);
            (images, files.notes.into_inner())
        };

        let (images, notes) = read(&[library.clone(), program.clone()]);
        assert_eq!(images.unwrap(), uploaded);
        assert!(notes.is_empty(), "{notes:?}");

        let (images, notes) = read(&[program.clone(), library.clone()]);
        assert_eq!(images.unwrap(), [uploaded[1], uploaded[0], uploaded[1]]);
        assert_eq!(notes.len(), 3, "{notes:?}");
        for (note, path) in notes.iter().zip([&program, &library, &program]) {
            assert!(note.contains(path.to_str().unwrap()), "{note}");
            for bytes in &uploaded[..2] {
                assert!(note.contains(&hex(&sha256(bytes))), "{note}");
            }
        }

        std::fs::remove_file(&program).unwrap();
        let (images, _) = read(&[library, program.clone()]);
        let text = images.unwrap_err().to_string();
        assert!(text.contains(program.to_str().unwrap()), "{text}");
    }
}
