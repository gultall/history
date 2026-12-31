#include <gultall/ui.h>
#include <stdio.h>
#include <string.h>
#define TEXT(s) {(const uint8_t *)(s), sizeof(s)-1}
static char message[100];
static gultall_ui_control_v1 controls[] = {
    {PUI_TABS, PUI_STRETCH_X, 16, 14, 352, 24, 0, 0, TEXT("First\nSecond\nThird")},
    {PUI_LIST, 0, 16, 52, 154, 132, 0, 0, TEXT("Pine\nSpruce\nLarch\nOak\nBirch\nMaple\nElm")},
    {PUI_COMBO, PUI_STRETCH_X, 184, 52, 184, 28, 0, 0, TEXT("Spring\nSummer\nFall\nWinter")},
    {PUI_RADIO, 0, 184, 92, 166, 24, 1, 1, TEXT("Morning")},
    {PUI_RADIO, 0, 184, 120, 166, 24, 0, 1, TEXT("Evening")},
    {PUI_SLIDER, PUI_STRETCH_X, 184, 156, 180, 22, 50, 0, TEXT("")},
    {PUI_LABEL, PUI_STRETCH_X, 16, 198, 352, 25, 0, 0, TEXT("Select a control or press Tab.")}
};

static int64_t changed(void *ctx, size_t i, uint32_t value, gultall_ui_span_v1 text) {
    (void)ctx;
    (void)text;
    static const char *names[] = {"Tab", "Tree", "Season", "Morning", "Evening", "Slider"};
    snprintf(message, sizeof message, "%s selected (%u)", names[i], value);
    controls[6].caption = (gultall_ui_span_v1){(const uint8_t *)message, strlen(message)};
    return 0;
}

static const gultall_ui_menu_item_v1 view[] = {
    {TEXT("Show details"), TEXT("Ctrl+D"), 1, PUI_MENU_CHECK, 0, 32},
    {TEXT("Season"), {0}, 0, 0, 0, 0},
};
static const gultall_ui_menu_item_v1 seasons[] = {
    {TEXT("Spring"), {0}, 2, PUI_MENU_SELECTED, 1, 0},
    {TEXT("Summer"), TEXT("Ctrl+U"), 3, 0, 1, 22},
    {TEXT("Fall"), {0}, 4, 0, 1, 0},
    {TEXT("Winter"), {0}, 5, 0, 1, 0},
};
static const gultall_ui_menu_v1 menus[] = {
    {.parent=PUI_MENU_ROOT},
    {TEXT("View"), view, 2, 'v', PUI_MENU_ROOT, 0, 0},
    {{0}, seasons, 4, 0, 1, 1, 0},
};
static int64_t command(void *context, uint32_t id, uint32_t selected) {
    (void)context;
    static const char *names[] = {"Spring", "Summer", "Fall", "Winter"};
    if (id == 1)
        snprintf(message, sizeof message, "Details %s", selected ? "on" : "off");
    else
        snprintf(message, sizeof message, "%s selected from View", names[id - 2]);
    controls[6].caption = (gultall_ui_span_v1){(const uint8_t *)message, strlen(message)};
    return 0;
}

/* Compile with -DOMIT_ABOUT to show only Exit in the application menu. */
#ifdef OMIT_ABOUT
#define MENU_FLAGS PUI_NO_ABOUT
#else
#define MENU_FLAGS 0
#endif

int main(void) {
    const gultall_ui_menus_v1 config = {
        .size=sizeof config, .menus=menus, .count=3, .command=command, .flags=MENU_FLAGS,
        .description=TEXT("Explore the standard Gultall controls.")
    };
    return gultall_ui_v1_run_menus((gultall_ui_span_v1)TEXT("Controls"), 384, 260,
                                controls, 7, changed, NULL, &config) != 0;
}
