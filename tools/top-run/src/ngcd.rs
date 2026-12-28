// SPDX-License-Identifier: MPL-2.0
use std::{
    ffi::{OsStr, OsString},
    num::NonZeroU64,
    path::PathBuf,
};

use top_content::firmware::ngcd::{Request, Selection, Strap, load};
use top_content::{
    DiscFamily, DiscIdentification, ImportOptions, ResidentDisc, StreamOptions, identify_disc,
    stream_disc,
};
use top_core::av::audio_digest;
use top_core::ngcd::prelude::*;
use top_core::ngcd::{
    Board, CdSpeed, Input, Ngcd, NgcdOptions, NgcdTimebase, ProtectionMode, ProtectionRules,
};
use top_core::{
    Apply, Event, Exec, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System,
    TableKind, Time,
};

use super::Audio;

pub(super) const USAGE: &str = "top-run --disc IMAGE FIELDS --bios PATH --zoom PATH [--board front|top|late-top|cdz] [--region japan|usa|europe] [--speed native|1.25x|1.5x|2x|4x|8x|max] [--protection off|on] [--input FIELD:PAD:START]... [--trace] [--trace-protection]\n       top-run --ngcd (IMAGE | --empty) FIELDS --bios PATH --zoom PATH [same options]";

struct PadChange {
    field: u64,
    pad: u8,
    start: u8,
}

fn input(arg: &OsStr) -> Option<PadChange> {
    let mut parts = arg.to_str()?.split(':');
    let field = parts.next()?.parse().ok()?;
    let pad = u8::from_str_radix(parts.next()?, 16).ok()?;
    let start = u8::from_str_radix(parts.next()?, 16).ok()?;
    (parts.next().is_none() && start <= 15).then_some(PadChange { field, pad, start })
}

struct Options {
    path: Option<PathBuf>,
    fields: u64,
    request: Request,
    bios: Option<PathBuf>,
    zoom: Option<PathBuf>,
    speed: CdSpeed,
    protection: ProtectionMode,
    allow_unqualified_speed: bool,
    inputs: Vec<PadChange>,
    trace: bool,
    trace_protection: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let image = args.next().ok_or(USAGE)?;
        let path = (image != "--empty").then(|| PathBuf::from(image));
        let fields = args
            .next()
            .and_then(|arg| arg.to_str()?.parse::<u64>().ok())
            .ok_or(USAGE)?;
        if fields.checked_mul(NgcdTimebase::FIELD).is_none() {
            return Err("NGCD field count exceeds the time grid".into());
        }
        let mut request = Request {
            selection: Selection::Image,
            ..Request::default()
        };
        let mut bios = None;
        let mut zoom = None;
        let mut speed = CdSpeed::Native;
        let mut protection = ProtectionMode::Off;
        let mut allow_unqualified_speed = false;
        let mut inputs = Vec::new();
        let mut trace = false;
        let mut trace_protection = false;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--bios") => bios = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
                Some("--zoom") => zoom = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
                Some("--board") => {
                    request.board = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                        Some("front") => Board::Front,
                        Some("top") => Board::EarlyTop,
                        Some("late-top") => Board::LateTop,
                        Some("cdz") => Board::Cdz,
                        _ => return Err(USAGE.into()),
                    });
                }
                Some("--region") => {
                    request.strap = match args.next().as_deref().and_then(|v| v.to_str()) {
                        Some("japan") => Strap::Japan,
                        Some("usa") => Strap::Usa,
                        Some("europe") => Strap::Europe,
                        _ => return Err(USAGE.into()),
                    };
                }
                Some("--speed") => {
                    speed = args
                        .next()
                        .as_deref()
                        .and_then(|v| v.to_str())
                        .and_then(CdSpeed::from_key)
                        .ok_or(USAGE)?;
                }
                Some("--protection") => {
                    protection = args
                        .next()
                        .as_deref()
                        .and_then(|v| v.to_str())
                        .and_then(ProtectionMode::from_key)
                        .ok_or(USAGE)?;
                }
                Some("--allow-unqualified-speed") => allow_unqualified_speed = true,
                Some("--input") => {
                    let change =
                        args.next().as_deref().and_then(input).ok_or(
                            "expected --input FIELD:PAD:START (zero-based field, hex masks)",
                        )?;
                    if change.field >= fields
                        || inputs
                            .last()
                            .is_some_and(|last: &PadChange| last.field >= change.field)
                    {
                        return Err("input fields must increase and fall within the run".into());
                    }
                    inputs.push(change);
                }
                Some("--trace") => trace = true,
                Some("--trace-protection") => {
                    trace = true;
                    trace_protection = true;
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Self {
            path,
            fields,
            request,
            bios,
            zoom,
            speed,
            protection,
            allow_unqualified_speed,
            inputs,
            trace,
            trace_protection,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[allow(clippy::too_many_lines)]
pub(super) fn dispatch(args: impl Iterator<Item = OsString>, explicit: bool) -> Result<(), String> {
    let Options {
        path,
        fields,
        request,
        bios,
        zoom,
        speed,
        protection,
        allow_unqualified_speed,
        inputs,
        trace,
        trace_protection,
    } = Options::parse(args)?;
    let admitted = path
        .as_deref()
        .map(|path| {
            stream_disc(path, &ImportOptions::new(), &StreamOptions::default())
                .map_err(|error| error.to_string())
        })
        .transpose()?;
    let evidence = identify_disc(admitted.as_ref()).map_err(|error| error.to_string())?;
    eprintln!(
        "disc evidence: {:?} {:?}",
        evidence.identification, evidence.diagnostics
    );
    let explicit = explicit
        && match evidence.identification {
            DiscIdentification::Identified(family) => {
                family != DiscFamily::Saturn && !family.is_import_only()
            }
            DiscIdentification::Ambiguous { candidates } => {
                !candidates
                    .iter()
                    .any(|family| family == DiscFamily::Saturn || family.is_import_only())
                    || candidates.contains(DiscFamily::NeoGeoCd)
            }
            _ => true,
        };
    match evidence
        .identification
        .select(explicit.then_some(DiscFamily::NeoGeoCd))
    {
        Some(DiscFamily::NeoGeoCd) => {}
        Some(DiscFamily::Sega) => {
            return Err("Sega disc detected. Use a Mega CD / 32X CD host.".into());
        }
        Some(DiscFamily::Tdo) => {
            return Err("3DO disc detected. 3DO launch is not wired in this host yet.".into());
        }
        Some(family) => {
            return Err(format!(
                "{} disc detected. Select a matching disc host.",
                family.label()
            ));
        }
        None => {
            if let DiscIdentification::Ambiguous { candidates } = evidence.identification {
                let labels = candidates
                    .iter()
                    .map(DiscFamily::label)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!(
                    "Multiple disc-family signatures found ({labels}). Select a family explicitly with --ngcd or another disc host."
                ));
            }
            return Err("Select --ngcd to use the Neo Geo CD player.".into());
        }
    }
    let resolved = load(request, bios.as_deref(), zoom.as_deref())
        .map_err(|error| format!("NGCD firmware: {error:?}"))?;
    let media = admitted
        .as_ref()
        .map(ResidentDisc::ngcd_media)
        .transpose()
        .map_err(|error| error.to_string())?;
    if trace {
        eprintln!(
            "bios system_sha256={} board={:?} speed={} protection={}",
            hex(&resolved.firmware.identity().system_sha256),
            resolved.profile.board,
            speed.label(resolved.profile.board),
            protection.key(),
        );
        if let Some(disc) = &media {
            eprintln!(
                "disc identity={} evidence={} data_user_sha256={} data_raw_sha1={}",
                hex(&disc.identity()),
                hex(&disc.evidence_digest()),
                disc.data_track_user_sha256()
                    .map_or_else(|| "none".into(), |h| hex(&h)),
                disc.data_track_raw_sha1()
                    .map_or_else(|| "none".into(), |h| hex(&h)),
            );
        }
    }
    let inserted = media.as_ref().map(|_| 0);
    let ngcd_options = NgcdOptions {
        speed,
        protection,
        rules: ProtectionRules::builtin(),
    };
    let mut system = if allow_unqualified_speed {
        System::ngcd_boot_unqualified_speed_probe(
            resolved.profile,
            resolved.firmware,
            None,
            NonZeroU64::MIN,
            media.into_iter().collect(),
            inserted,
            ngcd_options,
        )
        .map_err(|error| format!("NGCD boot: {error:?}"))?
    } else {
        System::ngcd_boot_with_options(
            resolved.profile,
            resolved.firmware,
            None,
            NonZeroU64::MIN,
            media.into_iter().collect(),
            inserted,
            ngcd_options,
        )
        .map_err(|error| format!("NGCD boot: {error}"))?
    };
    if trace {
        let mut exec = Inspect::trace(
            Trace {
                log_protection: trace_protection,
                ..Trace::default()
            },
            TableKind::Fast,
        );
        let result = run(&mut system, &mut exec, fields, inputs);
        let user = exec.obs.user_entry.map(|tick| tick / NgcdTimebase::FIELD);
        let trace = &exec.obs;
        let status = system.ngcd_protection_status();
        eprintln!(
            "USER field={user:?}, decoded sectors={}, last LBA={:?}, PCM bank changes after USER={}, rejected DMAs={}, protection_fired=0x{:02x}, evidence_unavailable=0x{:02x}",
            trace.sectors,
            trace.last_lba,
            trace.pcm_changes,
            trace.rejected,
            status.fired_reasons,
            status.unavailable_layers,
        );
        if let Some(sub) = status.last_substitution {
            eprintln!("last substitution: {sub:?}");
        }
        if let Some(unavail) = status.last_evidence_unavailable {
            eprintln!("last evidence unavailable: {unavail:?}");
        }
        if let Some(event) = trace.first_rejection {
            eprintln!("{event:?}");
        }
        result
    } else {
        run(&mut system, &mut Play, fields, inputs)
    }
}

fn run<X: Exec>(
    system: &mut System<Ngcd>,
    exec: &mut X,
    fields: u64,
    inputs: Vec<PadChange>,
) -> Result<(), String>
where
    X::Obs: Rewind,
    <X::Obs as Observer>::Reason: std::fmt::Debug,
{
    let mut slot = system.slot();
    let mut inputs = inputs.into_iter().peekable();
    let mut audio = Audio::default();
    for field in 0..fields {
        if inputs.peek().is_some_and(|change| change.field == field) {
            let change = inputs.next().unwrap();
            let at = Time::ngcd(field * NgcdTimebase::FIELD);
            for input in [
                Input::Pad {
                    port: 0,
                    pressed: change.pad,
                },
                Input::StartSelect(change.start),
            ] {
                system
                    .submit_ngcd(at, input)
                    .map_err(|error| format!("field {field}: {error:?}"))?;
            }
        }
        let target = Time::ngcd((field + 1) * NgcdTimebase::FIELD);
        audio.frames.clear();
        let outcome = system.run_ngcd_with_audio(exec, target, &mut slot, &mut audio);
        if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
            return Err(format!("field {field}: {outcome:?}"));
        }
        let video = system.ngcd_video().digest();
        let pcm = audio_digest(audio.first, &audio.frames).ok_or("PCM field is too large")?;
        println!("{field} video={video:016x} audio={pcm:016x}");
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Trace {
    log_protection: bool,
    decoder_ar: u8,
    last_resp: [u8; 10],
    user_entry: Option<u64>,
    sectors: u64,
    last_lba: Option<u32>,
    pcm_bank: u8,
    pcm_changes: u64,
    rejected: u64,
    first_rejection: Option<Event>,
}

impl Observer for Trace {
    type Reason = core::convert::Infallible;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, _: u8, event: &Event) {
        match event {
            Event::NgcdSector { at, lba } => {
                self.sectors += 1;
                self.last_lba = Some(*lba);
                if self.log_protection && self.sectors <= 200 {
                    eprintln!(
                        "[f={}] sector lba={lba} (n={})",
                        at / NgcdTimebase::FIELD,
                        self.sectors
                    );
                }
            }
            Event::NgcdResponse { at, packet } if self.log_protection => {
                if *packet != self.last_resp && matches!(packet[1], 2 | 4 | 5 | 7) {
                    eprintln!("[f={}] resp={packet:02x?}", at / NgcdTimebase::FIELD);
                    self.last_resp = *packet;
                }
            }
            Event::NgcdProtectionSubstitution {
                at,
                reason,
                lba,
                request,
                ..
            } if self.log_protection => {
                eprintln!(
                    "[f={}] SUBSTITUTION {reason:?} lba={lba} req=0x{request:02x}",
                    at / NgcdTimebase::FIELD,
                );
            }
            Event::NgcdProtectionEvidenceUnavailable {
                at,
                layer,
                lba,
                query,
                ..
            } if self.log_protection => {
                eprintln!(
                    "[f={}] EVIDENCE_UNAVAILABLE {layer:?} lba={lba} query=0x{query:02x}",
                    at / NgcdTimebase::FIELD,
                );
            }
            Event::Cycle {
                addr: 0xff_0101,
                kind,
                data,
                ..
            } if self.log_protection && kind.is_write() => {
                self.decoder_ar = data.to_le_bytes()[0] & 0xf;
            }
            Event::Cycle {
                addr: 0xff_0103,
                kind,
                data,
                effect,
                ..
            } if self.log_protection && kind.is_write() => {
                let ar = self.decoder_ar;
                if ar != 0 {
                    self.decoder_ar = ar % 15 + 1;
                }
                if matches!(ar, 10 | 11 | 15) {
                    eprintln!(
                        "[f={}] DEC_W ar={ar} val=0x{:02x}",
                        effect / NgcdTimebase::FIELD,
                        data.to_le_bytes()[0]
                    );
                }
            }
            Event::Cycle {
                addr: 0xff_01a2 | 0xff_01a3,
                kind,
                data,
                effect,
                ..
            } if kind.is_write() => {
                let bank = data.to_le_bytes()[0] & 1;
                if self.user_entry.is_some_and(|at| *effect >= at) && self.pcm_bank != bank {
                    self.pcm_changes += 1;
                }
                self.pcm_bank = bank;
            }
            Event::NgcdDmaRejected { .. } => {
                self.rejected += 1;
                self.first_rejection.get_or_insert(*event);
            }
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn {
            master: 0,
            pc: 0x122,
            at,
        } = *event
        {
            self.user_entry.get_or_insert(at);
        }
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = Self;

    fn mark(&mut self) -> Self::Mark {
        *self
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        *self = *mark;
    }
}
