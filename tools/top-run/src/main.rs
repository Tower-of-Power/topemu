// SPDX-License-Identifier: MPL-2.0
mod a2600;
mod a5200;
mod a7800;
mod a8;
mod family;
mod gb;
mod gdb;
mod jag;
mod lynx;
#[cfg(feature = "serial-measurement")]
mod measurement;
mod neogeo;
mod neogeo_qualify;
mod ngcd;
mod ngcd_qualify;
mod pce;
mod psx;
mod snes;
mod x32cd;

use std::{env, ffi::OsString, fs, io, num::NonZeroU64, path::PathBuf, process::ExitCode};

use top_content::{CartridgeKind, Family, FamilyChoice, Source, identify_family};
use top_core::av::{
    AudioSink, FieldWriter, PcmBatch, PixelCode, SourceLine, SourceSpan, audio_digest,
};
use top_core::cartridge::{self, Format};
use top_core::{Board, Md, MdLoadError, MdOptions, Play, RunOutcome, S32x, System, Time};

use top_runtime::firmware::{Folder, Slot};

const USAGE: &str = "usage: top-run IMAGE FIELDS [--pal] [--strict] [--bios-dir DIR] [--tmss] [--svp-irom PATH] [--xband-game PATH] [--sram-in PATH] [--sram-out PATH] [--game-sram-in PATH] [--game-sram-out PATH] [--audio-option KEY=VALUE]...\n       top-run --32x IMAGE TICKS [--pal] [--strict] [--synthetic-boot DIR] [--measure-json | --measure-summary]\n       top-run --gdb ADDR IMAGE [--read-only] [--pal] [--strict] [--tmss] [--bios-dir DIR]";

/// The serial 32X report: every segment, or frame totals and histograms only.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Measure {
    Full,
    Summary,
}

struct Options {
    image: PathBuf,
    fields: u64,
    pal: bool,
    machine: MdOptions,
    irom: Option<PathBuf>,
    xband_game: Option<PathBuf>,
    bios_dir: Option<PathBuf>,
    tmss: bool,
    audio: top_session::MdSettings,
    sram_in: Option<PathBuf>,
    sram_out: Option<PathBuf>,
    game_sram_in: Option<PathBuf>,
    game_sram_out: Option<PathBuf>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self {
            image: args.next().ok_or(USAGE)?.into(),
            fields: args
                .next()
                .and_then(|s| s.to_str()?.parse().ok())
                .ok_or(USAGE)?,
            pal: false,
            machine: MdOptions::default(),
            irom: None,
            xband_game: None,
            bios_dir: None,
            tmss: false,
            audio: top_session::MdSettings::portable(),
            sram_in: None,
            sram_out: None,
            game_sram_in: None,
            game_sram_out: None,
        };
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--pal") => out.pal = true,
                Some("--strict") => out.machine.strict_video = true,
                Some("--bios-dir") => out.bios_dir = Some(args.next().ok_or(USAGE)?.into()),
                Some("--tmss") => out.tmss = true,
                Some("--xband-game") => out.xband_game = Some(args.next().ok_or(USAGE)?.into()),
                Some("--svp-irom") => out.irom = Some(args.next().ok_or(USAGE)?.into()),
                Some("--audio-option") => {
                    let arg = args.next().ok_or(USAGE)?;
                    let (key, value) = arg.to_str().and_then(|s| s.split_once('=')).ok_or(USAGE)?;
                    out.audio
                        .select_audio(key, value)
                        .map_err(|_| format!("Unknown audio option or value: {key}={value}"))?;
                }
                Some("--sram-in") => out.sram_in = Some(args.next().ok_or(USAGE)?.into()),
                Some("--sram-out") => out.sram_out = Some(args.next().ok_or(USAGE)?.into()),
                Some("--game-sram-in") => out.game_sram_in = Some(args.next().ok_or(USAGE)?.into()),
                Some("--game-sram-out") => {
                    out.game_sram_out = Some(args.next().ok_or(USAGE)?.into());
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct Audio {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl Audio {
    fn record(&mut self, first: u64, frames: &[[i16; 2]]) {
        if self.frames.is_empty() {
            self.first = first;
        }
        self.frames.extend_from_slice(frames);
    }
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.record(batch.first, batch.frames);
    }
}

impl top_host_api::AudioSink for Audio {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        self.record(batch.first, batch.frames);
    }
}

fn read(path: &std::path::Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// The state in a file: a slot of the desktop in any of its forms, or the plain
/// image of the session.
fn state_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    top_runtime::slot::session_file(&read(path)?)
        .map_err(|error| format!("{}: {error:?}", path.display()))
}

fn read_image(path: &std::path::Path, kind: CartridgeKind) -> io::Result<Vec<u8>> {
    let source = Source::file(path);
    let (bytes, selected) = match source.read(kind) {
        Ok(content) => content,
        Err(error) => {
            if let Some(inner) = error.get_ref()
                && inner.is::<top_content::ArchiveError>()
                && let Ok((_, _, resolution)) = source.read_family(FamilyChoice::Auto, None)
                && refused_by_name(resolution.family)
            {
                return Err(unsupported_family(resolution.family));
            }
            return Err(error);
        }
    };
    let resolution = identify_family(Some(selected.game_path()), &bytes, bytes.len() as u64, None)
        .and_then(|candidates| candidates.resolve(FamilyChoice::Auto));
    if let Ok(resolution) = resolution
        && refused_by_name(resolution.family)
    {
        return Err(unsupported_family(resolution.family));
    }
    Ok(bytes)
}

/// Whether the file is refused with the name of its family. The families listed
/// here either run or fail later, in the loader of the Mega Drive.
const fn refused_by_name(family: Family) -> bool {
    !matches!(
        family,
        Family::MegaDrive
            | Family::S32x
            | Family::MasterSystem
            | Family::GameGear
            | Family::Sg1000
            | Family::Sc3000
            | Family::Atari2600
            | Family::NeoGeo
            | Family::NeoGeoCd
            | Family::NeoGeoPocket
            | Family::NeoGeoPocketColor
            | Family::GameBoy
            | Family::GameBoyColor
            | Family::GameBoyAdvance
            | Family::Snes
            | Family::Nes
            | Family::Fds
            | Family::Jaguar
    )
}

fn unsupported_family(family: Family) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        top_session::UnsupportedCartridgeFamily(family.label()),
    )
}

fn firmware(slot: Slot, path: &std::path::Path) -> Result<Vec<u8>, String> {
    slot.read(path)
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn cartridge_load_error(err: MdLoadError) -> String {
    match err {
        MdLoadError::SvpIromMissing => "This cartridge needs the 2,048-byte SVP internal ROM. Pass its file with --svp-irom /path/to/svp.bin.".into(),
        MdLoadError::SvpIrom => "The file supplied with --svp-irom must be the 2,048-byte SVP internal ROM.".into(),
        MdLoadError::XbandModemImage => "The first image must be XBAND (USA). Pass the Mega Drive game with --xband-game.".into(),
        MdLoadError::XbandGameBoard => "The --xband-game image must use a supported linear Mega Drive board with ROM, parallel save RAM or serial EEPROM.".into(),
        _ => format!("could not load cartridge: {err:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{MdLoadError, Options, cartridge_load_error};
    use std::{ffi::OsString, path::Path};

    #[test]
    fn bios_flags_keep_the_explicit_svp_option() {
        let options = Options::parse(
            [
                "game.md",
                "1",
                "--bios-dir",
                "bios files",
                "--tmss",
                "--svp-irom",
                "override.bin",
            ]
            .map(OsString::from)
            .into_iter(),
        )
        .unwrap();
        assert_eq!(options.bios_dir.as_deref(), Some(Path::new("bios files")));
        assert_eq!(options.irom.as_deref(), Some(Path::new("override.bin")));
        assert!(options.tmss);
    }

    #[test]
    fn headless_runner_selects_the_requested_system_from_a_zip() {
        use std::{fs::File, io::Write as _};
        use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.zip");
        let mut md = vec![0; 1024];
        md[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let mut s32x = md.clone();
        s32x[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        for (name, image) in [("32x.bin", &s32x), ("md.bin", &md)] {
            writer
                .start_file(
                    name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                )
                .unwrap();
            writer.write_all(image).unwrap();
        }
        writer.finish().unwrap();
        assert_eq!(
            super::read_image(&path, super::CartridgeKind::MegaDrive).unwrap(),
            md
        );
        assert_eq!(
            super::read_image(&path, super::CartridgeKind::S32x).unwrap(),
            s32x
        );
    }

    #[test]
    fn missing_svp_irom_names_the_file_and_input_option() {
        let message = cartridge_load_error(MdLoadError::SvpIromMissing);
        assert!(message.contains("2,048-byte SVP internal ROM"));
        assert!(message.contains("--svp-irom /path/to/svp.bin"));
    }
}

fn load_cartridge(opts: &Options) -> Result<System<Md>, String> {
    let mut machine = opts.machine;
    let mut board = Board {
        pal: opts.pal,
        ..Board::EARLY_NTSC
    };
    // Each search ends with the image it is for.
    let scan = |slot| {
        opts.bios_dir
            .as_deref()
            .map(|dir| Folder::scan_for(dir, &[slot]))
            .transpose()
            .map(Option::unwrap_or_default)
            .map_err(|error| format!("BIOS folder: {error}"))
    };
    let supplied = if opts.tmss
        && let Some(path) = scan(Slot::Tmss)?.resolve(Slot::Tmss, None, None)
    {
        firmware(Slot::Tmss, &path)?.into_boxed_slice()
    } else {
        Box::default()
    };
    let tmss = board.select_tmss(opts.tmss, supplied);
    if let Some(game) = &opts.xband_game {
        if opts.irom.is_some() {
            return Err("--xband-game and --svp-irom cannot be combined.".into());
        }
        let (modem, game) =
            top_content::read_xband_pair(&Source::file(&opts.image), &Source::file(game))
                .map_err(|err| format!("Could not read the XBAND cartridge pair: {err}"))?;
        return System::load_xband(board, modem, game, tmss, machine, NonZeroU64::MIN)
            .map_err(cartridge_load_error);
    }
    let image = read_image(&opts.image, CartridgeKind::MegaDrive)
        .map_err(|error| format!("{}: {error}", opts.image.display()))?;
    let irom = if let Some(path) = &opts.irom {
        let ticks_per_ms = if opts.pal { 159_610 } else { 161_079 };
        machine.cartridge_board = Some(cartridge::Board {
            mapper: cartridge::Mapper::Svp,
            ..cartridge::Board::linear(ticks_per_ms)
        });
        firmware(Slot::Svp, path)?
    } else {
        Vec::new()
    };
    let load = |tmss, irom: &[u8]| {
        System::load_image(
            board,
            &image,
            Format::Auto,
            tmss,
            irom,
            machine,
            NonZeroU64::MIN,
        )
    };
    let loaded = load(tmss.clone(), &irom);
    let wants_svp = matches!(loaded, Err(MdLoadError::SvpIromMissing))
        || loaded
            .as_ref()
            .is_ok_and(System::<Md>::using_svp_cartridge_boot);
    let loaded = if opts.irom.is_none()
        && wants_svp
        && let Some(path) = scan(Slot::Svp)?.resolve(Slot::Svp, None, Some(&opts.image))
    {
        load(tmss, &firmware(Slot::Svp, &path)?)
    } else {
        loaded
    };
    loaded.map_err(cartridge_load_error)
}

fn run(opts: Options) -> Result<(), String> {
    let mut md = load_cartridge(&opts)?;
    if (opts.game_sram_in.is_some() || opts.game_sram_out.is_some())
        && md.xband_game_save().is_none()
    {
        return Err("The --game-sram options require an XBAND game with battery storage.".into());
    }
    if opts.game_sram_out.is_some() && opts.game_sram_out == opts.sram_out {
        return Err("Use separate output paths for XBAND SRAM and the game's battery save.".into());
    }
    if let Some(path) = &opts.game_sram_in {
        md.import_xband_game_save(&read(path)?)
            .map_err(|err| format!("could not import the XBAND game's save: {err:?}"))?;
    }
    if md.using_svp_cartridge_boot() {
        eprintln!("SVP internal ROM not found. Running without it (HACK-0010).");
    }
    if md.xband_offline() {
        eprintln!("XBAND disconnected modem status enabled (HACK-0022).");
    }
    md.set_audio_mix(opts.audio.audio_mix());
    md.set_board_filter(opts.audio.board_filter());
    let save_disabled = md
        .cartridge_board()
        .map_err(|err| format!("{err:?}"))?
        .provenance
        == cartridge::Provenance::SaveDisabled;
    if save_disabled {
        eprintln!("Save hardware unknown. Saves disabled.");
    } else if let Some(path) = &opts.sram_in {
        md.import_save(&read(path)?)
            .map_err(|err| format!("could not import save: {err:?}"))?;
    }
    let mut lines = vec![SourceLine::default(); 520];
    let mut spans = vec![SourceSpan::default(); 220_000];
    let mut codes = vec![PixelCode(0); 220_000];
    let mut recovery = md.slot();
    for index in 0..opts.fields {
        let interval = md.predict_field().ok_or("VDP cannot predict a field")?;
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut audio = Audio {
            first: md.audio_position(),
            frames: Vec::new(),
        };
        let outcome = md.run_with_sinks(
            &mut Play,
            Time::md(interval.end),
            &mut recovery,
            &mut video,
            &mut audio,
        );
        if outcome != RunOutcome::Reached(Time::md(interval.end)) {
            return Err(format!("field {index}: {outcome:?}"));
        }
        let field = video.finish(md.field_info(index, interval));
        let video = field
            .digest()
            .ok_or_else(|| format!("field {index}: incomplete canonical output"))?;
        let audio = audio_digest(audio.first, &audio.frames).ok_or("PCM field is too large")?;
        println!(
            "{index} {}..{} video={:016x} audio={:016x} aligned={}",
            interval.start, interval.end, video, audio, field.info.aligned,
        );
    }
    if let Some(path) = opts.sram_out
        && !save_disabled
    {
        fs::write(&path, md.export_save().map_err(|err| format!("{err:?}"))?)
            .map_err(|err| format!("{}: {err}", path.display()))?;
    }
    if let (Some(path), Some(bytes)) = (opts.game_sram_out, md.xband_game_save()) {
        fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    let seen = md.video_observations();
    if seen.hacks != 0 || seen.dma_source_hazard.is_some() || seen.copy_cd4_clear.is_some() {
        eprintln!(
            "Hardware hypotheses {:#05x}, last DMA-source hazard {:?}, last copy with CD4 clear {:?}",
            seen.hacks, seen.dma_source_hazard, seen.copy_cd4_clear,
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct AdapterReports {
    adapter: Option<(u8, top_core::AdapterObservation, u32, u64)>,
}

impl top_core::Rewind for AdapterReports {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        *self
    }
    fn rewind(&mut self, to: &Self) {
        *self = *to;
    }
}

impl top_core::Observer for AdapterReports {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &top_core::Event) {
        if let top_core::Event::Adapter {
            strict: true,
            observation,
            addr,
            at,
        } = *event
            && self.adapter.is_none_or(|first| at < first.3)
        {
            self.adapter = Some((master, observation, addr, at));
        }
    }
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn probe(&mut self, _: &top_core::ProbeEvent, _: bool) -> top_core::Flow<Self::Reason> {
        top_core::Flow::Continue
    }
}

fn run_serial(
    image: &[u8],
    ticks: u64,
    pal: bool,
    fixture: Option<PathBuf>,
    measure: Option<Measure>,
    strict: bool,
) -> Result<(), String> {
    #[cfg(not(feature = "serial-measurement"))]
    if measure.is_some() {
        return Err("measurement requires the top-run serial-measurement build feature".into());
    }
    let image = cartridge::Image::load(image, Format::Auto)
        .map_err(|err| format!("could not decode cartridge: {err:?}"))?;
    let board = Board {
        pal,
        ..Board::EARLY_NTSC
    };
    let cart = image.into_bytes().into_boxed_slice();
    #[cfg(feature = "serial-measurement")]
    let workload = measure.map(|_| {
        use sha2::{Digest, Sha256};
        serde_json::json!({
            "cartridge_sha256": format!("{:x}", Sha256::digest(&cart)),
            "region": if pal { "PAL" } else { "NTSC" },
            "boot": if fixture.is_some() { "pinned_synthetic" } else { "power_on" },
            "target": ticks
        })
    });
    let mut system = if let Some(dir) = fixture {
        let load = |name: &str| read(&dir.join(name)).map(Vec::into_boxed_slice);
        let fixture = top_core::BootFixture {
            overlay: load("md-overlay.bin")?,
            writer: load("md-writer.bin")?,
            boot: [load("master-boot.bin")?, load("slave-boot.bin")?],
            payload: [load("master-payload.bin")?, load("slave-payload.bin")?],
            vectors: [load("master-vectors.bin")?, load("slave-vectors.bin")?],
        };
        System::<S32x>::synthetic_boot(board, cart, fixture, NonZeroU64::MIN)
    } else {
        System::<S32x>::power_on_serial(board, cart, Box::new([]), NonZeroU64::MIN)
    }
    .map_err(|err| format!("could not load serial 32X: {err:?}"))?;
    #[cfg(feature = "serial-measurement")]
    if let Some(workload) = workload {
        let summary = measure == Some(Measure::Summary);
        return measurement::dump(&mut system, ticks, &workload, summary);
    }
    let cut = Time::md(ticks);
    let mut recovery = system.slot();
    let outcome = if strict {
        let mut inspect =
            top_core::Inspect::trace(AdapterReports::default(), top_core::TableKind::Exact);
        let mut edge = 0u64;
        loop {
            edge = edge.saturating_add(4096).min(ticks);
            let until = Time::md(edge);
            let outcome = system.run_until(&mut inspect, until, &mut recovery);
            if let Some((master, observation, addr, at)) = inspect.obs.adapter {
                return Err(format!(
                    "32X U-{:04} {observation:?} at tick {at}, master {master}, address ${addr:08x} ({})",
                    observation.unknown(),
                    observation.ledger()
                ));
            }
            if until == cut || outcome != RunOutcome::Reached(until) {
                break outcome;
            }
        }
    } else {
        system.run_until(&mut Play, cut, &mut recovery)
    };
    if outcome != RunOutcome::Reached(cut) {
        return Err(format!("32X cut {ticks}: {outcome:?}"));
    }
    let (mut scratch, mut cache) = system.hash_tools();
    let hash = system
        .state_hash(&mut scratch, &mut cache)
        .map_err(|err| format!("could not hash serial 32X: {err:?}"))?;
    println!("32x cut={ticks} state={hash:016x}");
    Ok(())
}

fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let mut args = args.peekable();
    if args.next_if(|arg| arg == "--32xcd").is_some() {
        return x32cd::dispatch(args).map_err(|error| error.to_string());
    }
    if args.next_if(|arg| arg == "--family").is_some() {
        return family::dispatch(args);
    }
    if args.next_if(|arg| arg == "--gb").is_some() {
        return gb::dispatch(args);
    }
    if args.next_if(|arg| arg == "--snes").is_some() {
        return snes::dispatch(args);
    }
    if args.next_if(|arg| arg == "--pce").is_some() {
        return pce::dispatch(args);
    }
    if args.next_if(|arg| arg == "--psx").is_some() {
        return psx::dispatch(args);
    }
    if args.next_if(|arg| arg == "--jag").is_some() {
        return jag::dispatch(args);
    }
    if args.next_if(|arg| arg == "--lynx").is_some() {
        return lynx::dispatch(args);
    }
    if args.next_if(|arg| arg == "--a8").is_some() {
        return a8::dispatch(args);
    }
    if args.next_if(|arg| arg == "--a7800").is_some() {
        return a7800::dispatch(args);
    }
    if args.next_if(|arg| arg == "--a5200").is_some()
        || args.peek().is_some_and(|arg| {
            std::path::Path::new(arg)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("a52"))
        })
    {
        return a5200::dispatch(args);
    }
    if args.next_if(|arg| arg == "--a2600").is_some() {
        return a2600::dispatch(args);
    }
    if args.next_if(|arg| arg == "--neogeo").is_some() {
        return neogeo::dispatch(args);
    }
    if args.next_if(|arg| arg == "--neogeo-qualify").is_some() {
        return neogeo_qualify::run_qualify(args);
    }
    if args.next_if(|arg| arg == "--ngcd-qualify").is_some() {
        return ngcd_qualify::run_qualify(args);
    }
    if args.next_if(|arg| arg == "--ngcd").is_some() {
        return ngcd::dispatch(args, true);
    }
    if args.next_if(|arg| arg == "--disc").is_some() {
        return ngcd::dispatch(args, false);
    }
    if args.next_if(|arg| arg == "--gdb").is_some() {
        return gdb::dispatch(args);
    }
    if args.next_if(|arg| arg == "--32x").is_none() {
        return Options::parse(args).and_then(run);
    }
    let path = PathBuf::from(args.next().ok_or(USAGE)?);
    let ticks = args
        .next()
        .and_then(|s| s.to_str()?.parse().ok())
        .ok_or(USAGE)?;
    let mut pal = false;
    let mut fixture = None;
    let mut measure = None;
    let mut strict = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--strict") if !strict => strict = true,
            Some("--measure-json") if measure.is_none() => measure = Some(Measure::Full),
            Some("--measure-summary") if measure.is_none() => measure = Some(Measure::Summary),
            Some("--pal") if !pal => pal = true,
            Some("--synthetic-boot") if fixture.is_none() => {
                fixture = Some(PathBuf::from(args.next().ok_or(USAGE)?));
            }
            _ => return Err(USAGE.into()),
        }
    }
    if strict && measure.is_some() {
        return Err(USAGE.into());
    }
    run_serial(
        &read_image(&path, CartridgeKind::S32x)
            .map_err(|error| format!("{}: {error}", path.display()))?,
        ticks,
        pal,
        fixture,
        measure,
        strict,
    )
}

fn main() -> ExitCode {
    if env::args_os().nth(1).is_some_and(|arg| arg == "--help") {
        println!(
            "{USAGE}\n       {}\n       {}\n       {}\n       {}\n       {}\n       {}\n       {}\n       {}\n       {}\n       {}",
            ngcd::USAGE,
            neogeo::USAGE,
            neogeo_qualify::USAGE,
            x32cd::USAGE,
            a2600::USAGE,
            gb::USAGE,
            snes::USAGE,
            lynx::USAGE,
            a5200::USAGE,
            pce::USAGE
        );
        println!(
            "       {}\n       {}\n       {}\n       {}\n       {}",
            family::USAGE,
            a7800::USAGE,
            a8::USAGE,
            jag::USAGE,
            psx::USAGE
        );
        return ExitCode::SUCCESS;
    }
    match dispatch(env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
