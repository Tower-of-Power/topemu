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
#define FNFIELD_SIGNATURE(name, member, ret, args, spelling) \
    FNFIELD(name, member, ret (RETRO_CALLCONV *) args, spelling)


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
    VALUE(RETRO_DEVICE_ID_JOYPAD_L2);
    VALUE(RETRO_DEVICE_ID_JOYPAD_R2);
    VALUE(RETRO_DEVICE_ID_JOYPAD_L3);
    VALUE(RETRO_DEVICE_ID_JOYPAD_R3);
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
    VALUE(RETRO_DEVICE_INDEX_ANALOG_RIGHT);
    VALUE(RETRO_DEVICE_ID_ANALOG_Y);
    VALUE(RETRO_DEVICE_POINTER);
    VALUE(RETRO_DEVICE_ID_POINTER_X);
    VALUE(RETRO_DEVICE_ID_POINTER_Y);
    VALUE(RETRO_DEVICE_ID_POINTER_PRESSED);
    VALUE(RETRO_DEVICE_ID_POINTER_COUNT);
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
    VALUE(RETRO_SERIALIZATION_QUIRK_INCOMPLETE);
    VALUE(RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE);
    VALUE(RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE);
    VALUE(RETRO_SERIALIZATION_QUIRK_FRONT_VARIABLE_SIZE);
    VALUE(RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION);
    VALUE(RETRO_SERIALIZATION_QUIRK_ENDIAN_DEPENDENT);
    VALUE(RETRO_SERIALIZATION_QUIRK_PLATFORM_DEPENDENT);
    VALUE(RETRO_THROTTLE_NONE);
    VALUE(RETRO_THROTTLE_FRAME_STEPPING);
    VALUE(RETRO_THROTTLE_FAST_FORWARD);
    VALUE(RETRO_THROTTLE_SLOW_MOTION);
    VALUE(RETRO_THROTTLE_REWINDING);
    VALUE(RETRO_THROTTLE_VSYNC);
    VALUE(RETRO_THROTTLE_UNBLOCKED);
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
    VALUE(RETRO_RUMBLE_STRONG);
    VALUE(RETRO_RUMBLE_WEAK);
    VALUE(RETRO_VFS_FILE_ACCESS_READ);
    VALUE(RETRO_VFS_FILE_ACCESS_WRITE);
    VALUE(RETRO_VFS_FILE_ACCESS_READ_WRITE);
    VALUE(RETRO_VFS_FILE_ACCESS_UPDATE_EXISTING);
    VALUE(RETRO_VFS_FILE_ACCESS_HINT_NONE);
    VALUE(RETRO_VFS_FILE_ACCESS_HINT_FREQUENT_ACCESS);
    VALUE(RETRO_VFS_SEEK_POSITION_START);
    VALUE(RETRO_VFS_SEEK_POSITION_CURRENT);
    VALUE(RETRO_VFS_SEEK_POSITION_END);
    VALUE(RETRO_VFS_STAT_IS_VALID);
    VALUE(RETRO_VFS_STAT_IS_DIRECTORY);
    VALUE(RETRO_VFS_STAT_IS_CHARACTER_SPECIAL);
    VALUE(RETRO_HW_CONTEXT_NONE);
    VALUE(RETRO_HW_CONTEXT_OPENGL);
    VALUE(RETRO_HW_CONTEXT_OPENGLES2);
    VALUE(RETRO_HW_CONTEXT_OPENGL_CORE);
    VALUE(RETRO_HW_CONTEXT_OPENGLES3);
    VALUE(RETRO_HW_CONTEXT_OPENGLES_VERSION);
    VALUE(RETRO_HW_CONTEXT_VULKAN);
    VALUE(RETRO_HW_CONTEXT_D3D11);
    VALUE(RETRO_HW_CONTEXT_D3D10);
    VALUE(RETRO_HW_CONTEXT_D3D12);
    VALUE(RETRO_HW_CONTEXT_D3D9);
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
    TYPE(retro_rumble_effect, enum retro_rumble_effect);
    TYPE(retro_hw_context_type, enum retro_hw_context_type);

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

    STRUCT(retro_core_option_definition);
    FIELD(retro_core_option_definition, key, const char *);
    FIELD(retro_core_option_definition, desc, const char *);
    FIELD(retro_core_option_definition, info, const char *);
    CHECK(__typeof__(((struct retro_core_option_definition *)0)->values),
          struct retro_core_option_value[RETRO_NUM_CORE_OPTION_VALUES_MAX]);
    printf("retro_core_option_definition.values %zu struct retro_core_option_value[%d]\n",
           offsetof(struct retro_core_option_definition, values), RETRO_NUM_CORE_OPTION_VALUES_MAX);
    FIELD(retro_core_option_definition, default_value, const char *);

    STRUCT(retro_core_options_intl);
    FIELD(retro_core_options_intl, us, struct retro_core_option_definition *);
    FIELD(retro_core_options_intl, local, struct retro_core_option_definition *);

    STRUCT(retro_core_options_v2_intl);
    FIELD(retro_core_options_v2_intl, us, struct retro_core_options_v2 *);
    FIELD(retro_core_options_v2_intl, local, struct retro_core_options_v2 *);

    STRUCT(retro_disk_control_ext_callback);
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, set_eject_state, _Bool, (_Bool),
                      "_Bool(_Bool)");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, get_eject_state, _Bool, (void),
                      "_Bool()");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, get_image_index, unsigned int, (void),
                      "unsigned int()");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, set_image_index, _Bool, (unsigned int),
                      "_Bool(unsigned int)");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, get_num_images, unsigned int, (void),
                      "unsigned int()");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, replace_image_index, _Bool, (unsigned int, const struct retro_game_info *),
                      "_Bool(unsigned int, const struct retro_game_info *)");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, add_image_index, _Bool, (void),
                      "_Bool()");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, set_initial_image, _Bool, (unsigned int, const char *),
                      "_Bool(unsigned int, const char *)");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, get_image_path, _Bool, (unsigned int, char *, size_t),
                      "_Bool(unsigned int, char *, size_t)");
    FNFIELD_SIGNATURE(retro_disk_control_ext_callback, get_image_label, _Bool, (unsigned int, char *, size_t),
                      "_Bool(unsigned int, char *, size_t)");

    STRUCT(retro_rumble_interface);
    FNFIELD_SIGNATURE(retro_rumble_interface, set_rumble_state, _Bool, (unsigned int, enum retro_rumble_effect, uint16_t),
                      "_Bool(unsigned int, enum retro_rumble_effect, uint16_t)");

    STRUCT(retro_led_interface);
    FNFIELD_SIGNATURE(retro_led_interface, set_led_state, void, (int, int),
                      "void(int32_t, int32_t)");

    STRUCT(retro_frame_time_callback);
    FNFIELD_SIGNATURE(retro_frame_time_callback, callback, void, (int64_t),
                      "void(int64_t)");
    FIELD(retro_frame_time_callback, reference, int64_t);

    STRUCT(retro_perf_counter);
    FIELD(retro_perf_counter, ident, const char *);
    FIELD(retro_perf_counter, start, uint64_t);
    FIELD(retro_perf_counter, total, uint64_t);
    FIELD(retro_perf_counter, call_cnt, uint64_t);
    FIELD(retro_perf_counter, registered, _Bool);

    STRUCT(retro_perf_callback);
    FNFIELD_SIGNATURE(retro_perf_callback, get_time_usec, int64_t, (void),
                      "int64_t()");
    FNFIELD_SIGNATURE(retro_perf_callback, get_cpu_features, uint64_t, (void),
                      "uint64_t()");
    FNFIELD_SIGNATURE(retro_perf_callback, get_perf_counter, uint64_t, (void),
                      "uint64_t()");
    FNFIELD_SIGNATURE(retro_perf_callback, perf_register, void, (struct retro_perf_counter *),
                      "void(struct retro_perf_counter *)");
    FNFIELD_SIGNATURE(retro_perf_callback, perf_start, void, (struct retro_perf_counter *),
                      "void(struct retro_perf_counter *)");
    FNFIELD_SIGNATURE(retro_perf_callback, perf_stop, void, (struct retro_perf_counter *),
                      "void(struct retro_perf_counter *)");
    FNFIELD_SIGNATURE(retro_perf_callback, perf_log, void, (void),
                      "void()");

    STRUCT(retro_audio_buffer_status_callback);
    FNFIELD_SIGNATURE(retro_audio_buffer_status_callback, callback, void, (_Bool, unsigned int, _Bool),
                      "void(_Bool, unsigned int, _Bool)");

    STRUCT(retro_fastforwarding_override);
    FIELD(retro_fastforwarding_override, ratio, float);
    FIELD(retro_fastforwarding_override, fastforward, _Bool);
    FIELD(retro_fastforwarding_override, notification, _Bool);
    FIELD(retro_fastforwarding_override, inhibit_toggle, _Bool);

    /* VFS v3 ends at closedir. The dev header appends later callbacks. */
    printf("retro_vfs_interface %zu %zu\n",
           offsetof(struct retro_vfs_interface, closedir) + sizeof(retro_vfs_closedir_t),
           _Alignof(struct retro_vfs_interface));
    FNFIELD_SIGNATURE(retro_vfs_interface, get_path, const char *, (struct retro_vfs_file_handle *),
                      "const char *(struct retro_vfs_file_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, open, struct retro_vfs_file_handle *, (const char *, unsigned int, unsigned int),
                      "struct retro_vfs_file_handle *(const char *, unsigned int, unsigned int)");
    FNFIELD_SIGNATURE(retro_vfs_interface, close, int, (struct retro_vfs_file_handle *),
                      "int32_t(struct retro_vfs_file_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, size, int64_t, (struct retro_vfs_file_handle *),
                      "int64_t(struct retro_vfs_file_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, tell, int64_t, (struct retro_vfs_file_handle *),
                      "int64_t(struct retro_vfs_file_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, seek, int64_t, (struct retro_vfs_file_handle *, int64_t, int),
                      "int64_t(struct retro_vfs_file_handle *, int64_t, int32_t)");
    FNFIELD_SIGNATURE(retro_vfs_interface, read, int64_t, (struct retro_vfs_file_handle *, void *, uint64_t),
                      "int64_t(struct retro_vfs_file_handle *, void *, uint64_t)");
    FNFIELD_SIGNATURE(retro_vfs_interface, write, int64_t, (struct retro_vfs_file_handle *, const void *, uint64_t),
                      "int64_t(struct retro_vfs_file_handle *, const void *, uint64_t)");
    FNFIELD_SIGNATURE(retro_vfs_interface, flush, int, (struct retro_vfs_file_handle *),
                      "int32_t(struct retro_vfs_file_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, remove, int, (const char *),
                      "int32_t(const char *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, rename, int, (const char *, const char *),
                      "int32_t(const char *, const char *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, truncate, int64_t, (struct retro_vfs_file_handle *, int64_t),
                      "int64_t(struct retro_vfs_file_handle *, int64_t)");
    FNFIELD_SIGNATURE(retro_vfs_interface, stat, int, (const char *, int32_t *),
                      "int32_t(const char *, int32_t *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, mkdir, int, (const char *),
                      "int32_t(const char *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, opendir, struct retro_vfs_dir_handle *, (const char *, _Bool),
                      "struct retro_vfs_dir_handle *(const char *, _Bool)");
    FNFIELD_SIGNATURE(retro_vfs_interface, readdir, _Bool, (struct retro_vfs_dir_handle *),
                      "_Bool(struct retro_vfs_dir_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, dirent_get_name, const char *, (struct retro_vfs_dir_handle *),
                      "const char *(struct retro_vfs_dir_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, dirent_is_dir, _Bool, (struct retro_vfs_dir_handle *),
                      "_Bool(struct retro_vfs_dir_handle *)");
    FNFIELD_SIGNATURE(retro_vfs_interface, closedir, int, (struct retro_vfs_dir_handle *),
                      "int32_t(struct retro_vfs_dir_handle *)");

    STRUCT(retro_vfs_interface_info);
    FIELD(retro_vfs_interface_info, required_interface_version, unsigned int);
    FIELD(retro_vfs_interface_info, iface, struct retro_vfs_interface *);

    STRUCT(retro_hw_render_callback);
    FIELD(retro_hw_render_callback, context_type, enum retro_hw_context_type);
    FNFIELD_SIGNATURE(retro_hw_render_callback, context_reset, void, (void),
                      "void()");
    FNFIELD_SIGNATURE(retro_hw_render_callback, get_current_framebuffer, uintptr_t, (void),
                      "size_t()");
    FNFIELD_SIGNATURE(retro_hw_render_callback, get_proc_address, retro_proc_address_t, (const char *),
                      "C:void()(const char *)");
    FIELD(retro_hw_render_callback, depth, _Bool);
    FIELD(retro_hw_render_callback, stencil, _Bool);
    FIELD(retro_hw_render_callback, bottom_left_origin, _Bool);
    FIELD(retro_hw_render_callback, version_major, unsigned int);
    FIELD(retro_hw_render_callback, version_minor, unsigned int);
    FIELD(retro_hw_render_callback, cache_context, _Bool);
    FNFIELD_SIGNATURE(retro_hw_render_callback, context_destroy, void, (void),
                      "void()");
    FIELD(retro_hw_render_callback, debug_context, _Bool);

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
