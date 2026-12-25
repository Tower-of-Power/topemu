---
system: zeebo
component: "Video"
question: "When is a posted frame taken by the display processor relative to the 60000/1001 Hz field, can a swap block, and what does a viewer see above 35 frames per second?"
impact: high
impact_note: "frame pacing of every game; the meaning of one frame in movies and run-ahead"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5430 — Video: frame post and pacing

- **Question** — When is a posted frame taken by the display processor relative to the 60000/1001 Hz field, can a swap block, and what does a viewer see above 35 frames per second?
- **Why it matters** — Frame pacing of every game; the meaning of one frame in movies and run-ahead.
- **What the references say** — The developer guide says the display processor copies the buffer when the graphics core signals a frame, that there is no 2D/3D synchronisation, and that games must stay at or below 35 frames per second to avoid flicker.
- **How it could be settled** — A capture of the composite output of a console running a probe applet that swaps at controlled rates.
- **Current implementation choice** — A posted frame becomes visible at the next field boundary of a 60000/1001 Hz grid; a swap never blocks, whatever interval `eglSwapInterval` asked for (the interval is kept, from 0 to 1, because the console's range is not documented); the cost charged to the applet for a swap is a constant of the pacing model with its own version.
