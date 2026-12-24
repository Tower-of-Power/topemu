// SPDX-License-Identifier: MPL-2.0
use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use top_content::{Family, Source, snes::SnesXbandFingerprints};
use top_runtime::{config::Config, input::InputProvider};
use top_ui::{
    game_list::{GameId, LastPlayed},
    xband::{Answer, Candidate, Console, Picker, Validation},
};

use super::{Desktop, FileChoice, Window, choose_rom};

const PREFERENCE: &str = "xband_game";

#[derive(Deserialize, Serialize)]
struct SavedSource {
    path: PathBuf,
    member: Option<(usize, String)>,
}

impl SavedSource {
    fn source(self) -> Source {
        match self.member {
            Some((index, name)) => Source::archive_member(self.path, index, name),
            None => Source::file(self.path),
        }
    }

    fn from_source(source: &Source) -> Self {
        Self {
            path: source.path.clone(),
            member: source
                .member
                .as_ref()
                .map(|member| (member.index(), member.name().to_owned())),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Remembered {
    #[serde(flatten)]
    game: SavedSource,
    modem: SavedSource,
    last_launch: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<String>,
}

impl Remembered {
    fn family(&self) -> Family {
        match self.family.as_deref() {
            Some("snes") => Family::Snes,
            _ => Family::MegaDrive,
        }
    }
}

pub(super) fn recent(config: &Config) -> impl Iterator<Item = (Source, Family, LastPlayed)> + '_ {
    config
        .extra
        .get(PREFERENCE)
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|table| table.values())
        .filter_map(|value| {
            let entry: Remembered = value.clone().try_into().ok()?;
            let family = entry.family();
            let seconds = entry.last_launch?;
            let time = UNIX_EPOCH.checked_add(Duration::from_secs(seconds))?;
            let date = super::slots::timestamp(time);
            Some((
                entry.modem.source(),
                family,
                LastPlayed {
                    unix_seconds: i64::try_from(seconds).ok()?,
                    label: date.split_whitespace().next()?.to_owned(),
                },
            ))
        })
}

pub(super) fn remembered(config: &Config, key: &str) -> Option<Source> {
    let entry = config.extra.get(PREFERENCE)?.get(key)?.clone();
    let saved: Remembered = entry.try_into().ok()?;
    // A disconnected or moved file should not displace a usable library row.
    saved.game.path.is_file().then(|| saved.game.source())
}

fn remember(
    config: &mut Config,
    key: &str,
    family: Family,
    modem: &Source,
    game: &Source,
) -> io::Result<bool> {
    let value = toml::Value::try_from(Remembered {
        game: SavedSource::from_source(game),
        modem: SavedSource::from_source(modem),
        last_launch: Some(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        ),
        family: (family == Family::Snes).then(|| String::from("snes")),
    })
    .map_err(io::Error::other)?;
    let table = config
        .extra
        .entry(PREFERENCE)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let table = table
        .as_table_mut()
        .ok_or_else(|| io::Error::other("XBAND game preferences must be a table."))?;
    if table.get(key) == Some(&value) {
        return Ok(false);
    }
    table.insert(key.to_owned(), value);
    Ok(true)
}

/// Clear the Recently played mark of every XBAND game remembered for
/// `modem`. Returns whether the configuration changed.
fn forget_recent(config: &mut Config, modem: &Source) -> bool {
    let mut changed = false;
    if let Some(table) = config
        .extra
        .get_mut(PREFERENCE)
        .and_then(toml::Value::as_table_mut)
    {
        for (_, value) in table {
            if value
                .clone()
                .try_into::<Remembered>()
                .is_ok_and(|entry| entry.modem.source() == *modem)
                && let Some(entry) = value.as_table_mut()
            {
                changed |= entry.remove("last_launch").is_some();
            }
        }
    }
    changed
}

const fn picker_console(family: Family) -> Console {
    match family {
        Family::Snes => Console::Snes,
        _ => Console::MegaDrive,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Row {
    source: Source,
    compatible: bool,
    incompatible_board: Option<String>,
}

struct ValidationWork {
    receive: mpsc::Receiver<io::Result<(Source, bool)>>,
    source: Source,
    explicit: bool,
    selection: Option<Source>,
}

pub(super) struct Prompt {
    family: Family,
    modem: Source,
    snes_fingerprints: Option<Arc<SnesXbandFingerprints>>,
    sources: Vec<Source>,
    candidates: Vec<Candidate>,
    picker: Picker,
    mounted: Option<Source>,
    extra: Option<Row>,
    rejected_archive: Option<Source>,
    validation: Option<ValidationWork>,
}

impl Prompt {
    fn new(
        family: Family,
        modem: Source,
        snes_fingerprints: Option<Arc<SnesXbandFingerprints>>,
        preferred: Option<Source>,
        mounted: Option<Source>,
        rows: impl IntoIterator<Item = Row>,
    ) -> Self {
        let mut prompt = Self {
            family,
            modem,
            snes_fingerprints,
            sources: Vec::new(),
            candidates: Vec::new(),
            picker: Picker::for_console(picker_console(family)),
            mounted,
            extra: None,
            rejected_archive: None,
            validation: None,
        };
        let preferred = preferred.or_else(|| prompt.mounted.clone());
        prompt.replace_rows(rows, preferred.as_ref());
        prompt
    }

    fn replace_rows(&mut self, rows: impl IntoIterator<Item = Row>, preferred: Option<&Source>) {
        let mut rows: Vec<_> = rows
            .into_iter()
            .filter(|row| self.rejected_archive.as_ref() != Some(&row.source))
            .collect();
        if let Some(extra) = &self.extra
            && !rows.iter().any(|row| row.source == extra.source)
        {
            rows.push(extra.clone());
        }
        rows.sort_by_cached_key(|row| {
            (
                row.incompatible_board.is_some(),
                !row.compatible,
                row.source.title().to_lowercase(),
            )
        });
        let previous = std::mem::take(&mut self.sources);
        self.candidates.clear();
        for row in rows {
            self.push(row);
        }
        if let Some(source) = self.mounted.clone()
            && !self.sources.contains(&source)
        {
            self.push(Row {
                source,
                compatible: false,
                incompatible_board: None,
            });
        }
        let selected =
            preferred.and_then(|source| self.sources.iter().position(|row| row == source));
        if self.sources != previous {
            self.picker.replace_rows(selected);
        }
    }

    fn push(&mut self, row: Row) -> usize {
        let index = self.sources.len();
        self.candidates.push(Candidate {
            title: row.source.title(),
            compatible: row.compatible,
            incompatible_board: row.incompatible_board,
        });
        self.sources.push(row.source);
        index
    }

    fn select(&mut self, source: &Source, compatible: bool) {
        let index = self.record_choice(source, compatible);
        self.picker.select(index);
    }

    fn record_choice(&mut self, source: &Source, compatible: bool) -> usize {
        let row = Row {
            source: source.clone(),
            compatible,
            incompatible_board: None,
        };
        self.extra = Some(row.clone());
        let index = self
            .sources
            .iter()
            .position(|existing| existing == source)
            .unwrap_or_else(|| self.push(row));
        self.candidates[index].compatible = compatible;
        self.candidates[index].incompatible_board = None;
        index
    }

    fn selected_source(&self) -> Option<&Source> {
        // Rows are sorted with compatible games first, matching Picker's default.
        self.sources.get(self.picker.selected().unwrap_or(0))
    }

    fn validate(&mut self, source: Source, explicit: bool) -> io::Result<()> {
        let (send, receive) = mpsc::channel();
        let input = source.clone();
        let family = self.family;
        let snes_fingerprints = self.snes_fingerprints.clone();
        thread::Builder::new()
            .name("XBAND game validation".into())
            .spawn(move || {
                let result = if family == Family::Snes {
                    top_content::snes::read_snes_xband_game(&input).map(|(_, source, resolved)| {
                        let compatible = top_content::snes::snes_xband_fingerprint_for_mapper(
                            &resolved.rom,
                            resolved.board.mapper,
                        )
                        .is_some_and(|fp| {
                            snes_fingerprints
                                .as_ref()
                                .is_some_and(|table| table.contains(fp))
                        });
                        (source, compatible)
                    })
                } else {
                    top_content::read_xband_game(&input).map(|(_, source, image)| {
                        let compatible = image
                            .header()
                            .is_some_and(|header| top_content::xband_compatible(header.bytes()));
                        (source, compatible)
                    })
                };
                let _ = send.send(result);
            })?;
        self.picker.validation = Some(Validation::Checking);
        self.validation = Some(ValidationWork {
            receive,
            source,
            explicit,
            selection: self.selected_source().cloned(),
        });
        Ok(())
    }

    fn poll_validation(&mut self) -> bool {
        let Some(work) = &self.validation else {
            return false;
        };
        let result = match work.receive.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(io::Error::other("Could not check the selected cartridge."))
            }
        };
        let work = self.validation.take().expect("polled work");
        self.picker.validation = None;
        match result {
            Ok((source, compatible)) => {
                let keep_selection =
                    !work.explicit && self.selected_source() != work.selection.as_ref();
                let index = self.record_choice(&source, compatible);
                if !keep_selection {
                    if work.explicit {
                        self.picker.select(index);
                    } else {
                        self.picker.select_keeping_search(index);
                    }
                }
            }
            Err(error) if work.explicit => {
                self.picker.validation = Some(Validation::Refused(error.to_string()));
            }
            Err(_) => {
                self.rejected_archive = Some(work.source.clone());
                if let Some(index) = self
                    .sources
                    .iter()
                    .position(|source| *source == work.source)
                {
                    self.sources.remove(index);
                    self.candidates.remove(index);
                    let selected = self.picker.selected().and_then(|selected| {
                        (selected != index).then_some(selected - usize::from(selected > index))
                    });
                    self.picker.replace_rows(selected);
                }
            }
        }
        true
    }

    pub(super) fn show(&mut self, ui: &top_ui::Ui) -> Option<Answer> {
        let installed = self
            .mounted
            .as_ref()
            .and_then(|source| self.sources.iter().position(|row| row == source));
        self.picker.show(ui, &self.candidates, installed)
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn open_xband_picker(
        &mut self,
        family: Family,
        modem: Source,
        key: &str,
        snes_fingerprints: Option<Arc<SnesXbandFingerprints>>,
        mounted: Option<Source>,
    ) {
        let preferred = if mounted.is_none() {
            remembered(&self.config.settings, key)
        } else {
            None
        };
        let rows = self.xband_rows(family, snes_fingerprints.as_deref());
        let mut prompt = Prompt::new(family, modem, snes_fingerprints, None, mounted, rows);
        if let Some(source) = preferred {
            if source.member.is_some() {
                if let Err(error) = prompt.validate(source, false) {
                    self.report(error);
                }
            } else if let Some(index) = prompt.sources.iter().position(|row| row == &source) {
                if prompt.candidates[index].incompatible_board.is_none() {
                    let compatible = prompt.candidates[index].compatible;
                    prompt.select(&source, compatible);
                }
            } else {
                prompt.select(&source, false);
            }
        }
        self.xband_prompt = Some(prompt);
    }

    pub(super) fn refresh_xband_picker(&mut self) {
        if let Some(mut prompt) = self.xband_prompt.take() {
            let selected = prompt
                .picker
                .selected()
                .and_then(|index| prompt.sources.get(index))
                .cloned();
            let rows = self.xband_rows(prompt.family, prompt.snes_fingerprints.as_deref());
            prompt.replace_rows(rows, selected.as_ref());
            self.xband_prompt = Some(prompt);
        }
    }

    fn xband_rows(
        &mut self,
        family: Family,
        snes_fingerprints: Option<&SnesXbandFingerprints>,
    ) -> Vec<Row> {
        if family == Family::Snes {
            let snes_rows: Vec<_> = self
                .library
                .listed()
                .into_iter()
                .filter(|(_, row)| row.family == Some(Family::Snes) && !row.details.xband)
                .map(|(_, row)| {
                    (
                        row.source.clone(),
                        row.snes_xband_fingerprint,
                        row.snes_xband_incompatible_board.clone(),
                    )
                })
                .collect();
            let matched = snes_fingerprints.map(|table| {
                table.match_candidates(
                    snes_rows
                        .iter()
                        .filter(|(_, _, incompatible)| incompatible.is_none())
                        .filter_map(|(_, fp, _)| *fp),
                )
            });
            return snes_rows
                .into_iter()
                .map(|(source, fp, incompatible_board)| {
                    let compatible = incompatible_board.is_none()
                        && fp.is_some_and(|fp| {
                            matched.as_ref().is_some_and(|set| set.contains(&fp))
                        });
                    Row {
                        source,
                        compatible,
                        incompatible_board,
                    }
                })
                .collect();
        }
        self.library
            .listed()
            .into_iter()
            .filter(|(_, row)| {
                row.family == Some(Family::MegaDrive) && !row.pbc && !row.details.xband
            })
            .map(|(_, row)| Row {
                source: row.source.clone(),
                compatible: row.xband_compatible,
                incompatible_board: None,
            })
            .collect()
    }

    pub(super) fn change_xband_game(&mut self) {
        let settings_key = self.settings_window.game().map(str::to_owned);
        if let Some(game) = &self.game
            && let Some(mounted) = &game.xband
            && let Some(modem) = game.locator.file()
            && settings_key.as_deref().is_none_or(|key| key == game.key)
        {
            let (family, modem, key, snes_fingerprints, inserted) = (
                game.family,
                modem.clone(),
                game.key.clone(),
                mounted.snes_fingerprints.clone(),
                mounted.game.clone(),
            );
            self.open_xband_picker(family, modem, &key, snes_fingerprints, Some(inserted));
            return;
        }
        if let Some(key) = settings_key
            && let Some(modem) = self.known.get(&key).cloned()
        {
            self.request_open_source(&modem);
        }
    }

    pub(super) fn finish_xband_picker(
        &mut self,
        answer: Answer,
        window: &Window,
    ) -> io::Result<()> {
        match answer {
            Answer::Start(index) => {
                self.start_xband_choice(index);
                Ok(())
            }
            Answer::Cancel => {
                self.xband_prompt = None;
                self.xband_file_picker = None;
                self.load_trace.finish("xband_picker_cancelled");
                Ok(())
            }
            Answer::ChooseFile => {
                let (send, receive) = mpsc::channel();
                choose_rom(window, move |choice| {
                    let _ = send.send(choice);
                })?;
                self.xband_file_picker = Some(receive);
                Ok(())
            }
        }
    }

    pub(super) fn start_xband_choice(&mut self, index: usize) {
        if let Some(prompt) = &self.xband_prompt
            && prompt.validation.is_none()
            && prompt
                .candidates
                .get(index)
                .is_some_and(|candidate| candidate.incompatible_board.is_none())
            && let Some(game) = prompt.sources.get(index)
            && prompt.mounted.as_ref() != Some(game)
        {
            let (modem, game) = (prompt.modem.clone(), game.clone());
            self.request_xband(&modem, game);
        }
    }

    pub(super) fn poll_xband_file(&mut self) -> bool {
        let updated = self
            .xband_prompt
            .as_mut()
            .is_some_and(Prompt::poll_validation);
        let Some(receiver) = &self.xband_file_picker else {
            return updated;
        };
        let choice: FileChoice = match receiver.try_recv() {
            Ok(choice) => choice,
            Err(mpsc::TryRecvError::Empty) => return updated,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other(
                "The XBAND game file picker closed unexpectedly.",
            )),
        };
        self.xband_file_picker = None;
        match choice {
            Ok(Some(path)) => {
                if let Some(prompt) = &mut self.xband_prompt
                    && let Err(error) = prompt.validate(Source::file(path), true)
                {
                    prompt.picker.validation = Some(Validation::Refused(error.to_string()));
                }
            }
            Ok(None) => (),
            Err(error) => self.report(error),
        }
        true
    }

    pub(super) fn remove_xband_recent(&mut self, id: GameId) {
        let Some(modem) = self
            .library
            .source_of(id)
            .or_else(|| self.recent_xband.get(&id))
        else {
            return;
        };
        forget_recent(&mut self.config.settings, modem);
        self.defer_config_save();
        self.publish_library();
    }

    /// Clear a file's XBAND Recently played mark without publishing the
    /// library, for callers that publish once themselves (UX-A5).
    pub(super) fn forget_xband_recent(&mut self, modem: &Source) {
        if forget_recent(&mut self.config.settings, modem) {
            self.defer_config_save();
        }
    }

    pub(super) fn remember_xband(
        &mut self,
        key: &str,
        family: Family,
        modem: &Source,
        game: &Source,
    ) {
        match remember(&mut self.config.settings, key, family, modem, game) {
            Ok(true) => self.defer_config_save(),
            Ok(false) => (),
            Err(error) => self.report(error),
        }
    }
}

#[cfg(test)]
mod tests;
