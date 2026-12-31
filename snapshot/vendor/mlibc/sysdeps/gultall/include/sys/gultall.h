#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Return the native process identity shared by all threads of this program. */
uint64_t gultall_native_process_id(void);

#ifdef __cplusplus
}
#endif
