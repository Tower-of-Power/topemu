// SPDX-License-Identifier: MPL-2.0
//! Desktop storage for the existing per-game layers. Keep the runtime's
//! in-memory representation and the single-file API used by other hosts.
use super::unreadable;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::PathBuf,
};
use toml_edit::{DocumentMut, Item, Table};

const LAYERS: [(&str, &str); 5] = [
    ("game_options", "options"),
    ("game_boards", "board"),
    ("game_bindings", "bindings"),
    ("game_sms_bindings", "sms_bindings"),
    ("game_gg_bindings", "gg_bindings"),
];

fn content_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[derive(Clone)]
pub(super) struct GameDocuments {
    directory: PathBuf,
    documents: BTreeMap<String, DocumentMut>,
    names: BTreeMap<String, String>,
}

impl GameDocuments {
    pub fn load(directory: PathBuf, combined: &mut DocumentMut) -> io::Result<(Self, bool)> {
        fs::create_dir_all(&directory)?;
        let split_needed = LAYERS.iter().any(|(global, _)| {
            combined
                .get(global)
                .and_then(Item::as_table_like)
                .is_some_and(|t| t.iter().any(|(k, _)| content_key(k)))
        });
        let mut documents = BTreeMap::new();
        let mut names = BTreeMap::new();
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().is_none_or(|s| s != "toml") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let source = fs::read_to_string(&path)?;
            let doc: DocumentMut = source.parse().map_err(|error: toml_edit::TomlError| {
                unreadable(&source, error.span(), error.message())
            })?;
            let Some(key) = doc
                .get("sha256")
                .and_then(Item::as_str)
                .filter(|key| content_key(key))
            else {
                continue;
            };
            if names.insert(key.to_owned(), name.to_owned()).is_some() {
                return Err(io::Error::other(format!(
                    "Duplicate game preferences for {key} in {}",
                    directory.display()
                )));
            }
            for (global, local) in LAYERS {
                if let Some(item) = doc.get(local) {
                    let table = combined
                        .entry(global)
                        .or_insert(Item::Table(Table::new()))
                        .as_table_like_mut()
                        .ok_or(io::ErrorKind::InvalidData)?;
                    table.insert(key, item.clone());
                }
            }
            documents.insert(key.to_owned(), doc);
        }
        Ok((
            Self {
                directory,
                documents,
                names,
            },
            split_needed,
        ))
    }

    pub fn name(&mut self, key: &str, name: &str) -> io::Result<()> {
        if !content_key(key)
            || name.is_empty()
            || name.contains(['/', '\\', ':'])
            || name == "."
            || name == ".."
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid game filename",
            ));
        }
        if self.names.get(key).is_some_and(|prior| prior == name) {
            return Ok(());
        }
        let target = self.directory.join(format!("{name}.toml"));
        if target.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", target.display()),
            ));
        }
        if let Some(previous) = self.names.get(key)
            && self.documents.contains_key(key)
        {
            fs::rename(self.directory.join(format!("{previous}.toml")), &target)?;
        }
        self.names.insert(key.to_owned(), name.to_owned());
        Ok(())
    }

    /// Build write images without touching the filesystem. The config worker
    /// commits them before the global file, away from the desktop frame loop.
    pub fn prepare(&mut self, global_doc: &mut DocumentMut) -> Vec<(PathBuf, Vec<u8>)> {
        let mut writes = Vec::new();
        let mut keys: BTreeSet<_> = self.documents.keys().cloned().collect();
        for (global, _) in LAYERS {
            if let Some(layer) = global_doc.get(global).and_then(Item::as_table_like) {
                keys.extend(
                    layer
                        .iter()
                        .filter(|(k, _)| content_key(k))
                        .map(|(k, _)| k.to_owned()),
                );
            }
        }
        for key in keys {
            let mut doc = self.documents.get(&key).cloned().unwrap_or_default();
            for (global, local) in LAYERS {
                let item = global_doc
                    .get_mut(global)
                    .and_then(Item::as_table_like_mut)
                    .and_then(|layer| layer.remove(&key));
                if let Some(item) = item {
                    doc.insert(local, item);
                } else {
                    doc.remove(local);
                }
            }
            doc["sha256"] = toml_edit::value(&key);
            let name = self.names.entry(key.clone()).or_insert_with(|| key.clone());
            let text = doc.to_string();
            if self
                .documents
                .get(&key)
                .is_none_or(|old| old.to_string() != text)
            {
                writes.push((
                    self.directory.join(format!("{name}.toml")),
                    text.into_bytes(),
                ));
                self.documents.insert(key, doc);
            }
        }
        for (global, _) in LAYERS {
            if global_doc
                .get(global)
                .and_then(Item::as_table_like)
                .is_some_and(toml_edit::TableLike::is_empty)
            {
                global_doc.remove(global);
            }
        }
        writes
    }
}
