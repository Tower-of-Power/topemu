// SPDX-License-Identifier: MPL-2.0
//! The interfaces the console supports, from appendix A of the developer guide: each
//! interface of the BREW 4.0 list with the platform holder's flag (required on the console,
//! not supported, optional, or undecided in that revision of the guide).
//!
//! This is the denominator of phase BI of the plan. Which of these real titles import is a
//! separate question (ticket R-22); method order and class identifiers are U-5420. One row
//! of the appendix that names a content file type instead of an interface is left out.

/// The platform holder's flag for an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Support {
    /// Present on the console.
    Yes,
    /// Not supported on the console.
    No,
    /// Optional.
    Optional,
    /// Printed as "yes / to be decided" in the revision of the guide that was read.
    Undecided,
}

/// Category headings of the appendix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    /// Abstract base classes.
    Base,
    /// Address book and call history.
    AddressBook,
    /// Application services.
    AppServices,
    /// Backlight.
    Backlight,
    /// Battery.
    Battery,
    /// User interface controls.
    Controls,
    /// Database.
    Database,
    /// Diagnostics and serial input and output.
    Diagnostics,
    /// Display.
    Display,
    /// Download.
    Download,
    /// Files.
    File,
    /// Flip.
    Flip,
    /// Image viewers and decoders.
    Image,
    /// Location-based services.
    Location,
    /// Memory management.
    Memory,
    /// Multimedia.
    Multimedia,
    /// Network.
    Network,
    /// Resource management.
    Resource,
    /// Security.
    Security,
    /// Telephony and short messages.
    Telephony,
    /// Web.
    Web,
}

/// One row of the appendix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub category: Category,
    pub name: &'static str,
    pub support: Support,
}

const fn e(category: Category, name: &'static str, support: Support) -> Entry {
    Entry {
        category,
        name,
        support,
    }
}

/// Every interface row of the appendix, in the appendix's category order.
pub const INTERFACES: &[Entry] = &[
    e(Category::Base, "IApplet", Support::Yes),
    e(Category::Base, "IAppletCtl", Support::Yes),
    e(Category::Base, "IAStream", Support::Yes),
    e(Category::Base, "IBase", Support::Yes),
    e(Category::Base, "IControl", Support::Yes),
    e(Category::Base, "IModel", Support::Yes),
    e(Category::Base, "IModule", Support::Yes),
    e(Category::Base, "INotifier", Support::Yes),
    e(Category::Base, "IParameters", Support::Yes),
    e(Category::Base, "IQI", Support::Yes),
    e(Category::AddressBook, "IAddrBook", Support::No),
    e(Category::AddressBook, "IAddrRec", Support::No),
    e(Category::AddressBook, "ICallHistory", Support::No),
    e(Category::AppServices, "IAlarmMgr", Support::Yes),
    e(Category::AppServices, "IAppHistory", Support::Yes),
    e(Category::AppServices, "IClipboard", Support::Yes),
    e(Category::AppServices, "ICoreNotifier", Support::Yes),
    e(Category::AppServices, "IDeviceNotifier", Support::Yes),
    e(Category::AppServices, "IFIFO", Support::Yes),
    e(Category::AppServices, "ILicense", Support::Yes),
    e(Category::AppServices, "IMemAStream", Support::Yes),
    e(Category::AppServices, "IRscPool", Support::Yes),
    e(Category::AppServices, "ISignal", Support::Yes),
    e(Category::AppServices, "IShell", Support::Yes),
    e(Category::AppServices, "IThread", Support::Yes),
    e(Category::AppServices, "IUnzipAStream", Support::Yes),
    e(Category::AppServices, "ILocalStorage", Support::Yes),
    e(Category::AppServices, "IRegistry", Support::Yes),
    e(Category::Backlight, "IBacklight", Support::No),
    e(Category::Battery, "IBattery", Support::Yes),
    e(Category::Battery, "IBatteryNotifier", Support::Yes),
    e(Category::Controls, "IAClockCtl", Support::Yes),
    e(Category::Controls, "IDateCtl", Support::Yes),
    e(Category::Controls, "IDialog", Support::Yes),
    e(Category::Controls, "IImageCtl", Support::Yes),
    e(Category::Controls, "IMenuCtl", Support::Yes),
    e(Category::Controls, "IResourceCtl", Support::Yes),
    e(Category::Controls, "IStatic", Support::Yes),
    e(Category::Controls, "ITextCtl", Support::Yes),
    e(Category::Controls, "ITimeCtl", Support::Yes),
    e(Category::Database, "IDatabase", Support::Yes),
    e(Category::Database, "IDBMgr", Support::Yes),
    e(Category::Database, "IDBRecord", Support::Yes),
    e(Category::Diagnostics, "ILogger", Support::Yes),
    e(Category::Diagnostics, "IPort", Support::Yes),
    e(Category::Display, "IBitmap", Support::Yes),
    e(Category::Display, "IBitmapDev", Support::Yes),
    e(Category::Display, "IDIB", Support::Yes),
    e(Category::Display, "IDisplay", Support::Yes),
    e(Category::Display, "IFont", Support::Yes),
    e(Category::Display, "ISprite", Support::Yes),
    e(Category::Display, "IMDP", Support::Yes),
    e(Category::Display, "ITransform", Support::Yes),
    e(Category::Download, "IADSQuery", Support::Yes),
    e(Category::Download, "IDownload", Support::Yes),
    e(Category::Download, "IFOTA", Support::No),
    e(Category::File, "IFile", Support::Yes),
    e(Category::File, "IFileMgr", Support::Yes),
    e(Category::Flip, "IFlip", Support::Yes),
    e(Category::Image, "IForceFeed", Support::Yes),
    e(Category::Image, "IImage", Support::Yes),
    e(Category::Image, "IImageDecoder", Support::Yes),
    e(Category::Image, "IViewer", Support::Yes),
    e(Category::Location, "IPosDet", Support::No),
    e(Category::Memory, "IHeap", Support::Yes),
    e(Category::Memory, "IRamCache", Support::Yes),
    e(Category::Memory, "IRecordStore", Support::Yes),
    e(Category::Multimedia, "IGraphics", Support::Yes),
    e(Category::Multimedia, "IHID", Support::Yes),
    e(Category::Multimedia, "IMedia", Support::Yes),
    e(Category::Multimedia, "IMediaSVG", Support::Yes),
    e(Category::Multimedia, "IMediaUtil", Support::Yes),
    e(Category::Multimedia, "IRingerMgr", Support::Yes),
    e(Category::Multimedia, "ISound", Support::Yes),
    e(Category::Multimedia, "ISoundPlayer", Support::Yes),
    e(Category::Multimedia, "IEGL", Support::Yes),
    e(Category::Multimedia, "IGL", Support::Yes),
    e(Category::Multimedia, "IRender2D", Support::Yes),
    e(Category::Multimedia, "ICamera", Support::No),
    e(Category::Multimedia, "IDLS", Support::No),
    e(Category::Multimedia, "IDLSLinker", Support::No),
    e(Category::Multimedia, "IUSBHID", Support::No),
    e(Category::Multimedia, "IJoystick", Support::No),
    e(Category::Multimedia, "IVocoder", Support::Optional),
    e(Category::Network, "IAddrInfo", Support::Yes),
    e(Category::Network, "IAddrInfoCache", Support::Yes),
    e(Category::Network, "IDNS", Support::Yes),
    e(Category::Network, "IDNSConfig", Support::Yes),
    e(Category::Network, "IDNSConfig2", Support::Yes),
    e(Category::Network, "INetMgr", Support::Yes),
    e(Category::Network, "INetwork", Support::Yes),
    e(Category::Network, "INetUtils", Support::Yes),
    e(Category::Network, "INetMTPDNotifier", Support::Yes),
    e(Category::Network, "ISocket", Support::Yes),
    e(Category::Network, "ISockPort", Support::Yes),
    e(Category::Network, "IBCMCSDB", Support::No),
    e(Category::Network, "IMcastSession", Support::No),
    e(Category::Network, "IQoSBundle", Support::No),
    e(Category::Network, "IQoSFilter", Support::No),
    e(Category::Network, "IQoSFlow", Support::No),
    e(Category::Network, "IQoSList", Support::No),
    e(Category::Network, "IQoSSession", Support::No),
    e(Category::Network, "IQoSSpec", Support::No),
    e(Category::Network, "IWIFI", Support::No),
    e(Category::Network, "IWIFIOpts", Support::No),
    e(Category::Resource, "ITopVisibleCtl", Support::Yes),
    e(Category::Security, "ICipher1", Support::Yes),
    e(Category::Security, "ICipherFactory", Support::Yes),
    e(Category::Security, "ICipherWrapper", Support::Yes),
    e(Category::Security, "IHash", Support::Yes),
    e(Category::Security, "IHashCTX", Support::Yes),
    e(Category::Security, "IRawBlockCipher", Support::Yes),
    e(Category::Security, "IRSA", Support::Yes),
    e(Category::Security, "ISSL", Support::Yes),
    e(Category::Security, "IX509Chain", Support::Yes),
    e(Category::Security, "ICipher", Support::No),
    e(Category::Telephony, "ISMS", Support::Yes),
    e(Category::Telephony, "ISMSBCConfig", Support::Yes),
    e(Category::Telephony, "ISMSBCSrvOpts", Support::Yes),
    e(Category::Telephony, "ISMSMsg", Support::Yes),
    e(Category::Telephony, "ISMSNotifier", Support::Yes),
    e(Category::Telephony, "ISMSStorage", Support::Yes),
    e(Category::Telephony, "ISMSStorage2", Support::Yes),
    e(Category::Telephony, "ICall", Support::No),
    e(Category::Telephony, "ICallMgr", Support::No),
    e(Category::Telephony, "ICallOrigOpts", Support::No),
    e(Category::Telephony, "IMultipartyCall", Support::No),
    e(Category::Telephony, "IPhoneCtl", Support::No),
    e(Category::Telephony, "IPhoneNotifier", Support::No),
    e(Category::Telephony, "ITelephone", Support::No),
    e(Category::Telephony, "ISuppsTrans", Support::Optional),
    e(Category::Telephony, "ITAPI", Support::Undecided),
    e(Category::Web, "IGetLine", Support::Yes),
    e(Category::Web, "IHtmlViewer", Support::Yes),
    e(Category::Web, "IPeek", Support::Yes),
    e(Category::Web, "ISource", Support::Yes),
    e(Category::Web, "ISourceUtil", Support::Yes),
    e(Category::Web, "IWeb", Support::Yes),
    e(Category::Web, "IWebEng", Support::Yes),
    e(Category::Web, "IWebOpts", Support::Yes),
    e(Category::Web, "IWebResp", Support::Yes),
    e(Category::Web, "IWebUtil", Support::Yes),
];

/// The row for `name`, compared exactly.
#[must_use]
pub fn find(name: &str) -> Option<&'static Entry> {
    INTERFACES.iter().find(|entry| entry.name == name)
}

/// Number of interfaces flagged as present.
#[must_use]
pub fn supported_count() -> usize {
    INTERFACES
        .iter()
        .filter(|entry| entry.support == Support::Yes)
        .count()
}
