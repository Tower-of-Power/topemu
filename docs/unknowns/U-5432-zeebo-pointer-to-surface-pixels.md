---
system: zeebo
component: "Graphics core"
question: "What does a pointer to the OpenGL ES colour buffer show and change: its pitch and row order, how long it stays valid across a post, when drawing must be finished, and is the buffer the same memory as the device bitmap?"
impact: medium
impact_note: "the points where queued drawing must be settled; games that mix 2D drawing with 3D"
filed_from: "[ADR-0068](../adr/0068-rendering-numbers-threads-and-gpu.md) O9"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5432 — Graphics core: pointer to surface pixels

- **Question** — What does a pointer to the OpenGL ES colour buffer show and change: its pitch and row order, how long it stays valid across a post, when drawing must be finished, and is the buffer the same memory as the device bitmap?
- **Why it matters** — A title can reach pixels without a call that the renderer sees. Drawing that is still queued must be settled first (ADR-0068 §3.2, Q3), and a write through the pointer must show in later drawing.
- **What the references say** — There are two ways to a pointer.
  - *2D.* The BREW 4.0.2 API reference documents that the device bitmap can be asked for its device-independent form, whose public members give the pixels, the pitch (which may be negative) and the format; the request may be refused, and the bitmap must be invalidated after a direct write. The Zeebo developer guide lists both interfaces as supported (appendix A). Confidence: official for the interface; no source says that this console grants the request, except that public homebrew relies on it.
  - *3D.* The vendor's extension `EGL_QUALCOMM_get_color_buffer` has one function without arguments that returns a pointer. A forum answer by the vendor's staff says that `glFinish` must come first, and reads the pointer again for every frame. The Zeebo developer guide 0.97 (§7.1.2) calls the extension deprecated, with limited support left, and advises the draw-texture extension in its place. Confidence: official that it exists here; one staff answer about other devices for its use. No specification of it was found.
  - The native window of `eglCreateWindowSurface` is such a device-independent bitmap. Nothing was found that says whether drawing by OpenGL ES shows in its pixels. A user's report about a telephone, where 2D drawn before the post was not visible, suggests two separate buffers. The guide describes the colour buffer as two buffers in main memory (§7.4.1).
- **How it could be settled** — A probe applet on a console: draw, call `glFinish`, print the pointer over several posts, read it, write through it, and compare with the pixels of the device bitmap.
- **Current implementation choice** — So the answer to O9 is yes. The first machine has the 2D pointer only: the device bitmap is guest memory apart from the colour buffer of `top-gles1`. The extension is not offered in the EGL extension string, and a request for its interface stops the machine with a diagnostic. If a title needs it, the colour buffer gets a place in guest memory, and each guest access to that range becomes a settle point.
