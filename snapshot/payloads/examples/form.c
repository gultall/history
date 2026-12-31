#include <gultall/ui.h>
#include <stdio.h>
#include <string.h>

#define TEXT(s) {(const uint8_t *)(s), sizeof(s)-1}
static char message[160];
static gultall_ui_control_v1 controls[] = {
    {PUI_LABEL, PUI_STRETCH_X, 16, 12, 288, 24, 0, 0, TEXT("Your name")},
    {PUI_TEXT, PUI_STRETCH_X, 16, 42, 288, 28, 0, 0, TEXT("")},
    {PUI_CHECK, 0, 16, 80, 200, 26, 0, 0, TEXT("Add a greeting")},
    {PUI_BUTTON, PUI_RIGHT | PUI_BOTTOM, 204, 120, 100, 30, 0, 0, TEXT("Show")}
};

static int64_t changed(void *context, size_t index, uint32_t value, gultall_ui_span_v1 text) {
    static char name[100];
    static int greet;
    (void)context;
    if (index == 1) {
        size_t n = text.len < sizeof name ? text.len : sizeof name - 1;
        while (n && n < text.len && (text.data[n] & 0xc0) == 0x80) --n;
        if (n) memcpy(name, text.data, n);
        name[n] = 0;
    } else if (index == 2) {
        greet = value;
    } else if (index == 3) {
        snprintf(message, sizeof message, "%s%s", greet ? "Hello, " : "", *name ? name : "visitor");
        controls[0].caption = (gultall_ui_span_v1){(const uint8_t *)message, strlen(message)};
        puts(message);
    }
    return 0;
}

int main(void) {
    const gultall_ui_menu_v1 app = {.parent=PUI_MENU_ROOT};
    const gultall_ui_menus_v1 config = {
        .size=sizeof config, .menus=&app, .count=1,
        .description=TEXT("A sample form for the Gultall UI toolkit.")
    };
    return gultall_ui_v1_run_menus((gultall_ui_span_v1)TEXT("Greeting"), 320, 192,
                                controls, 4, changed, NULL, &config) != 0;
}
