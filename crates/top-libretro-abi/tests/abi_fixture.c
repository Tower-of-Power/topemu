/* SPDX-License-Identifier: MPL-2.0 */
/* Every value below is evaluated by the C compiler against libretro.h. */
#include <inttypes.h>
#include <stddef.h>
#include <stdio.h>
#include "libretro.h"
#include "top_libretro_ext.h"

#define VALUE(x) printf(#x " %ju\n", (uintmax_t)(x))
#define TYPE(name, ty) printf(#name " %zu %zu\n", sizeof(ty), _Alignof(ty))
#define STRUCT(name) TYPE(name, struct name)
#define CHECK(actual, expected) \
    _Static_assert(__builtin_types_compatible_p(actual, expected), "ABI type: " #actual)
#define FIELD(name, member, ty) do { \
    CHECK(__typeof__(((struct name *)0)->member), ty); \
    printf(#name "." #member " %zu %s\n", offsetof(struct name, member), #ty); \
} while (0)
#define SIGNATURE(name, actual, ret, args, spelling) do { \
    CHECK(actual, ret (RETRO_CALLCONV *) args); \
    TYPE(name, actual); \
    printf(#name ".signature C:" #ret "(" spelling ")\n"); \
} while (0)
#define CALLBACK(name, ret, args, spelling) SIGNATURE(name, name, ret, args, spelling)
#define FN(name, ret, args, spelling) SIGNATURE(name, __typeof__(&name), ret, args, spelling)
/* A function-pointer member, spelled as the Rust side spells its type. */
#define FNFIELD(name, member, ty, spelling) do { \
    CHECK(__typeof__(((struct name *)0)->member), ty); \
    printf(#name "." #member " %zu C:" spelling "\n", offsetof(struct name, member)); \
} while (0)


int main(void)
{
    VALUE(RETRO_API_VERSION);
    VALUE(RETRO_REGION_NTSC);
    VALUE(RETRO_REGION_PAL);
    VALUE(RETRO_NUM_CORE_OPTION_VALUES_MAX);
    VALUE(RETRO_DEVICE_ID_JOYPAD_B);
    VALUE(RETRO_DEVICE_ID_JOYPAD_Y);
    VALUE(RETRO_DEVICE_ID_JOYPAD_SELECT);
    VALUE(RETRO_DEVICE_ID_JOYPAD_START);
    VALUE(RETRO_DEVICE_ID_JOYPAD_UP);
    VALUE(RETRO_DEVICE_ID_JOYPAD_DOWN);
    VALUE(RETRO_DEVICE_ID_JOYPAD_LEFT);
    VALUE(RETRO_DEVICE_ID_JOYPAD_RIGHT);
    VALUE(RETRO_DEVICE_ID_JOYPAD_A);
    VALUE(RETRO_DEVICE_ID_JOYPAD_X);
    VALUE(RETRO_DEVICE_ID_JOYPAD_L);
    VALUE(RETRO_DEVICE_ID_JOYPAD_R);
    VALUE(RETRO_LOG_DEBUG);
    VALUE(RETRO_LOG_INFO);
    VALUE(RETRO_LOG_WARN);
    VALUE(RETRO_LOG_ERROR);
    VALUE(RETRO_ENVIRONMENT_EXPERIMENTAL);
    VALUE(RETRO_ENVIRONMENT_PRIVATE);
    VALUE(RETRO_DEVICE_NONE);
    VALUE(RETRO_DEVICE_JOYPAD);
    VALUE(RETRO_DEVICE_LIGHTGUN);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_TRIGGER);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_AUX_A);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_AUX_B);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_START);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN);
    VALUE(RETRO_DEVICE_ID_LIGHTGUN_RELOAD);
    VALUE(RETRO_DEVICE_ID_JOYPAD_MASK);
    VALUE(RETRO_DEVICE_MOUSE);
    VALUE(RETRO_DEVICE_KEYBOARD);
    VALUE(RETRO_DEVICE_ID_MOUSE_X);
    VALUE(RETRO_DEVICE_ID_MOUSE_Y);
    VALUE(RETRO_DEVICE_ID_MOUSE_LEFT);
    VALUE(RETRO_DEVICE_ID_MOUSE_RIGHT);
    VALUE(RETRO_DEVICE_ID_MOUSE_MIDDLE);
    VALUE(RETRO_DEVICE_ID_MOUSE_BUTTON_4);
    VALUE(RETRO_LANGUAGE_ENGLISH);
    VALUE(RETRO_PIXEL_FORMAT_0RGB1555);
    VALUE(RETRO_PIXEL_FORMAT_XRGB8888);
    VALUE(RETRO_PIXEL_FORMAT_RGB565);
    VALUE(RETRO_AV_ENABLE_VIDEO);
    VALUE(RETRO_AV_ENABLE_AUDIO);
    VALUE(RETRO_AV_ENABLE_FAST_SAVESTATES);
    VALUE(RETRO_AV_ENABLE_HARD_DISABLE_AUDIO);
    VALUE(RETRO_THROTTLE_REWINDING);
    VALUE(RETRO_SAVESTATE_CONTEXT_NORMAL);
    VALUE(RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE);
    VALUE(RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY);
    VALUE(RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY);
    VALUE(RETRO_MEMORY_SAVE_RAM);
    VALUE(RETRO_MEMORY_SYSTEM_RAM);
    VALUE(RETRO_MEMDESC_CONST);
    VALUE(RETRO_MEMDESC_BIGENDIAN);
    VALUE(RETRO_MEMDESC_SYSTEM_RAM);
    VALUE(RETRO_MEMDESC_SAVE_RAM);
    VALUE(RETRO_MESSAGE_TARGET_ALL);
    VALUE(RETRO_MESSAGE_TARGET_OSD);
    VALUE(RETRO_MESSAGE_TARGET_LOG);
    VALUE(RETRO_MESSAGE_TYPE_NOTIFICATION);
    VALUE(RETRO_MESSAGE_TYPE_NOTIFICATION_ALT);
    VALUE(RETRO_MESSAGE_TYPE_STATUS);
    VALUE(RETRO_MESSAGE_TYPE_PROGRESS);
    VALUE(TOP_EXT_ABI_MAJOR);
    VALUE(TOP_EXT_OK);
    VALUE(TOP_EXT_ERR_NO_SESSION);
    VALUE(TOP_EXT_ERR_BUSY);
    VALUE(TOP_EXT_ERR_ARGUMENT);
    printf("RETRO_HW_FRAME_BUFFER_VALID %" PRIuPTR "\n",
           (uintptr_t)RETRO_HW_FRAME_BUFFER_VALID);

    TYPE(c_bool, bool);
    TYPE(retro_log_level, enum retro_log_level);
    TYPE(retro_language, enum retro_language);
    TYPE(retro_pixel_format, enum retro_pixel_format);
    TYPE(retro_av_enable_flags, enum retro_av_enable_flags);
    TYPE(retro_savestate_context, enum retro_savestate_context);
    TYPE(retro_message_target, enum retro_message_target);
    TYPE(retro_message_type, enum retro_message_type);

    STRUCT(retro_system_info);
    FIELD(retro_system_info, library_name, const char *);
    FIELD(retro_system_info, library_version, const char *);
    FIELD(retro_system_info, valid_extensions, const char *);
    FIELD(retro_system_info, need_fullpath, _Bool);
    FIELD(retro_system_info, block_extract, _Bool);
    STRUCT(retro_game_info);
    FIELD(retro_game_info, path, const char *);
    FIELD(retro_game_info, data, const void *);
    FIELD(retro_game_info, size, size_t);
    FIELD(retro_game_info, meta, const char *);
    STRUCT(retro_subsystem_memory_info);
    FIELD(retro_subsystem_memory_info, extension, const char *);
    FIELD(retro_subsystem_memory_info, type, unsigned int);
    STRUCT(retro_subsystem_rom_info);
    FIELD(retro_subsystem_rom_info, desc, const char *);
    FIELD(retro_subsystem_rom_info, valid_extensions, const char *);
    FIELD(retro_subsystem_rom_info, need_fullpath, _Bool);
    FIELD(retro_subsystem_rom_info, block_extract, _Bool);
    FIELD(retro_subsystem_rom_info, required, _Bool);
    FIELD(retro_subsystem_rom_info, memory, const struct retro_subsystem_memory_info *);
    FIELD(retro_subsystem_rom_info, num_memory, unsigned int);
    STRUCT(retro_subsystem_info);
    FIELD(retro_subsystem_info, desc, const char *);
    FIELD(retro_subsystem_info, ident, const char *);
    FIELD(retro_subsystem_info, roms, const struct retro_subsystem_rom_info *);
    FIELD(retro_subsystem_info, num_roms, unsigned int);
    FIELD(retro_subsystem_info, id, unsigned int);
    STRUCT(retro_game_geometry);
    FIELD(retro_game_geometry, base_width, unsigned int);
    FIELD(retro_game_geometry, base_height, unsigned int);
    FIELD(retro_game_geometry, max_width, unsigned int);
    FIELD(retro_game_geometry, max_height, unsigned int);
    FIELD(retro_game_geometry, aspect_ratio, float);
    STRUCT(retro_system_timing);
    FIELD(retro_system_timing, fps, double);
    FIELD(retro_system_timing, sample_rate, double);
    STRUCT(retro_throttle_state);
    FIELD(retro_throttle_state, mode, unsigned int);
    FIELD(retro_throttle_state, rate, float);
    STRUCT(retro_system_av_info);
    FIELD(retro_system_av_info, geometry, struct retro_game_geometry);
    FIELD(retro_system_av_info, timing, struct retro_system_timing);

    STRUCT(retro_core_options_update_display_callback);
    CHECK(__typeof__(((struct retro_core_options_update_display_callback *)0)->callback),
          retro_core_options_update_display_callback_t);
    printf("retro_core_options_update_display_callback.callback %zu C:_Bool()\n",
           offsetof(struct retro_core_options_update_display_callback, callback));
    STRUCT(retro_core_option_display);
    FIELD(retro_core_option_display, key, const char *);
    FIELD(retro_core_option_display, visible, _Bool);
    STRUCT(retro_variable);
    FIELD(retro_variable, key, const char *);
    FIELD(retro_variable, value, const char *);
    STRUCT(retro_controller_description);
    FIELD(retro_controller_description, desc, const char *);
    FIELD(retro_controller_description, id, unsigned int);
    STRUCT(retro_keyboard_callback);
    FNFIELD(retro_keyboard_callback, callback, retro_keyboard_event_t, "void(_Bool, unsigned int, unsigned int, uint16_t)");
    STRUCT(retro_controller_info);
    FIELD(retro_controller_info, types, const struct retro_controller_description *);
    FIELD(retro_controller_info, num_types, unsigned int);
    STRUCT(retro_input_descriptor);
    FIELD(retro_input_descriptor, port, unsigned int);
    FIELD(retro_input_descriptor, device, unsigned int);
    FIELD(retro_input_descriptor, index, unsigned int);
    FIELD(retro_input_descriptor, id, unsigned int);
    FIELD(retro_input_descriptor, description, const char *);
    STRUCT(retro_core_option_value);
    FIELD(retro_core_option_value, value, const char *);
    FIELD(retro_core_option_value, label, const char *);
    STRUCT(retro_core_option_v2_category);
    FIELD(retro_core_option_v2_category, key, const char *);
    FIELD(retro_core_option_v2_category, desc, const char *);
    FIELD(retro_core_option_v2_category, info, const char *);
    STRUCT(retro_core_option_v2_definition);
    FIELD(retro_core_option_v2_definition, key, const char *);
    FIELD(retro_core_option_v2_definition, desc, const char *);
    FIELD(retro_core_option_v2_definition, desc_categorized, const char *);
    FIELD(retro_core_option_v2_definition, info, const char *);
    FIELD(retro_core_option_v2_definition, info_categorized, const char *);
    FIELD(retro_core_option_v2_definition, category_key, const char *);
    CHECK(__typeof__(((struct retro_core_option_v2_definition *)0)->values),
          struct retro_core_option_value[RETRO_NUM_CORE_OPTION_VALUES_MAX]);
    printf("retro_core_option_v2_definition.values %zu struct retro_core_option_value[%d]\n",
           offsetof(struct retro_core_option_v2_definition, values), RETRO_NUM_CORE_OPTION_VALUES_MAX);
    FIELD(retro_core_option_v2_definition, default_value, const char *);
    STRUCT(retro_core_options_v2);
    FIELD(retro_core_options_v2, categories, struct retro_core_option_v2_category *);
    FIELD(retro_core_options_v2, definitions, struct retro_core_option_v2_definition *);
    STRUCT(retro_log_callback);
    CHECK(__typeof__(((struct retro_log_callback *)0)->log), retro_log_printf_t);
    printf("retro_log_callback.log %zu C:void(enum retro_log_level, const char *, ...)\n",
           offsetof(struct retro_log_callback, log));

    STRUCT(retro_memory_descriptor);
    FIELD(retro_memory_descriptor, flags, uint64_t);
    FIELD(retro_memory_descriptor, ptr, void *);
    FIELD(retro_memory_descriptor, offset, size_t);
    FIELD(retro_memory_descriptor, start, size_t);
    FIELD(retro_memory_descriptor, select, size_t);
    FIELD(retro_memory_descriptor, disconnect, size_t);
    FIELD(retro_memory_descriptor, len, size_t);
    FIELD(retro_memory_descriptor, addrspace, const char *);
    STRUCT(retro_memory_map);
    FIELD(retro_memory_map, descriptors, const struct retro_memory_descriptor *);
    FIELD(retro_memory_map, num_descriptors, unsigned int);
    STRUCT(retro_message);
    FIELD(retro_message, msg, const char *);
    FIELD(retro_message, frames, unsigned int);
    STRUCT(retro_message_ext);
    FIELD(retro_message_ext, msg, const char *);
    FIELD(retro_message_ext, duration, unsigned int);
    FIELD(retro_message_ext, priority, unsigned int);
    FIELD(retro_message_ext, level, enum retro_log_level);
    FIELD(retro_message_ext, target, enum retro_message_target);
    FIELD(retro_message_ext, type, enum retro_message_type);
    FIELD(retro_message_ext, progress, int8_t);
    STRUCT(retro_get_proc_address_interface);
    FNFIELD(retro_get_proc_address_interface, get_proc_address, retro_get_proc_address_t,
            "C:void()(const char *)");
    CHECK(retro_get_proc_address_t, retro_proc_address_t (RETRO_CALLCONV *)(const char *));
    TYPE(retro_get_proc_address_t, retro_get_proc_address_t);
    printf("retro_get_proc_address_t.signature C:C:void()(const char *)\n");
    CALLBACK(retro_proc_address_t, void, (void), "");

    /* The MIT extension header of top-libretro (ADR-0006 §1.4). */
    STRUCT(top_ext_header);
    FIELD(top_ext_header, size, unsigned int);
    FIELD(top_ext_header, major, uint16_t);
    FIELD(top_ext_header, minor, uint16_t);
    STRUCT(top_integrity_v1);
    FIELD(top_integrity_v1, header, struct top_ext_header);
    FNFIELD(top_integrity_v1, mode, top_ext_count_t, "int32_t(uint64_t *)");
    FNFIELD(top_integrity_v1, report, top_ext_text_t, "int32_t(const char * *, size_t *)");
    FNFIELD(top_integrity_v1, audio_dropped, top_ext_count_t, "int32_t(uint64_t *)");
    FNFIELD(top_integrity_v1, outside_writes, top_ext_count_t, "int32_t(uint64_t *)");
    STRUCT(top_hacks_v1);
    FIELD(top_hacks_v1, header, struct top_ext_header);
    FNFIELD(top_hacks_v1, list, top_ext_text_t, "int32_t(const char * *, size_t *)");
    CALLBACK(top_ext_query_t, const struct top_ext_header *, (const char *, uint32_t),
             "const char *, unsigned int");
    CALLBACK(top_ext_text_t, int32_t, (const char **, size_t *), "const char * *, size_t *");
    CALLBACK(top_ext_count_t, int32_t, (uint64_t *), "uint64_t *");

    CALLBACK(retro_log_printf_t, void, (enum retro_log_level, const char *, ...),
             "enum retro_log_level, const char *, ...");
    CALLBACK(retro_environment_t, bool, (unsigned int, void *), "unsigned int, void *");
    CALLBACK(retro_video_refresh_t, void, (const void *, unsigned int, unsigned int, size_t), "const void *, unsigned int, unsigned int, size_t");
    CALLBACK(retro_audio_sample_t, void, (int16_t, int16_t), "int16_t, int16_t");
    CALLBACK(retro_audio_sample_batch_t, size_t, (const int16_t *, size_t), "const int16_t *, size_t");
    CALLBACK(retro_keyboard_event_t, void, (bool, unsigned int, uint32_t, uint16_t), "_Bool, unsigned int, unsigned int, uint16_t");
    CALLBACK(retro_input_poll_t, void, (void), "");
    CALLBACK(retro_input_state_t, int16_t, (unsigned int, unsigned int, unsigned int, unsigned int), "unsigned int, unsigned int, unsigned int, unsigned int");
    FN(retro_set_environment, void, (retro_environment_t), "C:_Bool(unsigned int, void *)");
    FN(retro_set_video_refresh, void, (retro_video_refresh_t), "C:void(const void *, unsigned int, unsigned int, size_t)");
    FN(retro_set_audio_sample, void, (retro_audio_sample_t), "C:void(int16_t, int16_t)");
    FN(retro_set_audio_sample_batch, void, (retro_audio_sample_batch_t), "C:size_t(const int16_t *, size_t)");
    FN(retro_set_input_poll, void, (retro_input_poll_t), "C:void()");
    FN(retro_set_input_state, void, (retro_input_state_t), "C:int16_t(unsigned int, unsigned int, unsigned int, unsigned int)");
    FN(retro_init, void, (void), "");
    FN(retro_deinit, void, (void), "");
    FN(retro_api_version, unsigned int, (void), "");
    FN(retro_get_system_info, void, (struct retro_system_info *), "struct retro_system_info *");
    FN(retro_get_system_av_info, void, (struct retro_system_av_info *), "struct retro_system_av_info *");
    FN(retro_set_controller_port_device, void, (unsigned int, unsigned int), "unsigned int, unsigned int");
    FN(retro_reset, void, (void), "");
    FN(retro_run, void, (void), "");
    FN(retro_serialize_size, size_t, (void), "");
    FN(retro_serialize, bool, (void *, size_t), "void *, size_t");
    FN(retro_unserialize, bool, (const void *, size_t), "const void *, size_t");
    FN(retro_cheat_reset, void, (void), "");
    FN(retro_cheat_set, void, (unsigned int, bool, const char *), "unsigned int, _Bool, const char *");
    FN(retro_load_game, bool, (const struct retro_game_info *), "const struct retro_game_info *");
    FN(retro_load_game_special, bool, (unsigned int, const struct retro_game_info *, size_t), "unsigned int, const struct retro_game_info *, size_t");
    FN(retro_unload_game, void, (void), "");
    FN(retro_get_region, unsigned int, (void), "");
    FN(retro_get_memory_data, void *, (unsigned int), "unsigned int");
    FN(retro_get_memory_size, size_t, (unsigned int), "unsigned int");

    /* Generated solely from the C preprocessor's libretro.h macro inventory. */
#include "environment.inc"
    return 0;
}
