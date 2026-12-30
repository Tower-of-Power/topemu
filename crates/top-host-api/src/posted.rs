// SPDX-License-Identifier: MPL-2.0
//! Frames that a program posts, on a machine without a raster (ADR-0098).
//!
//! 1. A frame step ends at every edge of a fixed grid in guest time, whether
//!    or not the program posted. Movies, run-ahead, rewind and frame advance
//!    count these steps.
//! 2. A step shows the image posted last before its edge. A post on the tick
//!    of an edge belongs to the next step.
//! 3. A step without a post is a repeat, but only while the host still holds
//!    the image that the machine shows ([`PostedFrames`]).
//!
//! The grid is a constant of the family and the image is machine state. The
//! count of posts here is neither: it is a note of the session and is never
//! saved, hashed or shown to the guest.

use core::num::NonZeroU64;

/// The edges at which the frame steps of a posting machine end: the multiples
/// of one period, from the zero of the time that the machine's cuts carry.
///
/// It holds no position. The step of a tick follows from the tick alone, so a
/// run that stops anywhere, or loads a state, ends its steps on the same ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldGrid {
    period: NonZeroU64,
}

impl FieldGrid {
    /// `period` is the length of a frame step in ticks of the family's domain.
    #[must_use]
    pub const fn new(period: NonZeroU64) -> Self {
        Self { period }
    }

    /// The frame step that `tick` belongs to, counted from zero. A tick on an
    /// edge belongs to the step that starts there.
    #[must_use]
    pub const fn step_of(self, tick: u64) -> u64 {
        tick / self.period.get()
    }

    /// The end of the step that `tick` belongs to: the first edge after it. It
    /// is also the edge that shows an image posted at `tick`.
    ///
    /// `None` if the edge does not fit the tick count. A domain that ends
    /// earlier still checks its own horizon (ADR-0094 §2).
    #[must_use]
    pub const fn edge_after(self, tick: u64) -> Option<u64> {
        let period = self.period.get();
        (tick - tick % period).checked_add(period)
    }
}

/// What a session gives the host for a frame step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum PostedPicture {
    /// The whole image, as [`crate::VideoOut::Software`].
    Whole,
    /// [`crate::VideoOut::Duplicate`]: the host holds this image already.
    Repeat,
}

/// A session's note of which image the host holds (ADR-0063 §12.4). It counts
/// posts and never compares pixels.
///
/// ```
/// use top_host_api::posted::{PostedFrames, PostedPicture};
///
/// let mut frames = PostedFrames::default();
/// frames.post();
/// assert_eq!(frames.present(), PostedPicture::Whole);
/// assert_eq!(frames.present(), PostedPicture::Repeat);
///
/// // Run-ahead: the prediction posts, and the machine takes it back.
/// let before = frames.posts();
/// frames.post();
/// assert_eq!(frames.present(), PostedPicture::Whole);
/// frames.roll_back(before);
/// assert_eq!(frames.present(), PostedPicture::Whole);
/// ```
#[derive(Debug, Default)]
pub struct PostedFrames {
    posts: u64,
    /// The count of posts at the last picture handed out, while the host's
    /// picture is still one that the machine can show.
    handed: Option<u64>,
}

impl PostedFrames {
    /// The program posted an image. Call it for each post, in steps that show
    /// nothing and in the discarded part of a run-ahead too.
    pub const fn post(&mut self) {
        self.posts += 1;
    }

    /// Posts seen by this session. The count never goes back: not in a load, a
    /// rewind or a rollback. So a post made after one of them cannot take the
    /// number of a post made before it.
    #[must_use]
    pub const fn posts(&self) -> u64 {
        self.posts
    }

    /// Hand out the picture of a frame step. Call it only for a call that asks
    /// for video, and give the host what it says.
    pub const fn present(&mut self) -> PostedPicture {
        if matches!(self.handed, Some(posts) if posts == self.posts) {
            return PostedPicture::Repeat;
        }
        self.handed = Some(self.posts);
        PostedPicture::Whole
    }

    /// The machine went back to the point where [`Self::posts`] was `before`,
    /// and discarded what it ran since: the end of a run-ahead.
    ///
    /// If that part posted, the host may hold an image that the machine no
    /// longer has. The next picture is then whole.
    pub const fn roll_back(&mut self, before: u64) {
        if self.posts != before {
            self.handed = None;
        }
    }

    /// The next picture is whole. For a power-on, a reset, a state load, a
    /// rewind, and a change of an option or a debugger layer that changes the
    /// picture.
    pub const fn invalidate(&mut self) {
        self.handed = None;
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use top_time::ZeeboTimebase;

    use super::*;

    const FIELD: u64 = ZeeboTimebase::FIELD;
    const GRID: FieldGrid = FieldGrid::new(NonZeroU64::new(FIELD).unwrap());

    #[test]
    fn a_post_on_an_edge_belongs_to_the_next_step() {
        for step in [0, 1, 59_999, 60_000 * 86_400] {
            let start = step * FIELD;
            for tick in [start, start + 1, start + FIELD - 1] {
                assert_eq!(GRID.step_of(tick), step, "{tick}");
                assert_eq!(GRID.edge_after(tick), Some(start + FIELD), "{tick}");
            }
        }
    }

    #[test]
    fn the_grid_ends_where_the_tick_count_does() {
        let last = u64::MAX - u64::MAX % FIELD;
        assert_eq!(GRID.edge_after(last - 1), Some(last));
        assert_eq!(GRID.edge_after(last), None);
        assert_eq!(GRID.edge_after(u64::MAX), None);
        let ticks = FieldGrid::new(NonZeroU64::MIN);
        assert_eq!(ticks.edge_after(u64::MAX - 1), Some(u64::MAX));
        assert_eq!(ticks.edge_after(u64::MAX), None);
    }

    /// 60,000 steps are 1,001 seconds: no error adds up.
    #[test]
    fn zeebo_steps_keep_the_exact_field_rate() {
        let mut tick = 0;
        for _ in 0..60_000 {
            tick = GRID.edge_after(tick).unwrap();
        }
        assert_eq!(tick, 1_001 * ZeeboTimebase::TICKS_PER_SECOND);
    }

    /// Run a program that posts at `posts` until `end`, and stop at each of
    /// `stops` on the way. Return the end, the image and the mark of each step.
    /// Image `n` is the one of post `n`, and 0 is the image before any post.
    fn steps(posts: &[u64], stops: &[u64], end: u64) -> Vec<(u64, usize, PostedPicture)> {
        let (mut now, mut image) = (0, 0);
        let mut frames = PostedFrames::default();
        let mut shown = Vec::new();
        while now < end {
            let edge = GRID.edge_after(now).unwrap();
            let stop = stops.iter().copied().find(|&stop| stop > now);
            now = stop.map_or(edge, |stop| stop.min(edge));
            // Everything before `now` has run. A post on `now` has not.
            while posts.get(image).is_some_and(|&post| post < now) {
                image += 1;
                frames.post();
            }
            if now == edge {
                shown.push((edge, image, frames.present()));
            }
        }
        shown
    }

    #[test]
    fn a_step_shows_its_last_post_or_repeats() {
        use PostedPicture::{Repeat, Whole};
        let posts = [
            // Nothing in step 0, one post in step 1, three in step 2.
            FIELD + 5,
            2 * FIELD,
            2 * FIELD + 1,
            3 * FIELD - 1,
            // On the edge that ends step 3, so in step 4.
            4 * FIELD,
        ];
        let expected = [
            (FIELD, 0, Whole),
            (2 * FIELD, 1, Whole),
            (3 * FIELD, 4, Whole),
            (4 * FIELD, 4, Repeat),
            (5 * FIELD, 5, Whole),
            (6 * FIELD, 5, Repeat),
            (7 * FIELD, 5, Repeat),
        ];
        assert_eq!(steps(&posts, &[], 7 * FIELD), expected);
        // Stops between, on and beside posts and edges change nothing.
        let stops = [
            1,
            FIELD,
            FIELD + 5,
            FIELD + 6,
            2 * FIELD + 1,
            3 * FIELD - 1,
            4 * FIELD - 1,
            4 * FIELD,
            4 * FIELD + 1,
        ];
        assert_eq!(steps(&posts, &stops, 7 * FIELD), expected);
    }

    #[test]
    fn the_steps_do_not_depend_on_the_posts() {
        let ends = |posts: &[u64]| -> Vec<u64> {
            let steps = steps(posts, &[], 50 * FIELD);
            steps.into_iter().map(|(end, ..)| end).collect()
        };
        let quiet = ends(&[]);
        assert_eq!(quiet.len(), 50);
        let busy: Vec<u64> = (0..50 * FIELD).step_by(100_003).collect();
        assert_eq!(ends(&busy), quiet);
        let slow: Vec<u64> = (0..50 * FIELD).step_by(35_235_200).collect();
        assert_eq!(ends(&slow), quiet);
    }

    #[test]
    fn a_new_timeline_starts_with_a_whole_picture() {
        let mut frames = PostedFrames::default();
        // Before the first post too.
        assert_eq!(frames.present(), PostedPicture::Whole);
        assert_eq!(frames.present(), PostedPicture::Repeat);
        frames.post();
        assert_eq!(frames.present(), PostedPicture::Whole);
        frames.invalidate();
        assert_eq!(frames.posts(), 1, "the count does not go back");
        assert_eq!(frames.present(), PostedPicture::Whole);
        assert_eq!(frames.present(), PostedPicture::Repeat);
    }

    #[test]
    fn a_post_that_no_call_showed_is_not_lost() {
        let mut frames = PostedFrames::default();
        assert_eq!(frames.present(), PostedPicture::Whole);
        // A step with `video: false` posts and does not present.
        frames.post();
        assert_eq!(frames.present(), PostedPicture::Whole);
    }

    /// Every run of five steps in which the real step posts or not, the
    /// prediction posts or not, and the call asks for video or not. A repeat
    /// always means the image that the host holds.
    #[test]
    fn a_repeat_is_right_in_every_short_run_ahead() {
        const STEPS: u32 = 5;
        let mut repeats = 0;
        for script in 0..8_u32.pow(STEPS) {
            let mut frames = PostedFrames::default();
            // Each post makes an image of its own.
            let (mut image, mut newest, mut host) = (0, 0, None);
            for step in 0..STEPS {
                let choice = script >> (3 * step);
                let (posts, predicts, video) = (choice & 1 != 0, choice & 2 != 0, choice & 4 != 0);
                if posts {
                    newest += 1;
                    image = newest;
                    frames.post();
                }
                let before = frames.posts();
                let mut ahead = image;
                if predicts {
                    newest += 1;
                    ahead = newest;
                    frames.post();
                }
                if video {
                    match frames.present() {
                        PostedPicture::Whole => host = Some(ahead),
                        PostedPicture::Repeat => {
                            repeats += 1;
                            assert_eq!(host, Some(ahead), "{script:#o}, step {step}");
                        }
                    }
                }
                // The image is machine state, so it goes back.
                frames.roll_back(before);
            }
        }
        assert!(repeats > 0);
    }
}
