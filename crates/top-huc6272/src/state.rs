// SPDX-License-Identifier: MPL-2.0
use top_state::{MemId, StateError, file::Schema, pod_struct};

use crate::{
    BG_PROGRAM_SLOTS, CLOCKS_PER_LINE, LINE_PIXELS, rainbow::Rainbow, scsi_dma::Dma, scsi_pio::Pio,
    sound::Sound,
};

/// KING's scalar chunk. KRAM is a separate volatile memory block.
pub const CHUNK: [u8; 4] = *b"KING";
pub const VERSION: u16 = 2;
pub const SCHEMA: Schema<KingState> = Schema {
    tag: CHUNK,
    version: VERSION,
    previous: Some(migrate_v1),
};
pub const KRAM_ID: MemId = MemId {
    path: CHUNK,
    key: 1,
};

pub(crate) const REGISTER_COUNT: usize = 0x62;
pub(crate) const FIRST_LATCHED: usize = 0x20;
const LATCHED_COUNT: usize = 0x3e - FIRST_LATCHED;

#[derive(Clone, Copy, Default)]
pub(crate) struct Request {
    pub word: u32,
    pub data: Option<u16>,
}
pod_struct!(Request {
    1 => word: u32 => 0..0x8_0000,
    2 => data: Option<u16>,
});

#[derive(Clone, Copy, Default)]
pub(crate) struct Bat {
    pub tag: i16,
    pub ready: i16,
    pub word: u16,
}

pod_struct!(Bat {
    1 => tag: i16,
    2 => ready: i16,
    3 => word: u16,
});

#[derive(Clone, Copy)]
pub(crate) struct Fetch {
    pub bat: [Bat; 4],
    pub words: [u16; 8],
    pub palettes: [u8; 8],
    pub count: u8,
    pub pair_tag: i16,
    pub pair_luma: u16,
}

impl Fetch {
    pub const EMPTY: Self = Self {
        bat: [Bat {
            tag: i16::MIN,
            ready: 0,
            word: 0,
        }; 4],
        words: [0; 8],
        palettes: [0; 8],
        count: 0,
        pair_tag: i16::MIN,
        pair_luma: 0,
    };
}

pod_struct!(Fetch {
    1 => bat: [Bat; 4],
    2 => words: [u16; 8],
    3 => palettes: [u8; 8],
    4 => count: u8 => 0..9,
    5 => pair_tag: i16,
    6 => pair_luma: u16,
});

// Keep the v1 field order and descriptors in one place. New engines append
// fields in v2; a v1 image had programmable latches but no running engines.
macro_rules! king_state {
    ($($id:literal => $name:ident: $ty:ty $(=> $lo:tt .. $hi:tt)?),+ $(,)?) => {
        #[derive(Clone, Copy)]
        struct KingStateV1 {
            $($name: $ty),+
        }

        pod_struct!(KingStateV1 {
            $($id => $name: $ty $(=> $lo .. $hi)?),+
        });

        /// Complete scalar continuation, including KRAM and transfer engine requests.
        #[derive(Clone, Copy)]
        pub struct KingState {
            $(pub(crate) $name: $ty),+,
            pub(crate) pio: Pio,
            pub(crate) dma: Dma,
            pub(crate) sound: Sound,
            pub(crate) rainbow: Rainbow,
        }

        pod_struct!(KingState {
            $($id => $name: $ty $(=> $lo .. $hi)?),+,
            19 => pio: Pio,
            20 => dma: Dma,
            21 => sound: Sound,
            22 => rainbow: Rainbow,
        });

        fn migrate_v1(
            prior: top_state::file::Prior<'_>,
            state: &mut KingState,
        ) -> Result<(), top_state::file::Error> {
            const V1_SCHEMA: Schema<KingStateV1> = Schema {
                tag: CHUNK,
                version: 1,
                previous: None,
            };
            let mut old = KingStateV1 { $($name: KingState::COLD.$name),+ };
            prior.decode(&V1_SCHEMA, &mut old)?;
            *state = KingState { $($name: old.$name),+, ..KingState::COLD };
            // V1 could latch an enable without any SoundBox engine present.
            state.sound.start_enabled(&state.regs, 0);
            Ok(())
        }
    };
}

king_state! {
    1 => index: u8 => 0..128,
    2 => regs: [u32; REGISTER_COUNT],
    3 => program: [u16; BG_PROGRAM_SLOTS],
    4 => priority: u16,
    5 => latched: [u16; LATCHED_COUNT],
    6 => clock: u16 => 0..CLOCKS_PER_LINE,
    7 => raster: u16 => 0..263,
    8 => long_field: bool,
    9 => pending: u16,
    10 => dma_end: bool,
    11 => sound_flags: u8,
    12 => subcode: u8,
    13 => scsi_data: u8,
    14 => scsi_lines: u8,
    15 => requests: [Option<Request>; 4],
    16 => results: [Option<u16>; 4],
    17 => fetch: [Fetch; 4],
    18 => pixels: [[u32; LINE_PIXELS]; 4],
}

impl KingState {
    pub(crate) const COLD: Self = Self {
        index: 0,
        regs: {
            let mut regs = [0; REGISTER_COUNT];
            regs[0x0a] = 0x3_ffff;
            regs
        },
        program: [0; BG_PROGRAM_SLOTS],
        priority: 0,
        latched: [0; LATCHED_COUNT],
        clock: 0,
        raster: 0,
        long_field: false,
        pending: 0,
        dma_end: false,
        sound_flags: 0,
        subcode: 0,
        scsi_data: 0,
        scsi_lines: 0,
        requests: [None; 4],
        results: [None; 4],
        fetch: [Fetch::EMPTY; 4],
        pixels: [[0; LINE_PIXELS]; 4],
        pio: Pio::IDLE,
        dma: Dma::IDLE,
        sound: Sound::IDLE,
        rainbow: Rainbow::IDLE,
    };

    /// # Errors
    /// Rejects inconsistent register and transport continuations.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.regs.iter().enumerate().any(|(index, &value)| {
            let mask = if index == 0x0a { 0x3_ffff } else { crate::king::register_mask(index) };
            value & !mask != 0
        }) || self.program.iter().any(|&slot| slot > 0x1ff)
            || self.priority > 0x1fff
            || self.pending & !0x7c00 != 0
            || self.sound_flags > 15
            || !self.dma.valid()
            || !self.sound.valid()
            || !self.rainbow.valid()
            || self.dma.waiting() && !self.kram_continuation(crate::KramClient::Scsi, true)
            || self.sound.requested() && !self.kram_continuation(crate::KramClient::SoundBox, false)
            || self.rainbow.requested() && !self.kram_continuation(crate::KramClient::Rainbow, false)
            || self.requests.iter().zip(self.results).any(|(request, result)| {
                request.is_some() && result.is_some()
            })
            || self.fetch.iter().any(|fetch| {
                fetch.palettes.iter().any(|&palette| palette > 15)
            })
            || self.pixels.iter().flatten().any(|&pixel| {
                !matches!(pixel, 0 | 0x0100_0001..=0x0100_00ff | 0x0201_0000..=0x02ff_ffff)
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
    /// The combined interrupt level carried by this continuation.
    #[must_use]
    pub const fn irq_level(&self) -> bool {
        self.pending != 0 || self.scsi_lines & 0x80 != 0
    }

    fn kram_continuation(&self, client: crate::KramClient, write: bool) -> bool {
        self.results[client as usize].is_some()
            || self.requests[client as usize].is_some_and(|request| request.data.is_some() == write)
    }
}
