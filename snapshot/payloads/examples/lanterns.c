#include <gultall/ui.h>
#include <stdio.h>

#define TEXT(s) (gultall_ui_span_v1){(const uint8_t *)(s), sizeof(s)-1}
static gultall_ui_control_v1 board[11];
static unsigned lights;

static void toggle(unsigned square) {
    lights ^= 1u << square;
    if (square >= 3) lights ^= 1u << (square - 3);
    if (square < 6) lights ^= 1u << (square + 3);
    if (square % 3) lights ^= 1u << (square - 1);
    if (square % 3 < 2) lights ^= 1u << (square + 1);
}

static void show(void) {
    board[0].caption = lights ? TEXT("Turn off all nine lanterns.") : TEXT("All dark! You won.");
    for (unsigned i = 0; i < 9; ++i)
        board[1+i].caption = lights & (1u << i) ? TEXT("ON") : TEXT("-");
}

static int64_t play(void *context, size_t index, uint32_t value, gultall_ui_span_v1 text) {
    (void)context; (void)value; (void)text;
    if (index == 10) {
        lights = 0;
        toggle(0); toggle(4); toggle(7);
    } else if (lights && index >= 1 && index <= 9) {
        toggle(index - 1);
    }
    show();
    return 0;
}

int main(void) {
    const gultall_ui_menu_v1 app = {.parent=PUI_MENU_ROOT};
    const gultall_ui_menus_v1 config = {
        .size=sizeof config, .menus=&app, .count=1,
        .description=TEXT("Switch off all nine lanterns.")
    };
    board[0] = (gultall_ui_control_v1){.kind=PUI_LABEL, .x=16, .y=8, .width=244, .height=26};
    for (unsigned i = 0; i < 9; ++i)
        board[1+i] = (gultall_ui_control_v1){.kind=PUI_BUTTON, .x=16+82*(i%3),
            .y=42+50*(i/3), .width=78, .height=46};
    board[10] = (gultall_ui_control_v1){.kind=PUI_BUTTON, .flags=PUI_BOTTOM,
        .x=16, .y=200, .width=242, .height=30, .caption=TEXT("Restart")};
    play(NULL, 10, 0, TEXT(""));
    int64_t result = gultall_ui_v1_run_menus(TEXT("Lanterns"), 274, 270, board, 11, play, NULL, &config);
    if (result) fprintf(stderr, "Lanterns failed (%lld)\n", (long long)result);
    return result != 0;
}
