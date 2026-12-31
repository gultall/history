/* Native MD4C adapter. Callback text is borrowed only until the callback
 * returns. A nonzero callback result aborts parsing and is returned intact.
 * Neither the parser nor the adapter retains source or userdata. */
#include "../../user_memory.h"
#include <limits.h>

typedef int (*preview_event)(void *, unsigned, unsigned, unsigned, const char *, unsigned);

#ifndef MD4C_HOST_TEST
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
int memcmp(const void *, const void *, size_t);

typedef union {
    max_align_t align;
    size_t bytes;
} Allocation;

/* Each allocation owns one native mapping. A failed resize preserves the
 * original allocation. There is no process-global parser allocation state. */
static void *parser_malloc(size_t bytes) {
    if (!bytes) bytes = 1;
    if (bytes > SIZE_MAX - sizeof(Allocation) - 4095) return NULL;
    size_t mapped = (bytes + sizeof(Allocation) + 4095) & ~(size_t)4095;
    int64_t address = gultall_allocate(0, mapped, 3);
    if (address < 0) return NULL;
    Allocation *header = (void *)(uintptr_t)address;
    header->bytes = bytes;
    return header + 1;
}

static void parser_free(void *address) {
    if (!address) return;
    Allocation *header = (Allocation *)address - 1;
    size_t mapped = (header->bytes + sizeof(*header) + 4095) & ~(size_t)4095;
    gultall_release((uintptr_t)header, mapped);
}

static void *parser_realloc(void *address, size_t bytes) {
    if (!address) return parser_malloc(bytes);
    Allocation *header = (Allocation *)address - 1;
    if (bytes <= header->bytes) return address;
    void *next = parser_malloc(bytes);
    if (next) {
        memcpy(next, address, header->bytes);
        parser_free(address);
    }
    return next;
}
#else
#include <string.h>
#include <stdlib.h>
#ifdef MD4C_TEST_ALLOCATIONS
/* The host fault-injection harness supplies these three functions. */
void *parser_malloc(size_t bytes);
void *parser_realloc(void *address, size_t bytes);
void parser_free(void *address);
#else
static void *parser_malloc(size_t size) { return malloc(size ? size : 1); }
static void *parser_realloc(void *address, size_t size) { return realloc(address, size ? size : 1); }
static void parser_free(void *address) { free(address); }
#endif
#endif

static void *parser_search(const void *key, const void *data, size_t count, size_t size,
                           int (*compare)(const void *, const void *)) {
    const unsigned char *bytes = data;
    while (count) {
        size_t middle = count / 2;
        const unsigned char *element = bytes + middle * size;
        int order = compare(key, element);
        if (!order) return (void *)element;
        if (order < 0) {
            count = middle;
        } else {
            bytes = element + size;
            count -= middle + 1;
        }
    }
    return NULL;
}

static void swap_bytes(unsigned char *left, unsigned char *right, size_t size) {
    for (size_t i = 0; i < size; ++i) {
        unsigned char byte = left[i];
        left[i] = right[i];
        right[i] = byte;
    }
}

static void sift(unsigned char *data, size_t root, size_t count, size_t size,
                 int (*compare)(const void *, const void *)) {
    while (root < count / 2) {
        size_t child = 2 * root + 1;
        if (child + 1 < count && compare(data + child * size, data + (child + 1) * size) < 0)
            ++child;
        if (compare(data + root * size, data + child * size) >= 0) return;
        swap_bytes(data + root * size, data + child * size, size);
        root = child;
    }
}

/* Label hash collisions can be input-controlled. Use allocation-free
 * heapsort and binary search to retain the parser's complexity bounds. */
static void parser_sort(void *data, size_t count, size_t size,
                        int (*compare)(const void *, const void *)) {
    unsigned char *bytes = data;
    for (size_t i = count / 2; i; --i)
        sift(bytes, i - 1, count, size, compare);
    while (count > 1) {
        --count;
        swap_bytes(bytes, bytes + count * size, size);
        sift(bytes, 0, count, size, compare);
    }
}

static int parser_strncmp(const char *left, const char *right, size_t count) {
    for (; count; --count, ++left, ++right) {
        int difference = (unsigned char)*left - (unsigned char)*right;
        if (difference || !*left) return difference;
    }
    return 0;
}

static const char *parser_strchr(const char *text, int scalar) {
    do {
        if ((unsigned char)*text == (unsigned char)scalar) return text;
    } while (*text++);
    return NULL;
}

typedef struct {
    preview_event emit;
    void *user;
} Adapter;

static int emit(Adapter *adapter, unsigned event, unsigned kind, unsigned detail,
                const char *text, unsigned size) {
    return adapter->emit(adapter->user, event, kind, detail, text, size);
}

/* The parse's initial line analysis can run before any content events. */
#define GULTALL_MD4C_POLL(user) emit((user), 6, 0, 0, NULL, 0)
#define GULTALL_MD4C
#define malloc parser_malloc
#define realloc parser_realloc
#define free parser_free
#define bsearch parser_search
#define qsort parser_sort
#define strlen user_strlen
#define strchr parser_strchr
#define strncmp parser_strncmp
#include "../../../vendor/md4c/md4c.c"
#include "../../../vendor/md4c/entity.c"
#undef strlen
#undef strncmp

static int open_block(MD_BLOCKTYPE kind, void *detail, void *user) {
    unsigned value = 0;
    switch (kind) {
        case MD_BLOCK_H: value = ((MD_BLOCK_H_DETAIL *)detail)->level; break;
        case MD_BLOCK_OL: value = ((MD_BLOCK_OL_DETAIL *)detail)->start; break;
        case MD_BLOCK_TH:
        case MD_BLOCK_TD: value = ((MD_BLOCK_TD_DETAIL *)detail)->align; break;
        case MD_BLOCK_LI: {
            const MD_BLOCK_LI_DETAIL *item = detail;
            if (item->is_task) value = item->task_mark == ' ' ? 1 : 2;
            break;
        }
        default: break;
    }
    return emit(user, 0, kind, value, NULL, 0);
}

static int close_block(MD_BLOCKTYPE kind, void *detail, void *user) {
    (void)detail;
    return emit(user, 1, kind, 0, NULL, 0);
}

static int open_span(MD_SPANTYPE kind, void *detail, void *user) {
    (void)detail;
    return emit(user, 2, kind, 0, NULL, 0);
}

static int close_span(MD_SPANTYPE kind, void *detail, void *user) {
    (void)detail;
    return emit(user, 3, kind, 0, NULL, 0);
}

static int write_text(MD_TEXTTYPE kind, const char *text, MD_SIZE size, void *user) {
    if (kind == MD_TEXT_ENTITY) {
        const ENTITY *entity = entity_lookup(text, size);
        if (entity)
            return emit(user, 5, entity->codepoints[0], entity->codepoints[1], NULL, 0);
    }
    return emit(user, 4, kind, 0, text, size);
}

int gultall_preview_parse(const char *source, unsigned length, preview_event callback, void *user) {
    /* MD4C uses signed mark indices and some unsigned intermediate sizes.
     * This preview-only limit leaves room for its per-input growth factors.
     * The document buffer, editing, and saving do not use this limit. */
    if (length > 16 * 1024 * 1024) return -27;
    const MD_PARSER parser = {
        .flags = MD_FLAG_TABLES | MD_FLAG_TASKLISTS,
        .enter_block = open_block, .leave_block = close_block,
        .enter_span = open_span, .leave_span = close_span, .text = write_text,
    };
    Adapter adapter = {callback, user};
    int result = md_parse(source, length, &parser, &adapter);
    return result == -1 ? -12 : result;
}
