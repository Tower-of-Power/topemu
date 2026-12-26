// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use top_music::{
    ENGINE, FmInstrument, GB_DEFAULT_WAVE, GbInstrument, Id, Instrument, LynxInstrument, Operator,
    PsgInstrument, RenderProfile, RhythmInstrument, Row, SCHEMA, Song, Subsong, System,
    TiaInstrument, Ym2413Instrument, format,
};

pub(super) const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(15);

pub(super) fn blank(rows: usize) -> Song {
    blank_for(
        rows,
        System::Md,
        RenderProfile::Ntsc,
        top_music::Expansion::None,
    )
}

pub(super) fn blank_for(
    rows: usize,
    target: System,
    render_profile: RenderProfile,
    expansion: top_music::Expansion,
) -> Song {
    let operator = Operator {
        detune: 0,
        multiplier: 1,
        tl: 127,
        rate_scale: 0,
        attack: 31,
        am: false,
        decay: 4,
        sustain_rate: 0,
        sustain_level: 2,
        release: 8,
        ssg_eg: 0,
    };
    let channels = top_music::Layout { target, expansion }
        .channel_names()
        .len();
    let mut song = Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile,
        target,
        expansion,
        pwm_rate: None,
        instruments: [
            (
                Id(0),
                Instrument::Fm(FmInstrument {
                    algorithm: 7,
                    feedback: 0,
                    ams: 0,
                    fms: 0,
                    operators: [
                        operator,
                        operator,
                        operator,
                        Operator { tl: 12, ..operator },
                    ],
                    macros: BTreeMap::new(),
                }),
            ),
            (
                Id(1),
                Instrument::Psg(PsgInstrument {
                    volume: 12,
                    macros: BTreeMap::new(),
                }),
            ),
        ]
        .into(),
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed: 6,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); channels]],
            patterns: (0..channels)
                .map(|_| [(Id(0), vec![Row::default(); rows])].into())
                .collect(),
        }],
        ext: std::iter::empty().collect(),
    };
    if matches!(target, System::A2600 | System::A7800) {
        song.instruments = tia_starter_instruments();
        if target == System::A7800 {
            for (id, waveform) in [(3, 10), (4, 8)] {
                song.instruments.insert(
                    Id(id),
                    Instrument::Pokey(top_music::PokeyInstrument {
                        waveform,
                        volume: 12,
                        macros: BTreeMap::new(),
                    }),
                );
            }
        }
    } else if target == System::Lynx {
        song.instruments = lynx_starter_instruments();
    } else if target == System::Gb {
        song.instruments = gb_starter_instruments();
    } else if !matches!(target, System::Md | System::Ngcd | System::NeoGeo) {
        song.instruments.remove(&Id(0));
        if target.has_opll() {
            song.instruments.insert(
                Id(0),
                Instrument::Ym2413(Ym2413Instrument {
                    preset: 1,
                    volume: 12,
                    custom: None,
                }),
            );
        }
        if target == System::SmsFmRhythm {
            song.instruments
                .insert(Id(2), Instrument::Rhythm(RhythmInstrument { volume: 12 }));
        }
    }
    song
}

fn tia_starter_instruments() -> BTreeMap<Id, Instrument> {
    // Divide by six reaches the middle octaves, polynomial 9 is noise and
    // waveform 6 (divide by 31) reaches the bass.
    [(12, 12), (8, 10), (6, 12)]
        .into_iter()
        .zip(0..)
        .map(|((waveform, volume), id)| {
            (
                Id(id),
                Instrument::Tia(TiaInstrument {
                    waveform,
                    volume,
                    macros: BTreeMap::new(),
                }),
            )
        })
        .collect()
}

fn lynx_starter_instruments() -> BTreeMap<Id, Instrument> {
    // Starter Mikey LFSR patches: 50% square, 33% pulse, integrated
    // triangle, and long-cycle noise.
    [
        (0x001, 0x000, false, 96),
        (0x003, 0x000, false, 96),
        (0x008, 0x000, true, 30),
        (0x181, 0x001, false, 72),
    ]
    .into_iter()
    .zip(0..)
    .map(|((feedback, shift_init, integrate, volume), id)| {
        (
            Id(id),
            Instrument::Lynx(LynxInstrument {
                feedback,
                shift_init,
                integrate,
                volume,
                pan: 0xff,
                macros: BTreeMap::new(),
            }),
        )
    })
    .collect()
}

fn gb_starter_instruments() -> BTreeMap<Id, Instrument> {
    [
        (0, 2, 12, 0, None),
        (1, 0, 14, 0, Some(GB_DEFAULT_WAVE)),
        (2, 0, 12, 2, None),
    ]
    .into_iter()
    .map(|(id, duty, volume, env_pace, wave)| {
        (
            Id(id),
            Instrument::Gb(GbInstrument {
                duty,
                volume,
                env_pace,
                env_up: false,
                length: None,
                sweep: 0,
                noise_short: false,
                wave,
                macros: BTreeMap::new(),
            }),
        )
    })
    .collect()
}

pub(super) struct Project {
    pub song: Song,
    pub path: Option<PathBuf>,
    unsaved_backup: PathBuf,
    pub dirty: bool,
    autosaved: bool,
    pub deadline: Option<Instant>,
}

impl Project {
    pub fn new(unsaved_backup: PathBuf) -> Self {
        Self {
            song: blank(64),
            path: None,
            unsaved_backup,
            dirty: false,
            autosaved: false,
            deadline: None,
        }
    }

    pub fn replace(&mut self, song: Song, path: Option<PathBuf>, restored: bool, now: Instant) {
        self.song = song;
        self.path = path;
        self.dirty = restored;
        self.autosaved = restored;
        self.deadline = restored.then_some(now + AUTOSAVE_INTERVAL);
    }

    pub fn changed(&mut self, now: Instant) {
        self.dirty = true;
        self.autosaved = false;
        self.deadline.get_or_insert(now + AUTOSAVE_INTERVAL);
    }

    pub fn backup(&self, path: Option<&Path>) -> PathBuf {
        path.map_or_else(
            || self.unsaved_backup.clone(),
            |path| {
                let canonical = path.canonicalize().unwrap_or_else(|_| {
                    let parent = path
                        .parent()
                        .filter(|dir| !dir.as_os_str().is_empty())
                        .unwrap_or_else(|| Path::new("."));
                    let directory = parent
                        .canonicalize()
                        .or_else(|_| std::path::absolute(parent));
                    path.file_name()
                        .and_then(|name| directory.ok().map(|dir| dir.join(name)))
                        .unwrap_or_else(|| path.to_owned())
                });
                let key = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
                self.unsaved_backup
                    .with_file_name(format!("{key:x}.topsong.autosave"))
            },
        )
    }

    pub fn recovery_path(&self, path: Option<&Path>) -> PathBuf {
        let backup = self.backup(path);
        if let Some(path) = path
            && !backup.is_file()
        {
            let legacy = legacy_backup(path);
            if legacy.is_file() {
                return legacy;
            }
        }
        backup
    }

    pub fn autosave(&mut self, now: Instant, force: bool) -> io::Result<()> {
        if self.autosaved || !self.dirty || !(force || self.deadline.is_some_and(|at| now >= at)) {
            return Ok(());
        }
        self.deadline = Some(now + AUTOSAVE_INTERVAL);
        let path = self.backup(self.path.as_deref());
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        format::save_song(&path, &self.song).map_err(io::Error::other)?;
        self.autosaved = true;
        self.deadline = None;
        Ok(())
    }

    pub fn save(&mut self, path: PathBuf) -> io::Result<Option<io::Error>> {
        format::save_song(&path, &self.song).map_err(io::Error::other)?;
        let previous_backup = self.backup(self.path.as_deref());
        let previous_path = self.path.clone();
        self.path = Some(path);
        self.clean();
        let current_backup = self.backup(self.path.as_deref());
        let previous = remove_backup(&previous_backup);
        let current = if current_backup == previous_backup {
            Ok(())
        } else {
            remove_backup(&current_backup)
        };
        let legacy = [previous_path.as_deref(), self.path.as_deref()]
            .into_iter()
            .flatten()
            .map(legacy_backup)
            .map(|path| remove_backup(&path))
            .find_map(Result::err);
        Ok(previous.and(current).err().or(legacy))
    }

    pub fn clean(&mut self) {
        self.dirty = false;
        self.autosaved = false;
        self.deadline = None;
    }
}

fn legacy_backup(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".autosave");
    PathBuf::from(name)
}

pub(super) fn remove_backup(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
