#include "oniguruma.h"

#include <assert.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>

typedef struct {
    int start, end;
} Span;

int editor_regex_init(void);
int editor_regex_compile(const unsigned char *, size_t, OnigRegex *);
int editor_regex_search(OnigRegex, OnigRegion *, const unsigned char *, size_t,
                        size_t, Span *);

void *__real_malloc(size_t);
void *__real_calloc(size_t, size_t);
void *__real_realloc(void *, size_t);
void __real_free(void *);

static size_t live;
static unsigned fail_at, attempts;
static bool failed;

static bool fail_allocation(void)
{
    if (fail_at != 0 && ++attempts == fail_at) {
        failed = true;
        return true;
    }
    return false;
}

void *__wrap_malloc(size_t size)
{
    if (fail_allocation()) return NULL;
    void *p = __real_malloc(size);
    if (p != NULL) ++live;
    return p;
}

void *__wrap_calloc(size_t count, size_t size)
{
    if (fail_allocation()) return NULL;
    void *p = __real_calloc(count, size);
    if (p != NULL) ++live;
    return p;
}

/* The region requests nonzero sizes. Failure leaves the old block live. */
void *__wrap_realloc(void *old, size_t size)
{
    if (fail_allocation()) return NULL;
    bool fresh = old == NULL;
    void *p = __real_realloc(old, size);
    if (fresh && p != NULL) ++live;
    return p;
}

void __wrap_free(void *p)
{
    if (p != NULL) {
        assert(live > 0);
        --live;
    }
    __real_free(p);
}

static void matches(OnigRegex regex, OnigRegion *region, int last_group)
{
    static const unsigned char line[] = "aaaaaaaaaaaa";
    Span spans[16];
    assert(editor_regex_search(regex, region, line, sizeof(line) - 1, 0, spans) == 1);
    assert(spans[0].start == 0 && spans[0].end == last_group);
    assert(spans[last_group].start == last_group - 1);
    assert(spans[last_group].end == last_group);
}

static void check_failure(OnigRegex small, OnigRegex large, bool grow,
                          unsigned fail_index, bool retry)
{
    static const unsigned char line[] = "aaaaaaaaaaaa";
    const size_t before = live;
    OnigRegion *region = onig_region_new();
    assert(region != NULL);
    if (grow) matches(small, region, 1);

    Span spans[16];
    attempts = 0;
    failed = false;
    fail_at = fail_index;
    int result = editor_regex_search(large, region, line, sizeof(line) - 1, 0, spans);
    fail_at = 0;
    assert(failed && result == -1);

    if (retry) {
        /* A failed resize must also leave the previous captures readable. */
        assert(region->num_regs == (grow ? 2 : 0));
        if (grow) assert(region->beg[1] == 0 && region->end[1] == 1);
        matches(large, region, 12);
    }
    onig_region_free(region, 1);
    if (live != before) {
        fprintf(stderr, "%s allocation %u leaked storage%s\n",
                grow ? "growth" : "initial", fail_index, retry ? " after retry" : "");
        exit(EXIT_FAILURE);
    }
}

int main(void)
{
    static const unsigned char small_pattern[] = "(a)";
    static const unsigned char large_pattern[] = "(a)(a)(a)(a)(a)(a)(a)(a)(a)(a)(a)(a)";
    OnigRegex small, large;
    assert(editor_regex_init() == 0);
    assert(editor_regex_compile(small_pattern, sizeof(small_pattern) - 1, &small) == 0);
    assert(editor_regex_compile(large_pattern, sizeof(large_pattern) - 1, &large) == 0);
    for (unsigned i = 1; i <= 2; ++i) {
        check_failure(small, large, false, i, false);
        check_failure(small, large, false, i, true);
        check_failure(small, large, true, i, false);
        check_failure(small, large, true, i, true);
    }
    onig_free(large);
    onig_free(small);
    assert(onig_end() == 0);
    assert(live == 0);
    puts("Editor regex region allocation rollback and retry passed");
}
