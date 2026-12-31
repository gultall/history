#include "oniguruma.h"
#include <stddef.h>

enum { CAPTURES = 16 };
typedef struct {
    int start, end;
} Span;

/* One editor event thread owns the engine and all regex and region handles. */
int editor_regex_init(void) {
    OnigEncoding encodings[] = {ONIG_ENCODING_UTF8};
    onig_set_parse_depth_limit(100);
    onig_set_match_stack_limit_size(8192);
    onig_set_retry_limit_in_match(4096);
    onig_set_retry_limit_in_search(8192);
    return onig_initialize(encodings, 1);
}

int editor_regex_compile(const unsigned char *pattern, size_t len, OnigRegex *regex) {
    return onig_new(regex, pattern, pattern + len, ONIG_OPTION_CAPTURE_GROUP,
                    ONIG_ENCODING_UTF8, ONIG_SYNTAX_DEFAULT, NULL);
}

/* Returns 1 for a match, 0 for mismatch, and -1 when matching fails. */
int editor_regex_search(OnigRegex regex, OnigRegion *region, const unsigned char *line,
                        size_t len, size_t start, Span spans[CAPTURES]) {
    int result = onig_search(regex, line, line + len, line + start, line + len,
                             region, ONIG_OPTION_NONE);
    if (result < 0) return result == ONIG_MISMATCH ? 0 : -1;
    for (int i = 0; i < CAPTURES; ++i) {
        spans[i] = i < region->num_regs ? (Span){region->beg[i], region->end[i]} : (Span){-1, -1};
    }
    return 1;
}
