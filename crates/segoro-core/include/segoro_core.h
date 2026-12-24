#ifndef SEGORO_CORE_H
#define SEGORO_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SegoroHandle SegoroHandle;

SegoroHandle *segoro_create(int cols, int rows);
void segoro_destroy(SegoroHandle *handle);
void segoro_feed_bytes(SegoroHandle *handle, const uint8_t *data, size_t len);
void segoro_resize(SegoroHandle *handle, int cols, int rows);
void segoro_clear(SegoroHandle *handle);
char *segoro_render_frame(SegoroHandle *handle, int scroll_back);
char *segoro_visible_text(SegoroHandle *handle);
char *segoro_autocomplete_json(SegoroHandle *handle, const char *line_utf8);
char *segoro_take_clipboard(SegoroHandle *handle);
char *segoro_search_scrollback_json(SegoroHandle *handle, const char *query_utf8);
int segoro_set_profile(SegoroHandle *handle, int index);
char *segoro_profile_names_json(void);
char *segoro_parse_ssh_config_json(const char *config_utf8);
char *segoro_format_paste(SegoroHandle *handle, const char *text_utf8);
void segoro_string_free(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* SEGORO_CORE_H */
