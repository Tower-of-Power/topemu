// SPDX-License-Identifier: MPL-2.0
//! Ordinal tables as data: which function of a system library an ordinal names.
//!
//! Images link by ordinal only, so a trace or a census that prints "library X, ordinal 412"
//! needs a table to say what that is. The tables are data, not behaviour: they come from the
//! frozen definition files of the development kit and from the export counts of a system
//! image (plan tickets R-05 and E-15). **They are empty today**: neither source was available
//! to the session that wrote this file (U-5390), and no entry is invented.

/// One ordinal of one library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OrdinalName {
    /// The ordinal, counted from 1.
    pub ordinal: u32,
    /// The exported name as the definition file gives it.
    pub name: &'static str,
}

/// The ordinals of one system library, sorted by ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OrdinalTable {
    /// File name of the library without bracket and extension, upper case.
    pub stem: &'static str,
    /// Third UID of the library, as import names carry it.
    pub uid3: u32,
    /// Number of exports of the library in the system image the table was checked against.
    pub export_count: u32,
    pub names: &'static [OrdinalName],
}

impl OrdinalTable {
    /// The name of `ordinal`, when the table has it.
    #[must_use]
    pub fn name_of(&self, ordinal: u32) -> Option<&'static str> {
        let index = self
            .names
            .binary_search_by_key(&ordinal, |entry| entry.ordinal)
            .ok()?;
        self.names.get(index).map(|entry| entry.name)
    }
}

/// Every table this build knows. Empty until the data exists (module header).
pub const SYSTEM_TABLES: &[OrdinalTable] = &[];

/// The table of the library whose third UID is `uid3`.
#[must_use]
pub fn table_for(uid3: u32) -> Option<&'static OrdinalTable> {
    SYSTEM_TABLES.iter().find(|table| table.uid3 == uid3)
}

/// One import of one image, as the census records it (plan ticket E-12): the third UID of
/// the library, when its name carries one, and the ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImportUse {
    pub uid3: Option<u32>,
    pub ordinal: u32,
}
