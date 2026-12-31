#include "input.h"
#include <time.h>

struct record {
    char *data;
    size_t length, capacity;
};

struct selection {
    struct record current, chosen;
    uint64_t count, state;
};

static uint64_t random_word(struct selection *selection) {
    /* SplitMix64 is sufficient for choosing a fortune. */
    uint64_t word = (selection->state += UINT64_C(0x9e3779b97f4a7c15));
    word = (word ^ (word >> 30)) * UINT64_C(0xbf58476d1ce4e5b9);
    word = (word ^ (word >> 27)) * UINT64_C(0x94d049bb133111eb);
    return word ^ (word >> 31);
}

static void candidate(struct selection *selection) {
    struct record *current = &selection->current;
    if (!current->length)
        return;
    if (selection->count == UINT64_MAX)
        errx(1, "record count overflow");
    uint64_t count = ++selection->count;
    uint64_t minimum = -count % count, word;
    do {
        word = random_word(selection);
    } while (word < minimum);
    if (word % count == 0) {
        struct record previous = selection->chosen;
        selection->chosen = *current;
        *current = previous;
    }
    current->length = 0;
}

static void append(struct record *record, const char *text, size_t length) {
    if (length > SIZE_MAX - record->length)
        errx(1, "record length overflow");
    size_t needed = length + record->length;
    if (needed > record->capacity) {
        size_t capacity = record->capacity > SIZE_MAX / 2 ? needed : record->capacity * 2;
        if (capacity < needed)
            capacity = needed;
        char *replacement = realloc(record->data, capacity);
        if (!replacement)
            err(1, "fortune record");
        record->data = replacement;
        record->capacity = capacity;
    }
    memcpy(record->data + record->length, text, length);
    record->length += length;
}

static void gather(struct selection *selection, const char *path) {
    FILE *file = fopen(path, "r");
    if (!file) {
        if (errno == ENOENT)
            return;
        err(1, "%s", path);
    }
    char *line = NULL;
    size_t capacity = 0;
    ssize_t length;
    while ((length = getline(&line, &capacity, file)) >= 0) {
        if ((length == 2 && !memcmp(line, "%\n", 2)) ||
            (length == 3 && !memcmp(line, "%\r\n", 3)) ||
            (length == 1 && line[0] == '%')) {
            candidate(selection);
        } else {
            append(&selection->current, line, length);
        }
    }
    if (!feof(file) || ferror(file))
        err(1, "%s", path);
    if (fclose(file) == EOF)
        err(1, "%s", path);
    free(line);
    candidate(selection);
}

int main(int argc, char **argv) {
    (void)argv;
    if (argc != 1)
        errx(2, "usage: fortune");
    struct timespec clock;
    if (clock_gettime(CLOCK_MONOTONIC, &clock) < 0)
        err(1, "monotonic clock");
    struct selection selection = {
        .state = (uint64_t)clock.tv_sec * 1000000000 + clock.tv_nsec,
    };
    gather(&selection, "/usr/share/fortune/fortunes");
    gather(&selection, "/data/etc/fortunes");
    const char *home = getenv("HOME");
    if (home && *home) {
        char *path;
        if (asprintf(&path, "%s/etc/fortunes", home) < 0)
            err(1, "home collection");
        gather(&selection, path);
        free(path);
    }
    struct record *chosen = &selection.chosen;
    if (!chosen->length)
        errx(1, "no fortunes found");
    if (fwrite(chosen->data, 1, chosen->length, stdout) != chosen->length ||
        (chosen->data[chosen->length - 1] != '\n' && putchar('\n') == EOF))
        err(1, "stdout");
    free(chosen->data);
    free(selection.current.data);
    return finish_output(0);
}
