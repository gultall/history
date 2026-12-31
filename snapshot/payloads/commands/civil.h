#ifndef GULTALL_CIVIL_H
#define GULTALL_CIVIL_H
#include <stdbool.h>
static inline bool civil_leap(unsigned y) {
    return y%4==0&&(y%100!=0||y%400==0);
}
static inline unsigned civil_days(unsigned y,unsigned m) {
    static const unsigned days[]= {
        31,28,31,30,31,30,31,31,30,31,30,31
    };
    return days[m-1]+(m==2&&civil_leap(y));
}
#endif
