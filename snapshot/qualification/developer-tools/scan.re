#include <stdio.h>
#include <stdlib.h>
#include "expr.tab.h"

extern int yylval;

int yylex(void)
{
    static char line[256];
    static const char *cursor;
    if (!cursor) {
        if (!fgets(line, sizeof line, stdin))
            return 0;
        cursor = line;
    }
    for (;;) {
        const char *start = cursor;
        const char *YYCURSOR = cursor;
        /*!re2c
            re2c:define:YYCTYPE = char;
            re2c:yyfill:enable = 0;

            [0-9]+ { cursor = YYCURSOR; yylval = atoi(start); return NUMBER; }
            [ \t]+ { cursor = YYCURSOR; continue; }
            "\x00" { return 0; }
            *      { cursor = YYCURSOR; return (unsigned char)*start; }
        */
    }
}
