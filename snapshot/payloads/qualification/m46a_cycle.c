#ifndef M46A_MEMBER
#error M46A_MEMBER must name this member's fixture function
#endif

extern void m46a_record(int);
int M46A_MEMBER(void) { return M46A_VALUE; }

__attribute__((constructor)) static void setup(void) { m46a_record(M46A_VALUE); }
__attribute__((destructor)) static void teardown(void) { m46a_record(-M46A_VALUE); }
