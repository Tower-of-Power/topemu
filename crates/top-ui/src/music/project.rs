// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use top_music::{
    ENGINE, FmInstrument, Id, Instrument, Operator, PsgInstrument, RenderProfile, Row, SCHEMA,
    Song, Subsong, System, format,
};

pub(super) const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(15);

pub(super) fn blank(rows: usize) -> Song {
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
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: RenderProfile::Ntsc,
        target: System::Md,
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
            orders: vec![[Id(0); top_music::CHANNELS]],
            patterns: std::array::from_fn(|_| [(Id(0), vec![Row::default(); rows])].into()),
        }],
        ext: std::iter::empty().collect(),
    }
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
                let mut name = path.as_os_str().to_owned();
                name.push(".autosave");
                PathBuf::from(name)
            },
        )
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

    pub fn save(&mut self, path: PathBuf) -> io::Result<()> {
        format::save_song(&path, &self.song).map_err(io::Error::other)?;
        let previous_backup = self.backup(self.path.as_deref());
        self.path = Some(path);
        self.dirty = false;
        self.autosaved = false;
        self.deadline = None;
        remove_backup(&previous_backup)?;
        remove_backup(&self.backup(self.path.as_deref()))
    }
}

pub(super) fn remove_backup(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
