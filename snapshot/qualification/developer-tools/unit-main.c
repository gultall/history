#include <stdio.h>
#include <stdlib.h>
#include "unit.h"

void *QuantityAlloc(void *(*allocate)(size_t));
void Quantity(void *parser, int token, int value, int *result);
void QuantityFree(void *parser, void (*release)(void *));

int main(void)
{
    int result = 0;
    void *parser = QuantityAlloc(malloc);
    if (!parser)
        return 1;
    Quantity(parser, NUMBER, 4, &result);
    Quantity(parser, DOZEN, 0, &result);
    Quantity(parser, 0, 0, &result);
    QuantityFree(parser, free);
    printf("%d\n", result);
    return result != 48;
}
