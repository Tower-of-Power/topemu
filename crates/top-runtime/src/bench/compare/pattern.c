/* SPDX-License-Identifier: MPL-2.0
 * A software core for the comparison tests. Only the ABI types it uses,
 * following top-libretro-abi/src/lib.rs. No external header or system files.
 */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

struct info { const char *name, *version, *extensions; bool fullpath, block; };
struct game { const char *path; const void *data; size_t size; const char *meta; };
struct geometry { unsigned w, h, max_w, max_h; float aspect; };
struct timing { double fps, rate; };
struct av { struct geometry geometry; struct timing timing; };
struct descriptor {
    uint64_t flags;
    void *ptr;
    size_t offset, start, select, disconnect, len;
    const char *space;
};
struct map { const struct descriptor *regions; unsigned count; };

static bool (*environment)(unsigned, void *);
static void (*video)(const void *, unsigned, unsigned, size_t);
static size_t (*audio)(const int16_t *, size_t);
static void (*poll)(void);
static int16_t (*input)(unsigned, unsigned, unsigned, unsigned);
static uint64_t field;
static unsigned fps;
static uint8_t ram[9];

unsigned retro_api_version(void) { return 1; }
void retro_get_system_info(struct info *out) {
    *out = (struct info){"Bench pattern", "1", "bin", false, false};
}
void retro_set_environment(bool (*cb)(unsigned, void *)) { environment = cb; }
void retro_set_video_refresh(void (*cb)(const void *, unsigned, unsigned, size_t)) { video = cb; }
void retro_set_audio_sample(void (*cb)(int16_t, int16_t)) { (void)cb; }
void retro_set_audio_sample_batch(size_t (*cb)(const int16_t *, size_t)) { audio = cb; }
void retro_set_input_poll(void (*cb)(void)) { poll = cb; }
void retro_set_input_state(int16_t (*cb)(unsigned, unsigned, unsigned, unsigned)) { input = cb; }
void retro_set_controller_port_device(unsigned port, unsigned device) { (void)port; (void)device; }
void retro_init(void) {}
void retro_deinit(void) {}
void retro_reset(void) { field = 0; }
void retro_unload_game(void) {}
void retro_cheat_reset(void) {}
void retro_cheat_set(unsigned i, bool on, const char *code) { (void)i; (void)on; (void)code; }
void *retro_get_memory_data(unsigned id) { (void)id; return NULL; }
size_t retro_get_memory_size(unsigned id) { (void)id; return 0; }
size_t retro_serialize_size(void) { return 0; }
bool retro_serialize(void *p, size_t n) { (void)p; (void)n; return false; }
bool retro_unserialize(const void *p, size_t n) { (void)p; (void)n; return false; }

bool retro_load_game(const struct game *game) {
    if (!game || !game->data || !game->size)
        return false;
    fps = game->size == 1 ? *(const uint8_t *)game->data : 60;
    field = 0;
    /* Before the first field, report whether the core saw a save directory
       at load time in the first mapped byte. */
    const char *save_dir = NULL;
    if (!environment(31, &save_dir))
        return false;
    ram[1] = save_dir != NULL;
    int xrgb8888 = 1;
    bool duplicate = false;
    static const struct descriptor counter = {6, ram, 1, 0, 0, 0, 8, "WRAM"};
    struct map map = {&counter, 1};
    return environment(10, &xrgb8888) && environment(3, &duplicate) && duplicate
        && environment(0x10000 | 51, NULL)
        && environment(0x10000 | 36, &map);
}

void retro_get_system_av_info(struct av *out) {
    *out = (struct av){{64, 48, 64, 48, 0}, {fps, 48000}};
}

void retro_run(void) {
    poll();
    unsigned pad = (uint16_t)input(0, 1, 0, 256);
    /* The same moving tiles as top-test-pattern, with a different high
       byte and two padding words per row. Pad B changes one blue channel. */
    uint32_t pixels[48][66];
    for (unsigned y = 0; y < 48; y++)
        for (unsigned x = 0; x < 64; x++)
            pixels[y][x] = (((x + field) / 8 + y / 8) & 1) ? 0xff28476e : 0xffe2a44b;
    pixels[0][0] += pad & 1;
    if (pad & 512)
        video(pixels, 64, 48, 1); /* Invalid pitch. */
    else if (pad & 16)
        video(NULL, 64, 48, 0);
    else if (!(pad & 32))
        video(pixels, pad & 64 ? 63 : 64, 48, sizeof pixels[0]);
    if (pad & 1024)
        video(pixels, 64, 48, sizeof pixels[0]);

    /* A flips polarity on the corresponding channel. Y changes the level
       and Select shortens the field. Two callbacks per run. */
    int16_t pcm[800 * 2];
    for (unsigned i = 0; i < 800; i++) {
        pcm[i * 2] = (pad & 256 ? -1 : 1) * (4096 + (pad & 2));
        pcm[i * 2 + 1] = input(1, 1, 0, 8) ? -4096 : 4096;
    }
    audio(pcm, 400);
    audio(pcm + 800, pad & 4 ? 399 : 400);

    field++;
    for (unsigned i = 0; i < 8; i++)
        ram[8 - i] = (uint8_t)(field >> (8 * i));
    if (pad & 8)
        ram[8] ^= 1;
    if (pad & 128)
        environment(7, NULL);
}
