# Surfaceless OpenGL conformance

The Linux backend loads `libEGL.so.1` at runtime. It requests OpenGL 3.3 core
and binds neither a draw surface nor a read surface in EGL. It renders to an
RGBA8 framebuffer and returns top-row-first RGBA8 from that framebuffer.

From the workspace root, the same test checks both drivers and asserts the renderer reported
by each context, including the context created after recovery.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY -u TOP_GL_RENDER_NODE \
  LIBGL_ALWAYS_SOFTWARE=1 MESA_GL_VERSION_OVERRIDE=3.3 \
  cargo test --locked -p top-gfx-gl surfaceless_conformance -- --ignored --nocapture

env -u DISPLAY -u WAYLAND_DISPLAY -u LIBGL_ALWAYS_SOFTWARE \
  TOP_GL_RENDER_NODE=/dev/dri/renderD128 MESA_GL_VERSION_OVERRIDE=3.3 \
  cargo test --locked -p top-gfx-gl surfaceless_conformance -- --ignored --nocapture
```

The Radeon run selects the EGL device by its DRM render-node path. The test
compares source and painter read-backs against the CPU reference. It checks
surface retirement and injects a graphics-reset result to exercise context
recreation, retirement of old textures and recovery of the egui font atlas.

## Shader corpus

Run `tools/shader-corpus.sh` from the workspace for llvmpipe, or
`tools/shader-corpus.sh /dev/dri/renderD128` for the Radeon. The gate
compiles and draws each built-in Slang preset and checks encoded,
premultiplied composition over a filtered game pixel. The headless app
also compares the composed output after three separate preset failures and
checks the retained VID2 and AUD1 digests with filtering off and on.

Headless scripts can select the backend with `"opengl": {}` and a preset with
`"opengl": {"shader": {"built_in": "scanlines"}}`. The built-in names are
`scanlines`, [`crt-beam`](../../docs/research/crt-scanlines-hdr.md), `scale2x`
and `scale4x`. To load a Slang preset from disk, use
`"opengl": {"shader": {"file": "example.slangp"}}`. Relative paths are
resolved from the script's directory.
