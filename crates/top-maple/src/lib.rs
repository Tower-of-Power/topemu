// SPDX-License-Identifier: MPL-2.0
//! # Sega Maple bus: frames and peripheral devices
//!
//! ## Overview
//!
//! Maple is the serial peripheral bus of the Dreamcast. The console has four
//! ports. Each port takes one main device (a controller, a keyboard, a
//! gun), and a main device may offer up to five expansion sockets for
//! sub-devices (memory unit, vibration pack, microphone). Official \[1]\[2].
//!
//! The host never talks to the wire itself. A program builds a table of
//! frames in main memory and the system chip sends each frame and stores the
//! reply by DMA, started by software or at vertical blank. Official \[1].
//! That transport (table walk, timing, timeouts, interrupts) belongs to the
//! system chip crate; this crate holds what travels: the table entry and
//! frame codec ([`frame`]), the function codes and the device status block
//! ([`function`]), the device contract with the controller condition
//! ([`device`]), the standard controller ([`controller`]), the
//! protocol-level Visual Memory Unit ([`vmu`]), the protocol-level vibration
//! pack ([`vibration`]), the protocol-level keyboard ([`keyboard`]), the
//! protocol-level mouse ([`mouse`]), the protocol-level light gun
//! ([`lightgun`]), the arcade and twin sticks ([`sticks`]), the fishing
//! controller ([`fishing`]), the maracas controller ([`maracas`]), and the
//! hot-plug port topology ([`hotplug`]).
//!
//! ## Frame format
//!
//! In SH-4 memory the first four bytes of the frame form the header.
//! The table gives increasing byte offsets. Official \[2] §§3.2.1–4,
//! \[5] §5.1 fig. 5.6.
//!
//! | Byte | Field |
//! |---|---|
//! | 0 | Command or response code |
//! | 1 | Recipient address |
//! | 2 | Sender address |
//! | 3 | Number of additional words (0 to 255) |
//!
//! An address has the port number in bits 7..6, the main-device bit in bit 5
//! and one bit per expansion socket in bits 4..0. The host's address is the
//! port number with bits 5..0 clear. Official \[2] §3.2.3 figs. 3-4 to 3-7.
//!
//! Codes 1–14 and error codes `FE` to `FA` follow \[2] §§6.1–2 (official) and
//! US VMU firmware observations \[7] (`FA` LCD error).
//! Command 13 (`0D`) is missing from \[3]. It asks for the result of the
//! last storage operation at the specified partition and block. The device
//! acknowledges success or returns a file error (\[2] §6.1.13 and FT1
//! §4.1.4). The timeout word in quirk 4 comes from the transport.
//!
//! ## Quirks
//!
//! 1. In its reply a main device sets, in its own sender address, the socket
//!    bits of the sub-devices that are connected. This is how a program
//!    finds them without polling each socket. Official \[2] §3.2.3.
//! 2. Function codes and function definition words are stored most
//!    significant byte first inside the little-endian frame, so the
//!    controller function (bit 0 in the specification) reads as
//!    `0x0100_0000` when the word is loaded as a little-endian integer.
//!    Official \[2] §3.6 and \[5] §5.1, also \[3] and \[4].
//!    [`function::FunctionSet::to_wire`] does the swap.
//! 3. Button bits of the controller condition are active low: 1 means
//!    released. Official \[5] §4.1.
//! 4. A port with nothing connected gives no reply; the transport stores the
//!    no-response code (`0xFFFF_FFFF`) in the receive buffer. After a parity
//!    error it stores `0xFFFF_FF00`. Official \[1] §5.1.1.
//! 5. The light gun does not report a position. A special table entry
//!    pattern puts the port into gun mode and the system chip latches the
//!    beam position when the gun's sensor fires. Official \[1] §5.1.
//!
//! ## Known unknowns
//!
//! - U-5270: protocol-level memory unit vs docked LC86K87 firmware details
//!   (resolved for US v1.05 firmware; preserved by deferred block-write
//!   completion on command 13).
//! - U-5271: frame duration on the wire, reply latency, and what happens
//!   when a transfer started at vertical blank runs past the next one.
//! - U-5272: the condition formats of the special controllers (fishing
//!   controller, maracas controller, twin stick).
//! - U-5274: byte order of two status fields, the free status, and replies
//!   to malformed requests.
//! - U-5275: flash-programming busy interval after a VMU phase acknowledge.
//! - U-5276: vibration direction polarity, frequency/auto-stop scaling, and
//!   auxiliary function details.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, chapter 5 (Maple
//!    interface: command table, trigger, registers; control pad) and
//!    §8.4.1.2 (registers).
//! 2. Sega, *Maple Bus 1.0 Standard Specification*, revision 0.82, and
//!    *Function Type Specifications* FT0–FT9, respectively revisions 0.90,
//!    0.80, 0.81, 0.80, 1.00, 0.75, 0.90, 0.85, 0.80 and 0.91.
//! 3. Marcus Comstedt, "Dreamcast Programming: Maple bus",
//!    <https://mc.pp.se/dc/maplebus.html>, the controller page
//!    <https://mc.pp.se/dc/controller.html>, and the VMU flash page
//!    <https://mc.pp.se/dc/vms/flashmem.html>.
//! 4. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/include/dc/maple.h:134–181,269–275`,
//!    `kernel/arch/dreamcast/hardware/maple/vmu.c:56–90,104–155,346–419,464–509,542–600,665–672,713–757`,
//!    and `kernel/arch/dreamcast/include/dc/maple/vmu.h:246–269,405–452,544–551`.
//! 5. Sega, *Function Type Specifications FT0: Controller Function*,
//!    revision 0.90, developer documentation.
//! 6. Sega, *Maple Bus 1.0 Peripheral Hardware Specifications: Dreamcast
//!    Controller*, revision 1.00, 21 May 1998, developer documentation.
//! 7. `gyrovorbis/vmu-bios-disassembly` at
//!    `33343542c051ec85c93835fc770c02b55c42a527`,
//!    `tools/annotate/annotations.txt:287–312,385–461,473–532,1548–1554` and
//!    `american_v1.05.s:630–890,959–1048,1051–1199,1201–1323,1331–1442,1451–1646,1652–1896,8659–8690`
//!    (US VMU BIOS v1.05 analysis, MD5 `322054c6d7b7ea5fd0388eee7b636fb0`,
//!    summarised in `docs/research/dc/maple.md`).

#![no_std]
#![forbid(unsafe_code)]

pub mod controller;
pub mod device;
pub mod fishing;
pub mod frame;
pub mod function;
pub mod hotplug;
pub mod keyboard;
pub mod lightgun;
pub mod maracas;
pub mod mouse;
pub mod sticks;
pub mod vibration;
pub mod vmu;

pub use controller::Controller;
pub use device::{ControllerCondition, Device, Reply};
pub use fishing::{
    Condition as FishingCondition, DEFINITION as FISHING_DEFINITION, FishingController,
    State as FishingState,
};
pub use frame::{Address, Command, Header, MAX_PAYLOAD_WORDS, TableEntry, TablePattern};
pub use function::{DeviceInfo, FunctionSet};
pub use hotplug::{
    PORT_COUNT as MAPLE_PORT_COUNT, PortSlot, PortTopology, SUB_SLOT_COUNT, SlotLifecycle,
};
pub use keyboard::{
    Condition as KeyboardCondition, KEY_A, KEY_NONE, KEY_ROLLOVER, Keyboard,
    Layout as KeyboardLayout, Leds as KeyboardLeds, Modifiers as KeyboardModifiers,
    State as KeyboardState,
};
pub use lightgun::{
    BeamLatch, DEFINITION_CONTROLLER as LIGHTGUN_CONTROLLER_DEF, DEFINITION_GUN as LIGHTGUN_DEF,
    LightGun, State as LightGunState,
};
pub use maracas::{
    Buttons as MaracasButtons, Condition as MaracasCondition, DEFINITION as MARACAS_DEFINITION,
    MaracasController, State as MaracasState,
};
pub use mouse::{
    Buttons as MouseButtons, Condition as MouseCondition, DEFINITION as MOUSE_DEFINITION,
    MAX_DELTA as MOUSE_MAX_DELTA, MIN_DELTA as MOUSE_MIN_DELTA, Mouse,
    NEUTRAL_AXIS as MOUSE_NEUTRAL_AXIS, State as MouseState,
};
pub use sticks::{
    ARCADE_STICK_DEFINITION, ArcadeStick, ArcadeStickState, TWIN_STICK_DEFINITION,
    TWIN_STICK_DEFINITION_EXTENDED, TwinStick, TwinStickButtons, TwinStickState,
};
pub use vibration::{
    Direction as VibrationDirection, Effect as VibrationEffect, MEDIA_INFO as VIBRATION_MEDIA_INFO,
    Ramp as VibrationRamp, State as VibrationState, VibrationPack,
};
pub use vmu::{
    Buttons as VmuButtons, FLASH_LEN as VMU_FLASH_LEN, FlashStorage as VmuFlash,
    SCREEN_DESC as VMU_SCREEN_DESC, State as VmuState, Vmu, format_default_flash,
};
