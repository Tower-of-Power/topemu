// SPDX-License-Identifier: MPL-2.0
//! SMS pad/control pins, native GG $00–$06 and EXT/serial ports, and the peripheral interface. Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 1.3 Pad and control pins
//!
//! On SMS, bits 0,1,2,3 of $3F set direction for A-TR, A-TH, B-TR, B-TH respectively (1 input). Bits 4,5,6,7 give their corresponding output levels. Pad buttons pull low. \[1] §4, \[8] (consensus).
//!
//! | Port | Bit 7 → bit 0, in order |
//! |---|---|
//! | SMS $DC | B Down, B Up, A TR/button 2, A TL/button 1, A Right, A Left, A Down, A Up |
//! | SMS $DD | B TH, A TH, cartridge CONT (normally high on SMS, low on Mega Drive per \[8], single-source), Reset, B TR/button 2, B TL/button 1, B Right, B Left |
//! | Native GG $DC / $DD | See the per-bit map in §5.2. |
//!
//! Pad port evidence: \[1] §4, \[8] (consensus for SMS).
//!
//! | Profile | Inputs | TH output | TR output |
//! |---|---|---|---|
//! | Export SMS2 demo | Sample pin, idle high | Return driven level | Return driven level, including high with an externally held-low button |
//! | Japanese SMS | Sample pin | Reads zero | Board behaviour unresolved [U-0454] |
//! | Mark III | Pad TR is an input. Connector lacks TH. | No $3F | No $3F |
//! | GG SMS mode / PBC | Sample connected pin subject to model wiring | GG and domestic PBC results unresolved | GG and domestic PBC results unresolved [U-0454] |
//!
//! **Demo policy.** Export output readback follows the replacement of the input bit in ares. MAME instead masks sampled TR with the drive level, which can retain an external low. `MacDonald`'s explicit export/domestic TH and TR test used a switchable Genesis (hw-measured there). Japanese SMS TH output zero is documented separately in \[8]. With both TH pins outputs, writing $F5 then $55 gives $DD bits 7–6 masked to $C0 then $00 on the demo, and $00 then $00 on Japanese SMS. \[1] §4 lines 316–329, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:147-165`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:229-327`, [U-0454] (single-source per implementation).
//!
//! **SMS2 $3F → $7F demo policy.** At the write strobe compare each TH line immediately before and after the write. Use its driven level in output mode and its sampled pin in input mode. A low-to-high transition on either captures the current encoded H byte once. This includes driving low then high while remaining output and releasing low to a pulled-up input. A stationary or falling line preserves the latch. At a coincident dot advance the VDP to that dot first, then apply the write and capture. A subsequent $7F read returns the capture until replaced. This covers the companion's software toggle test. MAME specifically detects release to high input, GPGX a rising control-level bit, and ares a rising modeled output level. The gun's sensor timing is separate (§7). `VDP H counter` (`crates/top-vdp/src/sms/mod.rs`), `ref: mame@14a711c:src/mame/sega/sms_m.cpp:104-135`, `ref: Genesis-Plus-GX@2499cd3:core/io_ctrl.c:505-515`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:242-263`, [U-0450] (unknown for physical edge ordering).
//!
//! **Native GG demo policy.** $7F reads the H latch cleared to $00 in §3.2. Native mode ignores $3F writes, so software toggles leave this byte at $00. The physical cold value remains open. `VDP H counter` (`crates/top-vdp/src/sms/mod.rs`), `VDP cold-state ledger` (`docs/unknowns/U-0403-sms-vdp-cold-power.md`).
//! ### 5. Game Gear ports
//!
//! #### 5.1 Start and stereo
//!
//! $00 is read-only. Bits 7, 6, 5 respectively give Start released/pressed (1/0), export/Japan (1/0), PAL/NTSC (1/0). Demo sets unspecified bits 4–0 to zero, so an idle native export NTSC unit reads $C0. \[3] “System control port” (official for bits 7–5), [U-0443] (unknown for low bits).
//!
//! $06 is write-only. Bits 4, 5, 6, 7 enable tone 0, tone 1, tone 2 and noise on the **left** headphone output. Bits 0, 1, 2, 3 do the same on the **right**. With headphones unplugged the built-in mono speaker mixes all four independently of this mask. Use PSG attenuation to mute a channel on the speaker. \[3] “System control port”, port 06 and supplement C (official for assignment, access and speaker routing).
//!
//! **Startup and reads are independent.** The \[3] HTML transcription leaves the NOSR enabled value unstarred. The archived Sega *Game Gear Hardware Reference Manual* (Rev1, printed p. 6, PDF SHA-256 `d35106bafdda62ee46d29455e0640ab7db991959c7372571a8f6c250b79082ef`) stars that value as well as the other seven (official table, conflicting transcription). The marking alone does not establish a measured reset byte on the demo board. `MacDonald` lists $FF as the initial routing byte (single-source). Demo starts with $FF and independently returns $FF on every read, including after writing zero. MAME leaves the read unclaimed on a high bus and `MiSTer` returns $FF. The wiki port map labels the read column Stereo without specifying the returned bits. Actual read behaviour remains [U-0443]. \[3], \[1] §3 line 178, \[14], `ref: mame@14a711c:src/mame/sega/sms.cpp:366-391`, `ref: mister-sms@bb77fbd:rtl/io.vhd:496-506`.
//!
//! #### 5.2 EXT and serial interface
//!
//! | Port | Access and function |
//! |---|---|
//! | $01 | R/W parallel PC6–PC0. An input reads its pin, an output reflects its latch. Bit 7 unspecified. Physical output latch indeterminate on power-on. Disconnected input value in demo is $7F. |
//! | $02 | R/W. Bits 6–0 select input (1) or output (0) per pin. Bit 7 clear enables falling-edge NMI on PC6 configured as input. Disable then re-enable to arm another interrupt. Sega specifies a one-instruction enable delay. Starts $FF. |
//! | $03 / $04 | TX buffer R/W, RX buffer read-only. Reading $04 releases the serial receive NMI. |
//! | $05 | R/W control in bits 7–3. Bits 7–6 select 4800, 2400, 1200, 300 baud in order. Bit 5 enables RX on PC5, bit 4 enables TX on PC4, overriding parallel direction. Bit 3 enables serial receive NMI. Read-only bits 2–0 report framing error, received byte ready, TX buffer full. To use serial NMI, Sega directs software to disable the parallel source by setting $02 bit 7. |
//!
//! The two request latches feed an inverted OR. A falling PC6 sets the armed parallel latch and NINT resets it. Reception sets the enabled serial latch and reading $04 resets it. While either latch holds /NMI low, setting the other cannot generate another falling edge. Supplement B advises an initial dummy read of $04 if a serial request may already be pending. \[3] “System control port”, supplement B and p. 13 (official for controls and topology). The \[15] carries 8N1 asynchronous serial, low bit first (single-source). With the disconnected demo at rest, $05 reads $00 from the preset in §3.2. Software-written controls remain visible. Exact flag transitions under transfer and other hardware idle states are [U-0444].
//!
//! | Port, bit 7 through bit 0 | 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
//! |---|---|---|---|---|---|---|---|---|
//! | Native GG $DC | PC1 | PC0 | Button 2 | Button 1 | Right | Left | Down | Up |
//! | Native GG $DD | PC6 | 1 | 1 | 1 | PC5 | PC4 | PC3 | PC2 |
//!
//! Local controls are active low. \[3] “Joystick I/O”, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-469` (single-source for combined EXT readback).
//!
//! The cartridge mode pin selects SMS compatibility on GG. The handheld retains its own VDP and LCD. The `companion display section` (`crates/top-vdp/src/sms/mod.rs`) describes the scaled viewport and the native/compatibility differences. Control-port visibility follows §1.4. The original LCD uses a cold-cathode fluorescent backlight. [GG LCD, specifications](https://www.smspower.org/Development/GGLCD) (single-source).
//! ### 7. Peripheral interface
//!
//! | Device | Software-visible behaviour and limits |
//! |---|---|
//! | Two-button pad | DE-9 pins 1–4 carry Up/Down/Left/Right, 5 is supply, 6 is TL/button 1, 7 TH, 8 ground, 9 TR/button 2. A passive pad grounds pressed signals and leaves TH unused. \[8], \[1] §4 (consensus) |
//! | Light Phaser | Trigger is active-low TL. Sega directs software to poll for the falling TH sensor pulse (about 20–30 µs) and read $7F during the pulse. The demo reads live V at $7E and the last encoded H at $7F. In normal NTSC 192-line timing H advances through $00–$93 then $E9–$FF. Sensor delays and the external capture edge are independent of the software-driven edge in §1.3. \[4] “How the gun works” (official for polling), `VDP H counter` (`crates/top-vdp/src/sms/mod.rs`), [U-0450] (unknown for sensor propagation) |
//! | Paddle HPD-200 | The Japanese paddle alternates the low and high nibbles on the four direction pins, identifies them with TR and uses TL for fire. TH is disconnected. Some export software strobes TH for a hypothetical export device. The physical nibble rate remains open. \[18], `ref: mame@14a711c:src/devices/bus/sms_ctrl/paddle.cpp:14-33,88-94`, [U-0451] (single-source for physical protocol) |
//! | Trackball programming sequence | Start with STROBE high. Drive it low, wait 80 µs and read nibble 1. Drive high, low, then high, waiting 40 µs before each of reads 2–4. Sega does not identify the retail device or specify its idle timeout here. \[4] p. 26 (official for software waits), [U-0452] |
//! | Sports Pad | The US pad steps through X high, X low, Y high, Y low on TH transitions. Two buttons use TL/TR. MAME estimates a 512-Z80-clock idle timeout (about 143 µs NTSC), ares uses 60 µs, and GPGX has no timeout. The Japanese SP-500 has a separate free-running protocol. [U-0452] (single-source per implementation) |
//! | 3D glasses | The SMS1 card adaptor observes $FFF8–$FFFB writes. The Japanese console has the shutter jack built in. Bit 0 selects right (0) or left (1) and enabled WRAM also stores the write. Reads normally see RAM. Optical response delay remains open. \[19], \[1] §2 lines 80–98, [U-0453] (single-source for polarity) |
//! | Rapid Fire | The external unit gates TL and TR with independently drifting RC oscillators. MAME approximates ten transitions per second (100 ms per transition, five full cycles per second). Japanese SMS built-in Rapid instead uses C-Sync division, modeled as a toggle every 256 pulses and an LED transition every 2048. `ref: mame@14a711c:src/devices/bus/sms_ctrl/rfu.cpp:17-29,116-120`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:181-242`, [U-0453] (single-source) |
//!
//!
//! [U-0403]: archived source
//! [U-0443]: archived source
//! [U-0444]: archived source
//! [U-0450]: archived source
//! [U-0451]: archived source
//! [U-0452]: archived source
//! [U-0453]: archived source
//! [U-0454]: archived source
//!
//! SG pads, SC 8255A PPI, keyboard matrix and tape. Citations refer to the numbered references in the SG/SC section of `crates/top-core/src/sms/mod.rs`.
//!
//! ### Pads, PPI, keyboard and tape
//!
//! The bare SG pad wiring and SC scan selection 7 use the same twelve active-low switch positions. Player 1 uses bits 0–5 of the even port for up, down, left, right, button 1, button 2. Player 2 up/down use bits 6/7 there. The odd port bits 0–3 carry player 2 left, right, buttons 1 and 2. Odd bit 4 is cartridge CONT. On a bare console, read unused D7:5 as 111, independently of pressed buttons. \[3] lines 199–208 and its [empty expansion slot](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sg1000_exp/sg1000exp.cpp#L89-L95) give that value (`single-source`). The electrical bias is open in [U-0528]. On the computer they have peripheral functions below. \[9] (board tracing, `hw-measured`), \[2] §5 and \[1] fig. 4 (`single-source` for pad mapping on SC).
//!
//! For the SC 8255A, $DC/$DD/$DE/$DF address A/B/C/control respectively. On reset ports become inputs. In a mode-set word (D7=1), D6:5 select group A mode, D4 A direction, D3 C upper direction, D2 group B mode, D1 B direction, D0 C lower direction (1=input). Mode set clears output latches. With D7=0, bits 3:1 address one C bit and D0 sets/clears it. Software normally writes $92 for mode 0, A/B inputs and C outputs. Drive C2:0 to select one active-low row via the 74LS145, then sample A and low B. Change the selector while preserving C upper outputs, especially during tape recording. \[17] “Mode Selection”, “Bit Set/Reset”, \[1] §§2-9, 4-6 and \[2] §5 (`official` for port/mode operation, `single-source` for customary sequence).
//!
//! Phase 7 implements mode 0 pin behavior. It retains and serializes D6:5 and D2 on
//! every mode-set write and clears the output latches as usual. When software
//! requests mode 1 or 2, reads, directions, selector pins and bit set/reset use the
//! same mode 0 rules. Handshake, bidirectional and interrupt behavior of those
//! 8255A group modes is outside the SC keyboard model. See Intel's “Mode Selection”
//! and “Mode Definition” for the omitted behavior (`official`).
//!
//! Each row below lists contacts starting at **bit 0** (A0–7, B0–3). A dash denotes an unwired position. Modifiers are ordinary contacts, so software can sample them independently of the character key. Regional keycap legends differ (e.g. ENG DIER’S on export). Reset has its own NMI wire. Use pressed=0, released=1. MacDonald’s prose reverses the polarity while also saying unused contacts read high. The decoder and active-low keyboard model support pulled-low contacts. \[1] fig. 4 (`official` for intersections), \[2] §5, \[5] lines 150–255 (`single-source` for export legends and polarity).
//!
//! | C2:0 | A0 … A7 | B0 … B3 |
//! |---|---|---|
//! | 0 | 1, Q, A, Z, alphabet/ENG, comma, K, I | 8, –, –, – |
//! | 1 | 2, W, S, X, Space, period, L, O | 9, –, –, – |
//! | 2 | 3, E, D, C, Home/Clear, slash, semicolon, P | 0, –, –, – |
//! | 3 | 4, R, F, V, Insert/Delete, π, colon, @ | minus, –, –, – |
//! | 4 | 5, T, G, B, –, ↓, ], [ | caret, –, –, – |
//! | 5 | 6, Y, H, N, –, ←, Return, – | yen, –, –, Function |
//! | 6 | 7, U, J, M, –, →, ↑, – | Break, Graph, Ctrl, Shift |
//! | 7 | P1 up, down, left, right, 1, 2, P2 up, down | P2 left, right, 1, 2 |
//!
//! B4 senses cartridge /CONT (grounded on the tested Level III pack, high unconnected), B5 printer FAULT, B6 BUSY, B7 cassette input. C3 unused, C4 cassette output, C5 printer data, C6 /RESET and C7 /FEED. Thus a C4 bit-set/reset command can change the tape waveform without selecting a new key row. The wave-shaping input provides a logic level. Software times transitions on output and samples input. The manual recommends 1200 baud, 1200 Hz low and 2400 Hz high, output 20 ±5 mV peak-to-peak and input above 1 V peak-to-peak. Encoding belongs to the ROM pack. Unplugged B7:B5 was observed as 100 on one setup. Ghost keys have been observed with multiple contacts including pads. \[1] §2-4, fig. 3-2 (`official`), \[2] §5, \[5] lines 384–434 (`single-source` peripheral bits, `hw-measured` for observed idle and ghosting). Exact multi-key behaviour is [U-0522].
//!
//!
//! [U-0522]: archived source
//! [U-0528]: archived source
use top_bus::Received;
pub use top_io::ShutterEye;
use top_io::{sms_pad_pins, sms_paddle_pins};
use top_state::{pod_enum, pod_struct};
use top_vdp::sms::{VideoSample, VideoSignal};

use super::{
    TICK_RATE,
    board::{SmsBoard, Z},
};

/// Timestamped input. Pad masks use the six low bits of `top_io::buttons`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsInput {
    Peripheral {
        port: SmsPort,
        input: SmsPortInput,
    },
    PadA(u16),
    PadB(u16),
    /// The local pad and console button are one accepted host sample.
    PadAWithConsole {
        held: u16,
        pressed: bool,
    },
    PadAWithReset {
        held: u16,
        pause: bool,
        reset: bool,
    },
    Pause(bool),
    Start(bool),
    ScContact {
        contact: ScContact,
        pressed: bool,
    },
    /// Physical SMS1 Reset at $DD or the separate SC-3000 NMI key.
    Reset(bool),
    /// Restart the machine using its loaded boot mode at the current cut.
    WarmReset,
    DebugColour {
        index: u8,
        word: u16,
    },
}

/// Apply an accepted active-low Pause switch transition to the CPU input.
pub fn set_pause_level(pause: &mut top_bus::Received, at: u64, pressed: bool) {
    let level = u8::from(pressed);
    if pause.level != level {
        pause.since = at;
        if pressed {
            pause.edge_id = pause.edge_id.wrapping_add(1);
        }
        pause.level = level;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsPort {
    One,
    Two,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsPortInput {
    Pad,
    LightPhaser {
        aim: Option<(u8, u8)>,
        trigger: bool,
    },
    Paddle {
        position: u8,
        fire: bool,
    },
    SportsPad {
        delta: [i8; 2],
        buttons: u8,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Device {
    #[default]
    Pad,
    LightPhaser,
    Paddle,
    SportsPad,
}

pod_enum!(Device: u8 { Pad = 0, LightPhaser = 1, Paddle = 2, SportsPad = 3 });

#[derive(Clone, Copy)]
pub struct PeripheralState<D> {
    device: D,
    sample: u32,
    pulse_end: u64,
    attached_at: u64,
}

pod_struct!([D: top_state::Pod] PeripheralState<D> {
    1 => device: D, 2 => sample: u32, 3 => pulse_end: u64, 4 => attached_at: u64,
});

impl<D> PeripheralState<D> {
    /// A device plugged in since tick zero that no host input has reached.
    const fn idle(device: D) -> Self {
        Self {
            device,
            // Centre, trigger and motion levels come with the first input.
            sample: 0,
            // No Light Phaser pulse or Sports Pad report is in progress.
            pulse_end: 0,
            // Origin of the Paddle phase, and an empty Sports Pad report.
            attached_at: 0,
        }
    }
}

impl<D: Default> Default for PeripheralState<D> {
    /// The profile's default device, a pad, in its idle state.
    fn default() -> Self {
        Self::idle(D::default())
    }
}

pub type Peripheral = PeripheralState<Device>;

#[derive(Clone, Copy, Default)]
#[repr(u8)]
pub enum DeviceV4 {
    #[default]
    Pad,
    LightPhaser,
    Paddle,
}

pod_enum!(DeviceV4: u8 { Pad = 0, LightPhaser = 1, Paddle = 2 });

impl From<PeripheralState<DeviceV4>> for Peripheral {
    fn from(old: PeripheralState<DeviceV4>) -> Self {
        Self {
            device: match old.device {
                DeviceV4::Pad => Device::Pad,
                DeviceV4::LightPhaser => Device::LightPhaser,
                DeviceV4::Paddle => Device::Paddle,
            },
            sample: old.sample,
            pulse_end: old.pulse_end,
            attached_at: old.attached_at,
        }
    }
}

impl Peripheral {
    const IDLE: Self = Self::idle(Device::Pad);
    const TRIGGER: u32 = 1 << 16;
    const OFFSCREEN: u32 = 1 << 17;

    fn input(&mut self, device: Device, sample: u32, at: u64) {
        if self.device != device {
            *self = Self {
                device,
                attached_at: if device == Device::SportsPad { 0 } else { at },
                ..Self::IDLE
            };
        }
        self.sample = if device == Device::SportsPad {
            // The low two bytes are pending signed motion. Keep button
            // levels live while the current report is being shifted out.
            let [x, y, ..] = self
                .sample
                .to_le_bytes()
                .map(|byte| i8::from_le_bytes([byte]));
            let [dx, dy, buttons, _] = sample.to_le_bytes();
            u32::from_le_bytes([
                x.saturating_add(i8::from_le_bytes([dx])).to_le_bytes()[0],
                y.saturating_add(i8::from_le_bytes([dy])).to_le_bytes()[0],
                buttons,
                0,
            ])
        } else {
            sample
        };
    }

    fn strobe_sports_pad(&mut self, at: u64, th: u8) {
        // U-0452: the provisional export idle interval is 512 Z80 clocks.
        // Reuse the two scalar fields for the deadline and latched report.
        let phase = self.attached_at >> 16;
        if at >= self.pulse_end || phase == 3 {
            if th != 0 {
                return;
            }
            self.attached_at = u64::from(self.sample & 0xffff);
            self.sample &= !0xffff;
        } else {
            self.attached_at += 1 << 16;
        }
        self.pulse_end = at.saturating_add(512 * Z);
    }

    fn sense(&mut self, pixel: VideoSample, at: u64, board: SmsBoard) -> bool {
        // U-0450 project choice: one aimed active pixel, nonblack RGB222,
        // zero propagation delay and a 25 µs active-low pulse.
        let [x, y, ..] = self.sample.to_le_bytes();
        if self.device == Device::LightPhaser
            && self.sample & Self::OFFSCREEN == 0
            && at >= self.pulse_end
            && (u16::from(x), u16::from(y)) == (pixel.x, pixel.line)
            && matches!(pixel.signal, VideoSignal::Active(color) if color != 0)
        {
            self.pulse_end = at.saturating_add(board.ticks_per_second() / 40_000);
            true
        } else {
            false
        }
    }

    fn th(self, at: u64) -> u8 {
        u8::from(self.device != Device::LightPhaser || at >= self.pulse_end)
    }

    fn pins(self, board: SmsBoard, at: u64, pad: u16, th: u8) -> u8 {
        match self.device {
            Device::Pad => sms_pad_pins(pad),
            Device::LightPhaser => 0x3f ^ (u8::from(self.sample & Self::TRIGGER != 0) << 4),
            Device::SportsPad => {
                let [x, y, phase, ..] = self.attached_at.to_le_bytes();
                let data = [x >> 4, x & 15, y >> 4, y & 15][usize::from(phase)];
                data | ((self.sample.to_le_bytes()[2] ^ 3) << 4)
            }
            Device::Paddle => {
                let elapsed = at.saturating_sub(self.attached_at);
                // U-0451: free-running Japanese TR. The export policy
                // follows the resolved TH level and echoes it on TR.
                let high = if board.export_sms() {
                    th != 0
                } else {
                    ((u128::from(elapsed) * 18_000) / u128::from(TICK_RATE)) & 1 != 0
                };
                sms_paddle_pins(self.sample.to_le_bytes()[0], self.sample & 0x100 != 0, high)
            }
        }
    }

    const fn valid_sample(device: Device, sample: u32) -> bool {
        match device {
            Device::Pad => sample == 0,
            Device::LightPhaser | Device::SportsPad => sample < (1 << 18),
            Device::Paddle => sample <= 0x1ff,
        }
    }

    fn valid(self, board: SmsBoard) -> bool {
        (!(board.is_gg() || board.is_discrete_ti()) || self.device == Device::Pad)
            && Self::valid_sample(self.device, self.sample)
            && match self.device {
                Device::LightPhaser => true,
                Device::SportsPad => board.export_sms() && self.attached_at < (1 << 18),
                _ => self.pulse_end == 0,
            }
    }
}

#[derive(Clone, Copy)]
pub struct IoState<P> {
    pub memory_control: u8,
    pub control: u8,
    pads: [u16; 2],
    pub pause: Received,
    start: bool,
    reset: bool,
    pub fm_control: u8,
    pub last_memory_read: u8,
    pub bios_pages: [u8; 3],
    pub gg: GgIo,
    peripherals: [P; 2],
    pub shutter: Option<ShutterEye>,
    pub picture_eye: Option<ShutterEye>,
}

pod_struct!([P: top_state::Pod] IoState<P> {
    1 => memory_control: u8, 2 => control: u8, 3 => pads: [u16; 2],
    4 => pause: Received, 5 => start: bool, 6 => gg: GgIo,
    7 => reset: bool, 8 => fm_control: u8 => 0..4, 9 => last_memory_read: u8,
    10 => bios_pages: [u8; 3], 11 => peripherals: [P; 2],
    12 => shutter: Option<ShutterEye>, 13 => picture_eye: Option<ShutterEye>,
});

pub type Io = IoState<Peripheral>;
pub type IoV4 = IoState<PeripheralState<DeviceV4>>;

impl From<IoV4> for Io {
    fn from(old: IoV4) -> Self {
        Self {
            memory_control: old.memory_control,
            control: old.control,
            pads: old.pads,
            pause: old.pause,
            start: old.start,
            reset: old.reset,
            fm_control: old.fm_control,
            last_memory_read: old.last_memory_read,
            bios_pages: old.bios_pages,
            gg: old.gg,
            peripherals: old.peripherals.map(Into::into),
            shutter: old.shutter,
            picture_eye: old.picture_eye,
        }
    }
}

impl From<IoV2> for IoV4 {
    fn from(old: IoV2) -> Self {
        Self {
            memory_control: old.memory_control,
            control: old.control,
            pads: old.pads,
            pause: old.pause,
            start: old.start,
            reset: old.reset,
            fm_control: old.fm_control,
            last_memory_read: old.last_memory_read,
            bios_pages: old.bios_pages,
            gg: old.gg,
            peripherals: [PeripheralState::default(); 2],
            shutter: None,
            picture_eye: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct IoV2 {
    memory_control: u8,
    control: u8,
    pads: [u16; 2],
    pause: Received,
    start: bool,
    reset: bool,
    fm_control: u8,
    last_memory_read: u8,
    bios_pages: [u8; 3],
    gg: GgIo,
}

pod_struct!(IoV2 {
    1 => memory_control: u8, 2 => control: u8, 3 => pads: [u16; 2],
    4 => pause: Received, 5 => start: bool, 6 => gg: GgIo,
    7 => reset: bool, 8 => fm_control: u8 => 0..4, 9 => last_memory_read: u8,
    10 => bios_pages: [u8; 3],
});

/// Original portable-state layout for the direct-boot demo profiles.
#[derive(Clone, Copy, Default)]
pub struct IoV1 {
    memory_control: u8,
    control: u8,
    pads: [u16; 2],
    pause: Received,
    start: bool,
    gg: GgIo,
}

pod_struct!(IoV1 {
    1 => memory_control: u8, 2 => control: u8, 3 => pads: [u16; 2],
    4 => pause: Received, 5 => start: bool, 6 => gg: GgIo,
});

impl From<IoV1> for IoV2 {
    fn from(old: IoV1) -> Self {
        Self {
            memory_control: old.memory_control,
            control: old.control,
            pads: old.pads,
            pause: old.pause,
            start: old.start,
            gg: old.gg,
            reset: false,
            fm_control: 0,
            last_memory_read: 0xff,
            bios_pages: [0, 1, 2],
        }
    }
}

impl Io {
    #[must_use]
    pub const fn power_on(board: SmsBoard) -> Self {
        Self {
            memory_control: match board {
                SmsBoard::Sms2ExportNtsc
                | SmsBoard::Sms1ExportNtsc
                | SmsBoard::SmsJapanNtsc
                | SmsBoard::Sms1ExportPal
                | SmsBoard::Sms2ExportPal => 0xab,
                SmsBoard::Mark3Ntsc
                | SmsBoard::Sg1000Ntsc
                | SmsBoard::Sg1000IiNtsc
                | SmsBoard::Sc3000Ntsc
                | SmsBoard::Sc3000Pal => 0,
                SmsBoard::GameGear3155378Ntsc => 0xa8,
            },
            control: 0xff,
            peripherals: [Peripheral::IDLE; 2],
            shutter: None,
            picture_eye: None,
            pads: [0; 2],
            pause: Received {
                level: 0,
                since: 0,
                edge_id: 0,
            },
            start: false,
            reset: false,
            fm_control: 0,
            last_memory_read: 0xff,
            bios_pages: [0, 1, 2],
            gg: GgIo::POWER_ON,
        }
    }

    /// # Panics
    /// A non-peripheral change must have a value that fits in 16 bits.
    pub fn input(&mut self, board: SmsBoard, change: HostChange) {
        if let Some((port, device)) = change.kind.peripheral() {
            self.peripherals[port].input(device, change.value, change.at);
            return;
        }
        let value = u16::try_from(change.value).expect("validated pad/console input");
        match change.kind {
            InputKind::PadA => self.pads[0] = value,
            InputKind::PadB => self.pads[1] = value,
            InputKind::PadAWithConsole | InputKind::PadAWithReset => {
                self.pads[0] = value & 0x3f;
                let pressed = value & 0x40 != 0;
                if board.is_gg() {
                    self.start = pressed;
                } else {
                    self.set_pause(change.at, pressed);
                    if matches!(change.kind, InputKind::PadAWithReset) {
                        self.reset = value & 0x80 != 0;
                    }
                }
            }
            InputKind::Pause => self.set_pause(change.at, value != 0),
            InputKind::Start => self.start = value != 0,
            InputKind::Reset if board.is_sc() => self.set_pause(change.at, value != 0),
            InputKind::Reset => self.reset = value != 0,
            _ => (),
        }
    }

    /// Carry what is outside the console from `before` into a restarted
    /// console: the device in each port, its own state and the held pads.
    ///
    /// The connector carries supply and signals but no reset line (§7), so a
    /// device sees the restart only through its signals. A TH line that the
    /// console was driving low rises when $3F goes back to inputs.
    pub fn keep_controllers(&mut self, mut before: Self, at: u64) {
        before.write_control(self.control, at);
        self.peripherals = before.peripherals;
        self.pads = before.pads;
    }

    #[must_use]
    pub fn port_device(&self, port: SmsPort) -> Device {
        self.peripherals[port as usize].device
    }

    #[must_use]
    pub fn paddle_position(&self, port: SmsPort) -> u8 {
        let device = self.peripherals[port as usize];
        if device.device == Device::Paddle {
            device.sample.to_le_bytes()[0]
        } else {
            128
        }
    }

    fn set_pause(&mut self, at: u64, pressed: bool) {
        set_pause_level(&mut self.pause, at, pressed);
    }

    // U-0454: export SMS2 reads the driven TR/TH level for configured outputs.
    fn pin(&self, n: u8, input: u8) -> u8 {
        if self.control & (1 << n) != 0 {
            input
        } else {
            (self.control >> (n + 4)) & 1
        }
    }

    fn th(&self, port: usize, at: u64) -> u8 {
        self.pin([1, 3][port], self.peripherals[port].th(at))
    }

    fn th_pair(&self, at: u64) -> u8 {
        self.th(0, at) | self.th(1, at) << 1
    }

    /// Returns whether either resolved TH pin rose at this strobe.
    pub fn write_control(&mut self, value: u8, at: u64) -> bool {
        let old = self.th_pair(at);
        self.control = value;
        let new = self.th_pair(at);
        for (port, device) in self.peripherals.iter_mut().enumerate() {
            if device.device == Device::SportsPad && (old ^ new) & (1 << port) != 0 {
                device.strobe_sports_pad(at, (new >> port) & 1);
            }
        }
        new & !old != 0
    }

    pub fn sample_video(&mut self, board: SmsBoard, pixel: VideoSample, at: u64) -> bool {
        if (pixel.line, pixel.x) == (0, 0) {
            self.picture_eye = self.shutter;
        }
        let mut latch = false;
        for (port, device) in self.peripherals.iter_mut().enumerate() {
            if device.sense(pixel, at, board)
                && board != SmsBoard::Mark3Ntsc
                && self.control & (1 << [1, 3][port]) != 0
            {
                latch = true;
            }
        }
        latch
    }

    #[must_use]
    pub const fn sg_pads(&self) -> [u8; 2] {
        let [a, b] = self.pads;
        [
            !(a.to_le_bytes()[0] | ((b.to_le_bytes()[0] & 3) << 6)),
            !((b.to_le_bytes()[0]) >> 2),
        ]
    }

    #[must_use]
    pub fn read_pad(&self, board: SmsBoard, odd: bool, at: u64) -> u8 {
        let a = self.peripherals[0].pins(board, at, self.pads[0], self.th(0, at));
        if board.is_gg() {
            let pc = self.gg.parallel_pins();
            return if odd {
                0x70 | (pc & 0x40) << 1 | (pc & 0x3c) >> 2
            } else {
                a | (pc & 3) << 6
            };
        }
        if self.memory_control & 4 != 0 {
            return self.open_bus(board);
        }
        let b = self.peripherals[1].pins(board, at, self.pads[1], self.th(1, at));
        if odd {
            let th = match board {
                SmsBoard::SmsJapanNtsc => {
                    let directions = (self.control >> 1 & 1) | (self.control >> 2 & 2);
                    directions & self.th_pair(at)
                }
                SmsBoard::Mark3Ntsc => 3, // No TH pins (system §1.3).
                _ => self.th_pair(at),
            };
            th << 6 | 0x20 | u8::from(!self.reset) << 4 | self.pin(2, b >> 5) << 3 | (b >> 2) & 7
        } else {
            (b & 3) << 6 | self.pin(0, a >> 5) << 5 | a & 0x1f
        }
    }

    #[must_use]
    pub const fn open_bus(&self, board: SmsBoard) -> u8 {
        if board.has_reset_button() {
            self.last_memory_read
        } else {
            0xff
        }
    }

    #[must_use]
    pub fn read_gg(&self, port: u8) -> u8 {
        match port {
            0 => 0x40 | u8::from(!self.start) << 7,
            1 => self.gg.parallel_pins(),
            2 => self.gg.direction,
            3 => self.gg.tx,
            5 => self.gg.serial,
            // $04 keeps the disconnected RX value. $06 is write-only.
            _ => 0xff,
        }
    }

    pub fn write_gg(&mut self, port: u8, value: u8) {
        match port {
            1 => self.gg.parallel = value & 0x7f,
            2 => self.gg.direction = value,
            3 => self.gg.tx = value,
            5 => self.gg.serial = value & 0xf8,
            6 => self.gg.stereo = value,
            _ => (),
        }
    }

    #[must_use]
    pub const fn fm_enabled(&self) -> bool {
        top_audio::sms::fm_enabled(self.fm_control)
    }

    #[must_use]
    pub const fn psg_routes(&self, board: SmsBoard) -> [u8; 2] {
        board
            .audio_board()
            .psg_routes(self.gg.stereo, self.fm_control)
    }

    #[must_use]
    pub fn valid(&self, board: SmsBoard) -> bool {
        self.peripherals.iter().all(|device| device.valid(board))
            && (!(board.is_gg() || board.is_discrete_ti())
                || self.shutter.is_none() && self.picture_eye.is_none())
            && self.pause.level <= 1
            && (!self.reset || board.has_reset_button())
            && (self.fm_control == 0 || matches!(board, SmsBoard::SmsJapanNtsc))
            && (!(matches!(board, SmsBoard::Mark3Ntsc) || board.is_discrete_ti())
                || self.memory_control == 0 && self.control == 0xff)
            && self.pads[0] <= 0x3f
            && self.pads[1] <= 0x3f
            && self.gg.parallel <= 0x7f
            && self.gg.serial == self.gg.serial & 0xf8
            && if board.is_gg() {
                self.pause.level == 0 && self.pause.edge_id == 0 && self.pads[1] == 0
            } else {
                !self.start
            }
    }
}

#[derive(Clone, Copy)]
pub struct GgIo {
    parallel: u8,
    direction: u8,
    tx: u8,
    serial: u8,
    pub stereo: u8,
}

pod_struct!(GgIo {
    1 => parallel: u8, 2 => direction: u8, 3 => tx: u8,
    5 => serial: u8, 6 => stereo: u8,
});

impl GgIo {
    /// Sections 5.1 and 5.2 of the module header.
    const POWER_ON: Self = Self {
        // Sega calls the output latch indeterminate. $7F is the demo choice
        // and matches the pulled-up disconnected pins.
        parallel: 0x7f,
        // Port $02 starts at $FF: every pin is an input and NMI is off.
        direction: 0xff,
        // The idle transmit buffer and serial control are seeds (U-0444).
        tx: 0,
        serial: 0,
        // MacDonald lists $FF, every channel on both sides (single-source,
        // section 5.1).
        stereo: 0xff,
    };

    /// Blank target for a state decoder, which overwrites every field. Not a
    /// machine state: a board starts from `POWER_ON`.
    const BLANK: Self = Self {
        parallel: 0,
        direction: 0,
        tx: 0,
        serial: 0,
        stereo: 0,
    };

    fn parallel_pins(self) -> u8 {
        // Disconnected inputs are pulled high. Serial enables override the
        // parallel direction of PC5/PC4 with the idle-high RX/TX levels.
        let high = self.direction | (self.serial & 0x30);
        (self.parallel | high) & 0x7f
    }
}

impl Default for GgIo {
    fn default() -> Self {
        Self::BLANK
    }
}

#[derive(Clone, Copy)]
pub struct HostChangeState<K> {
    pub at: u64,
    pub kind: K,
    pub value: u32,
}

pod_struct!([K: top_state::Pod] HostChangeState<K> { 1 => at: u64, 2 => kind: K, 3 => value: u32 });

impl<K> HostChangeState<K> {
    /// A released input at tick zero.
    const fn blank(kind: K) -> Self {
        Self {
            at: 0,
            kind,
            value: 0,
        }
    }
}

impl<K: Default> Default for HostChangeState<K> {
    /// Blank target for decoding an occupied queue slot, which overwrites
    /// every field. The queue itself powers on empty.
    fn default() -> Self {
        Self::blank(K::default())
    }
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
pub enum InputKind {
    #[default]
    PadA,
    PadB,
    Pause,
    Start,
    PadAWithConsole,
    WarmReset,
    Reset,
    PadAWithReset,
    DebugColourSms,
    DebugColourGg,
    DebugColourGgUpper,
    ControlPadA,
    ControlPadB,
    PhaserA,
    PhaserB,
    PaddleA,
    PaddleB,
    SportsPadA,
    SportsPadB,
    ScContact,
}

// Keep the SMS/GG schema description byte-for-byte compatible. The new
// contact code is admitted only by the SC profile and its own File chunk.
impl top_state::Pod for InputKind {
    const WIRE: u8 = 13;
    const WIRE_LEN: usize = 1;

    fn put<W: top_state::Put>(&self, w: &mut W) {
        (*self as u8).put(w);
    }

    fn get<R: top_state::Get>(&mut self, r: &mut R) -> Result<(), top_state::StateError> {
        let mut value = 0u8;
        value.get(r)?;
        *self = Self::VALUES
            .as_slice()
            .get(usize::from(value))
            .copied()
            .ok_or(top_state::StateError::InvalidScalar)?;
        Ok(())
    }

    fn describe<W: top_state::Put>(w: &mut W) {
        describe_input(w, InputKind::SportsPadB as u8);
    }
}

fn describe_input<W: top_state::Put>(w: &mut W, last: u8) {
    w.put(b"enum(");
    <u8 as top_state::Pod>::describe(w);
    for value in 0..=last {
        top_state::Pod::put(&value, w);
    }
    w.put(b")");
}

#[derive(Clone, Copy, Default)]
pub struct SgInputKind(pub InputKind);

impl top_state::Pod for SgInputKind {
    const WIRE: u8 = InputKind::WIRE;
    const WIRE_LEN: usize = InputKind::WIRE_LEN;

    fn put<W: top_state::Put>(&self, w: &mut W) {
        self.0.put(w);
    }

    fn get<R: top_state::Get>(&mut self, r: &mut R) -> Result<(), top_state::StateError> {
        self.0.get(r)
    }

    fn describe<W: top_state::Put>(w: &mut W) {
        describe_input(w, InputKind::ScContact as u8);
    }
}

impl InputKind {
    const VALUES: [Self; 20] = [
        Self::PadA,
        Self::PadB,
        Self::Pause,
        Self::Start,
        Self::PadAWithConsole,
        Self::WarmReset,
        Self::Reset,
        Self::PadAWithReset,
        Self::DebugColourSms,
        Self::DebugColourGg,
        Self::DebugColourGgUpper,
        Self::ControlPadA,
        Self::ControlPadB,
        Self::PhaserA,
        Self::PhaserB,
        Self::PaddleA,
        Self::PaddleB,
        Self::SportsPadA,
        Self::SportsPadB,
        Self::ScContact,
    ];
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
pub enum InputKindV4 {
    #[default]
    PadA,
    PadB,
    Pause,
    Start,
    PadAWithConsole,
    WarmReset,
    Reset,
    PadAWithReset,
    DebugColourSms,
    DebugColourGg,
    DebugColourGgUpper,
    ControlPadA,
    ControlPadB,
    PhaserA,
    PhaserB,
    PaddleA,
    PaddleB,
}

pod_enum!(InputKindV4: u8 { PadA = 0, PadB = 1, Pause = 2, Start = 3, PadAWithConsole = 4, WarmReset = 5,
    Reset = 6, PadAWithReset = 7, DebugColourSms = 8, DebugColourGg = 9, DebugColourGgUpper = 10,
    ControlPadA = 11, ControlPadB = 12, PhaserA = 13, PhaserB = 14, PaddleA = 15, PaddleB = 16 });

pub type HostChange = HostChangeState<InputKind>;
pub type HostChangeV4 = HostChangeState<InputKindV4>;

impl From<HostChangeV4> for HostChange {
    fn from(old: HostChangeV4) -> Self {
        let kind = match old.kind {
            InputKindV4::PadA => InputKind::PadA,
            InputKindV4::PadB => InputKind::PadB,
            InputKindV4::Pause => InputKind::Pause,
            InputKindV4::Start => InputKind::Start,
            InputKindV4::PadAWithConsole => InputKind::PadAWithConsole,
            InputKindV4::WarmReset => InputKind::WarmReset,
            InputKindV4::Reset => InputKind::Reset,
            InputKindV4::PadAWithReset => InputKind::PadAWithReset,
            InputKindV4::DebugColourSms => InputKind::DebugColourSms,
            InputKindV4::DebugColourGg => InputKind::DebugColourGg,
            InputKindV4::DebugColourGgUpper => InputKind::DebugColourGgUpper,
            InputKindV4::ControlPadA => InputKind::ControlPadA,
            InputKindV4::ControlPadB => InputKind::ControlPadB,
            InputKindV4::PhaserA => InputKind::PhaserA,
            InputKindV4::PhaserB => InputKind::PhaserB,
            InputKindV4::PaddleA => InputKind::PaddleA,
            InputKindV4::PaddleB => InputKind::PaddleB,
        };
        Self {
            at: old.at,
            kind,
            value: old.value,
        }
    }
}

impl InputKind {
    #[must_use]
    pub const fn peripheral(self) -> Option<(usize, Device)> {
        Some(match self {
            Self::ControlPadA => (0, Device::Pad),
            Self::ControlPadB => (1, Device::Pad),
            Self::PhaserA => (0, Device::LightPhaser),
            Self::PhaserB => (1, Device::LightPhaser),
            Self::PaddleA => (0, Device::Paddle),
            Self::PaddleB => (1, Device::Paddle),
            Self::SportsPadA => (0, Device::SportsPad),
            Self::SportsPadB => (1, Device::SportsPad),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct HostChangeV2 {
    at: u64,
    kind: InputKindV2,
    value: u16,
}

pod_struct!(HostChangeV2 { 1 => at: u64, 2 => kind: InputKindV2, 3 => value: u16 });

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum InputKindV2 {
    #[default]
    PadA,
    PadB,
    Pause,
    Start,
    PadAWithConsole,
    WarmReset,
    Reset,
    PadAWithReset,
}

pod_enum!(InputKindV2: u8 { PadA = 0, PadB = 1, Pause = 2, Start = 3, PadAWithConsole = 4, WarmReset = 5, Reset = 6, PadAWithReset = 7 });

impl From<HostChangeV2> for HostChangeV3 {
    fn from(old: HostChangeV2) -> Self {
        let kind = match old.kind {
            InputKindV2::PadA => InputKindV3::PadA,
            InputKindV2::PadB => InputKindV3::PadB,
            InputKindV2::Pause => InputKindV3::Pause,
            InputKindV2::Start => InputKindV3::Start,
            InputKindV2::PadAWithConsole => InputKindV3::PadAWithConsole,
            InputKindV2::WarmReset => InputKindV3::WarmReset,
            InputKindV2::Reset => InputKindV3::Reset,
            InputKindV2::PadAWithReset => InputKindV3::PadAWithReset,
        };
        Self {
            at: old.at,
            kind,
            value: old.value,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum InputKindV3 {
    #[default]
    PadA,
    PadB,
    Pause,
    Start,
    PadAWithConsole,
    WarmReset,
    Reset,
    PadAWithReset,
    DebugColourSms,
    DebugColourGg,
    DebugColourGgUpper,
}

pod_enum!(InputKindV3: u8 { PadA = 0, PadB = 1, Pause = 2, Start = 3, PadAWithConsole = 4, WarmReset = 5,
    Reset = 6, PadAWithReset = 7, DebugColourSms = 8, DebugColourGg = 9, DebugColourGgUpper = 10 });

#[derive(Clone, Copy, Default)]
pub struct HostChangeV3 {
    at: u64,
    kind: InputKindV3,
    value: u16,
}

pod_struct!(HostChangeV3 { 1 => at: u64, 2 => kind: InputKindV3, 3 => value: u16 });

impl From<HostChangeV3> for HostChangeV4 {
    fn from(old: HostChangeV3) -> Self {
        let kind = match old.kind {
            InputKindV3::PadA => InputKindV4::PadA,
            InputKindV3::PadB => InputKindV4::PadB,
            InputKindV3::Pause => InputKindV4::Pause,
            InputKindV3::Start => InputKindV4::Start,
            InputKindV3::PadAWithConsole => InputKindV4::PadAWithConsole,
            InputKindV3::WarmReset => InputKindV4::WarmReset,
            InputKindV3::Reset => InputKindV4::Reset,
            InputKindV3::PadAWithReset => InputKindV4::PadAWithReset,
            InputKindV3::DebugColourSms => InputKindV4::DebugColourSms,
            InputKindV3::DebugColourGg => InputKindV4::DebugColourGg,
            InputKindV3::DebugColourGgUpper => InputKindV4::DebugColourGgUpper,
        };
        Self {
            at: old.at,
            kind,
            value: u32::from(old.value),
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum InputKindV1 {
    #[default]
    PadA,
    PadB,
    Pause,
    Start,
    PadAWithConsole,
    WarmReset,
}

pod_enum!(InputKindV1: u8 { PadA = 0, PadB = 1, Pause = 2, Start = 3, PadAWithConsole = 4, WarmReset = 5 });

#[derive(Clone, Copy, Default)]
pub struct HostChangeV1 {
    at: u64,
    kind: InputKindV1,
    value: u16,
}

pod_struct!(HostChangeV1 { 1 => at: u64, 2 => kind: InputKindV1, 3 => value: u16 });

impl From<HostChangeV1> for HostChangeV2 {
    fn from(old: HostChangeV1) -> Self {
        let kind = match old.kind {
            InputKindV1::PadA => InputKindV2::PadA,
            InputKindV1::PadB => InputKindV2::PadB,
            InputKindV1::Pause => InputKindV2::Pause,
            InputKindV1::Start => InputKindV2::Start,
            InputKindV1::PadAWithConsole => InputKindV2::PadAWithConsole,
            InputKindV1::WarmReset => InputKindV2::WarmReset,
        };
        Self {
            at: old.at,
            kind,
            value: old.value,
        }
    }
}

impl HostChange {
    /// # Panics
    /// Debug colour edits require board-specific packing before admission.
    #[must_use]
    pub fn new(at: u64, input: SmsInput) -> Self {
        if let SmsInput::Peripheral { port, input } = input {
            let port = usize::from(port == SmsPort::Two);
            let (kind, value) = match input {
                SmsPortInput::Pad => ([InputKind::ControlPadA, InputKind::ControlPadB][port], 0),
                SmsPortInput::LightPhaser { aim, trigger } => {
                    let coord = aim.map_or(Peripheral::OFFSCREEN, |(x, y)| {
                        u32::from(u16::from_le_bytes([x, y]))
                    });
                    (
                        [InputKind::PhaserA, InputKind::PhaserB][port],
                        coord | if trigger { Peripheral::TRIGGER } else { 0 },
                    )
                }
                SmsPortInput::Paddle { position, fire } => (
                    [InputKind::PaddleA, InputKind::PaddleB][port],
                    u32::from(position) | (u32::from(fire) << 8),
                ),
                SmsPortInput::SportsPad {
                    delta: [x, y],
                    buttons,
                } => (
                    [InputKind::SportsPadA, InputKind::SportsPadB][port],
                    u32::from_le_bytes([x.to_le_bytes()[0], y.to_le_bytes()[0], buttons & 3, 0]),
                ),
            };
            return Self { at, kind, value };
        }
        let (kind, value) = match input {
            SmsInput::PadA(held) => (InputKind::PadA, held & 0x3f),
            SmsInput::PadB(held) => (InputKind::PadB, held & 0x3f),
            SmsInput::PadAWithConsole { held, pressed } => (
                InputKind::PadAWithConsole,
                held & 0x3f | (u16::from(pressed) << 6),
            ),
            SmsInput::PadAWithReset { held, pause, reset } => (
                InputKind::PadAWithReset,
                held & 0x3f | (u16::from(pause) << 6) | (u16::from(reset) << 7),
            ),
            SmsInput::Pause(pressed) => (InputKind::Pause, u16::from(pressed)),
            SmsInput::Start(pressed) => (InputKind::Start, u16::from(pressed)),
            SmsInput::ScContact { contact, pressed } => (
                InputKind::ScContact,
                u16::from(contact.0) | (u16::from(pressed) << 7),
            ),
            SmsInput::Reset(pressed) => (InputKind::Reset, u16::from(pressed)),
            SmsInput::WarmReset => (InputKind::WarmReset, 0),
            SmsInput::Peripheral { .. } => unreachable!(),
            SmsInput::DebugColour { .. } => unreachable!("packed with board information"),
        };
        Self {
            at,
            kind,
            value: u32::from(value),
        }
    }

    #[must_use]
    pub const fn valid(self, board: SmsBoard) -> bool {
        if let Some((_, device)) = self.kind.peripheral() {
            return self.at != u64::MAX
                && !board.is_gg()
                && !board.is_discrete_ti()
                && (!matches!(board, SmsBoard::Mark3Ntsc)
                    || !matches!(device, Device::LightPhaser))
                && (!matches!(device, Device::SportsPad) || board.export_sms())
                && Peripheral::valid_sample(device, self.value);
        }
        self.at != u64::MAX
            && match self.kind {
                InputKind::PadA => self.value <= 0x3f,
                InputKind::PadAWithConsole => !board.is_sc() && self.value <= 0x7f,
                InputKind::PadAWithReset => board.has_reset_button() && self.value <= 0xff,
                InputKind::PadB => !board.is_gg() && self.value <= 0x3f,
                InputKind::Pause => !board.is_gg() && !board.is_sc() && self.value <= 1,
                InputKind::Start => board.is_gg() && self.value <= 1,
                InputKind::Reset => (board.has_reset_button() || board.is_sc()) && self.value <= 1,
                InputKind::ScContact => {
                    board.is_sc()
                        && self.value <= 0xff
                        && ScContact::from_id(self.value.to_le_bytes()[0] & 0x7f).is_some()
                }
                InputKind::WarmReset => self.value == 0,
                InputKind::DebugColourSms => {
                    !board.is_gg() && !board.is_discrete_ti() && self.value <= 0x7ff
                }
                InputKind::DebugColourGg | InputKind::DebugColourGgUpper => {
                    board.is_gg() && self.value <= 0xffff
                }
                _ => false,
            }
    }
}

/// Wired SC keyboard contact, identified by its physical matrix row and bit.
/// Bits 0–7 are PPI A, bits 8–11 are PPI B. RESET is a separate input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScContact(u8);

impl ScContact {
    pub const WIRED: [u16; 7] = [0x1ff, 0x1ff, 0x1ff, 0x1ff, 0x1ef, 0x96f, 0xf6f];
    pub const SHIFT: Self = Self(6 * 16 + 11);

    #[must_use]
    pub const fn new(row: u8, bit: u8) -> Option<Self> {
        if row >= 7 || bit >= 12 || Self::WIRED[row as usize] & (1 << bit) == 0 {
            return None;
        }
        Some(Self(row * 16 + bit))
    }

    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        Self::new(id >> 4, id & 15)
    }

    #[must_use]
    pub const fn id(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy)]
pub struct ScIo {
    mode: u8,
    latches: [u8; 3],
    pub contacts: [u16; 7],
    pub bus_read_fired: bool,
}

pod_struct!(ScIo {
    1 => mode: u8, 2 => latches: [u8; 3], 3 => contacts: [u16; 7], 4 => bus_read_fired: bool,
});

// The cold image, so that no path can build the all-zero one: mode 0 is not a
// word the 8255A can hold, and `valid` refuses it.
impl Default for ScIo {
    fn default() -> Self {
        Self::COLD
    }
}

impl ScIo {
    pub const COLD: Self = Self {
        mode: 0x9b,
        latches: [0; 3],
        contacts: [0; 7],
        bus_read_fired: false,
    };

    #[must_use]
    pub fn valid(&self, bus_read_enabled: bool) -> bool {
        self.mode & 0x80 != 0
            && (!self.bus_read_fired || bus_read_enabled)
            && self
                .contacts
                .iter()
                .zip(ScContact::WIRED)
                .all(|(&held, mask)| held & !mask == 0)
    }

    /// # Panics
    /// The encoded contact must name one of the seven keyboard rows.
    pub fn set_contact(&mut self, value: u8) {
        let row = usize::from((value >> 4) & 7);
        let mask = 1 << (value & 15);
        self.contacts[row] &= !mask;
        if value & 0x80 != 0 {
            self.contacts[row] |= mask;
        }
    }

    fn c_pins(&self) -> u8 {
        // Undriven pins read high. No printer or cassette device is fitted.
        let lower = if self.mode & 1 != 0 { 0x0f } else { 0 };
        let upper = if self.mode & 8 != 0 { 0xf0 } else { 0 };
        self.latches[2] | lower | upper
    }

    #[must_use]
    pub fn read(&self, port: u8, pads: [u8; 2], cont_low: bool) -> u8 {
        let row = usize::from(self.c_pins() & 7);
        let [a, b] = if row == 7 {
            pads
        } else {
            (!self.contacts[row]).to_le_bytes()
        };
        match port & 3 {
            0 if self.mode & 0x10 != 0 => a,
            1 if self.mode & 2 != 0 => (b & 15) | 0x80 | if cont_low { 0 } else { 0x10 },
            p @ (0 | 1) => self.latches[usize::from(p)],
            2 => self.c_pins(),
            _ => 0xff,
        }
    }

    pub fn write(&mut self, port: u8, value: u8) {
        match port & 3 {
            p @ 0..=2 => self.latches[usize::from(p)] = value,
            _ if value & 0x80 != 0 => {
                // Keep the entire mode word in state. Only mode-0 pin
                // behavior is modeled, even if software requests handshakes.
                self.mode = value;
                self.latches = [0; 3];
            }
            _ => {
                let bit = (value >> 1) & 7;
                self.latches[2] = (self.latches[2] & !(1 << bit)) | ((value & 1) << bit);
            }
        }
    }
}
