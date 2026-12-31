/* Exercise the actual adapter and MD4C cleanup paths with host sanitizers. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef int (*preview_event)(void *, unsigned, unsigned, unsigned, const char *, unsigned);
int gultall_preview_parse(const char *, unsigned, preview_event, void *);

static size_t allocation, fail_at, live, events, abort_at;

void *parser_malloc(size_t bytes) {
    if (++allocation == fail_at) return NULL;
    void *value = malloc(bytes ? bytes : 1);
    assert(value);
    ++live;
    return value;
}

void *parser_realloc(void *value, size_t bytes) {
    if (!value) return parser_malloc(bytes);
    if (++allocation == fail_at) return NULL;
    void *next = realloc(value, bytes ? bytes : 1);
    assert(next);
    return next;
}

void parser_free(void *value) {
    if (value) {
        assert(live > 0);
        --live;
        free(value);
    }
}

static int receive(void *unused, unsigned op, unsigned kind, unsigned detail,
                   const char *text, unsigned size) {
    (void)unused;
    (void)op;
    (void)kind;
    (void)detail;
    (void)text;
    (void)size;
    return ++events == abort_at ? -125 : 0;
}

int main(void) {
    static char source[32768] =
        "# Heading\n\n> - [x] task\n>   - *nested*\n\n"
        "| left | right |\n| --- | --- |\n| cell | &nbsp; |\n\n"
        "[same label]: /path\n    \"wrapped title\"\n\n"
        "[same label]: /other\n\n"
        "[same label] [**inline**](/a&amp;b \"a &amp; b\") ![alt &amp;](/image)\n\n";
    size_t end = strlen(source);
    for (unsigned i = 0; i < 180; ++i) {
        int written = snprintf(source + end, sizeof(source) - end,
                               "[ref%u]: /a%u \"title &amp; remainder\"\n", i, i);
        assert(written > 0 && (size_t)written < sizeof(source) - end);
        end += (size_t)written;
    }
    const char tail[] = "\n[ref13] [ref77]\n\n```c\nunfinished\n\n<section>HTML</section>\n";
    assert(sizeof(tail) < sizeof(source) - end);
    memcpy(source + end, tail, sizeof(tail));
    end += sizeof(tail) - 1;
    assert(gultall_preview_parse(source, (unsigned)end, receive, NULL) == 0);
    assert(live == 0);
    size_t total_allocations = allocation, total_events = events;
    for (size_t i = 1; i <= total_allocations; ++i) {
        allocation = events = 0;
        fail_at = i;
        assert(gultall_preview_parse(source, (unsigned)end, receive, NULL) == -12);
        assert(live == 0);
    }
    fail_at = 0;
    for (size_t i = 1; i <= total_events; ++i) {
        allocation = events = 0;
        abort_at = i;
        assert(gultall_preview_parse(source, (unsigned)end, receive, NULL) == -125);
        assert(live == 0);
    }
    printf("MD4C cleaned up after %zu allocation failures and %zu callback aborts\n",
           total_allocations, total_events);
}
