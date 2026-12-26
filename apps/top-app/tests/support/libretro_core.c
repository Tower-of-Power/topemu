/* SPDX-License-Identifier: MPL-2.0 */
/* A software core for the CLI and MCP tests. Only the ABI subset used by
 * this fixture is declared here, following crates/top-libretro-abi/src/lib.rs. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct system_info {
    const char *name, *version, *extensions;
    bool fullpath, block_extract;
};
struct game_info {
    const char *path;
    const void *data;
    size_t size;
    const char *meta;
};
struct av_info {
    struct { unsigned width, height, max_width, max_height; float aspect; } geometry;
    struct { double fps, rate; } timing;
};
struct descriptor {
    uint64_t flags;
    void *ptr;
    size_t offset, start, select, disconnect, len;
    const char *addrspace;
};
struct variable { const char *key, *value; };
struct memory_map { const struct descriptor *regions; unsigned count; };

static bool (*environment)(unsigned, void *);
static void (*video)(const void *, unsigned, unsigned, size_t);
static size_t (*audio)(const int16_t *, size_t);
static void (*poll)(void);
static int16_t (*input)(unsigned, unsigned, unsigned, unsigned);
static uint8_t ram[4];

unsigned retro_api_version(void) { return 1; }
void retro_set_environment(bool (*f)(unsigned, void *)) { environment = f; }
void retro_set_video_refresh(void (*f)(const void *, unsigned, unsigned, size_t)) { video = f; }
void retro_set_audio_sample(void (*f)(int16_t, int16_t)) { (void)f; }
void retro_set_audio_sample_batch(size_t (*f)(const int16_t *, size_t)) { audio = f; }
void retro_set_input_poll(void (*f)(void)) { poll = f; }
void retro_set_input_state(int16_t (*f)(unsigned, unsigned, unsigned, unsigned)) { input = f; }
void retro_set_controller_port_device(unsigned port, unsigned device) { (void)port; (void)device; }
void retro_get_system_info(struct system_info *info) {
    *info = (struct system_info){"Pad and frame counter", "1", "sms", false, false};
}
void retro_get_system_av_info(struct av_info *info) {
    *info = (struct av_info){{16, 16, 16, 16, 1.0f}, {60, 48000}};
}

void retro_reset(void) { ram[0] = ram[1] = 0; }
void retro_init(void) { retro_reset(); }
bool retro_load_game(const struct game_info *game) {
    if (!game || !game->data || !game->size) return false;
    /* Require the option from the CLI config or the explicit MCP request. */
    struct variable option = {"counter_mode", NULL};
    if (!environment(15, &option) || !option.value || strcmp(option.value, "on"))
        return false; /* GET_VARIABLE */
    ram[2] = *(const uint8_t *)game->data;
    /* The descriptor starts one byte into RAM to exercise the map offset. */
    static const struct descriptor region = {.ptr=ram, .offset=1, .len=2, .addrspace="PAD"};
    struct memory_map map = {&region, 1};
    return environment(0x10000 | 36, &map); /* SET_MEMORY_MAPS */
}
void retro_run(void) {
    uint16_t pixels[16 * 16] = {0};
    int16_t pcm[800 * 2] = {0};
    poll();
    ram[0]++;
    ram[1] = input(0, 1, 0, 8); /* RetroPad A */
    pixels[0] = ram[1] ? 0x7c00 : 0x03e0;
    pixels[1] = ram[0] & 31;
    video(pixels, 16, 16, 16 * sizeof(*pixels));
    pcm[0] = 4096;
    audio(pcm, 800);
}

void *retro_get_memory_data(unsigned id) { return id == 2 ? ram : NULL; }
size_t retro_get_memory_size(unsigned id) { return id == 2 ? sizeof ram : 0; }
size_t retro_serialize_size(void) { return 0; }
bool retro_serialize(void *p, size_t n) { (void)p; (void)n; return false; }
bool retro_unserialize(const void *p, size_t n) { (void)p; (void)n; return false; }
void retro_cheat_reset(void) {}
void retro_cheat_set(unsigned i, bool enabled, const char *code) { (void)i; (void)enabled; (void)code; }
void retro_unload_game(void) {}
void retro_deinit(void) {}
