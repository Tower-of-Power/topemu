// SPDX-License-Identifier: MPL-2.0
//! The files of a title and the structures a loader fills.
//!
//! A title is a directory (developer guide §11.3) with, at least, a module binary and a
//! module information file; usually resource files and a signature file; and a `udata`
//! subdirectory for save data. The importer (plan D10, ticket L-01) turns that directory
//! into one package with a manifest of hashes.
//!
//! Entry (public BREW documentation, recalled): the loader calls the first function of the
//! module image with the shell interface and a helper table and receives an `IModule`.
//! Nothing in this file performs that call.

/// What a file of a title is, by its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// The native code image (`.mod`).
    Module,
    /// The module information file (`.mif`): classes, names, privileges.
    Info,
    /// A resource file (`.bar`): strings, images, binary objects by identifier.
    Resource,
    /// The signature file (`.sig`); recorded by hash, never interpreted (U-5412).
    Signature,
    /// Any other file the game ships and opens by name.
    Data,
    /// A file under the save-data directory.
    Save,
}

impl FileKind {
    /// Classify by extension, compared without regard to ASCII case. A file under the save
    /// directory is classified by the importer, not here.
    #[must_use]
    pub fn from_extension(extension: &str) -> Self {
        if extension.eq_ignore_ascii_case("mod") {
            Self::Module
        } else if extension.eq_ignore_ascii_case("mif") {
            Self::Info
        } else if extension.eq_ignore_ascii_case("bar") {
            Self::Resource
        } else if extension.eq_ignore_ascii_case("sig") {
            Self::Signature
        } else {
            Self::Data
        }
    }
}

/// The form of a module image (U-5410).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModuleForm {
    /// A flat, position-independent image whose first instruction is the load function.
    /// This is the form the public documentation describes for the vendor compiler.
    Flat,
    /// An image followed or preceded by relocation data, as a later converter tool is
    /// documented to produce. Its layout is not sourced; a loader must refuse it until
    /// ticket R-09 settles it.
    Relocatable,
}

/// A module image as placed in guest memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadedModule {
    pub form: ModuleForm,
    /// Guest address of the first byte, which is also the entry of the load function for
    /// [`ModuleForm::Flat`].
    pub base: u32,
    /// Size of the image in bytes; it counts against the heap limit (crate header, quirk 2).
    pub len: u32,
    /// Whether the entry is Thumb code (U-5400). `false` until proven otherwise per title.
    pub thumb_entry: bool,
}

/// Why a module cannot be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadError {
    /// The image is empty.
    Empty,
    /// The image is larger than the heap can hold.
    TooLarge,
    /// The image form is [`ModuleForm::Relocatable`], whose layout is not sourced (U-5410).
    FormNotSourced,
}

/// Check the size rule of quirk 2 for a flat image of `len` bytes.
///
/// # Errors
/// [`LoadError::Empty`] for a zero-length image; [`LoadError::TooLarge`] when the image
/// alone would fill the heap.
pub const fn check_flat_size(len: u32) -> Result<(), LoadError> {
    if len == 0 {
        Err(LoadError::Empty)
    } else if len >= crate::limits::HEAP_BYTES {
        Err(LoadError::TooLarge)
    } else {
        Ok(())
    }
}

/// Privileges a module information file can grant, as the public editor guide names them
/// (recalled). The bit positions in the file are U-5411; these are our own flag values.
pub mod privilege {
    pub const FILE: u16 = 1 << 0;
    pub const NETWORK: u16 = 1 << 1;
    pub const WEB: u16 = 1 << 2;
    pub const TELEPHONY: u16 = 1 << 3;
    pub const POSITION: u16 = 1 << 4;
    pub const SHARED_WRITE: u16 = 1 << 5;
    pub const DOWNLOAD: u16 = 1 << 6;
    pub const ALL: u16 = 1 << 7;
}

/// One applet declared by a module information file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AppletInfo {
    /// The 32-bit class identifier the shell passes to `IModule::CreateInstance`.
    pub class_id: u32,
    /// Flags of [`privilege`].
    pub privileges: u16,
    /// Whether the applet is hidden from the application list.
    pub hidden: bool,
}

/// Why a module information file was not parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InfoError {
    /// The byte layout of the file is not sourced (U-5411).
    LayoutNotSourced,
}

/// Parse a module information file.
///
/// # Errors
/// Always [`InfoError::LayoutNotSourced`]: the layout is U-5411 and nothing is guessed.
pub const fn parse_info(_bytes: &[u8]) -> Result<AppletInfo, InfoError> {
    Err(InfoError::LayoutNotSourced)
}
