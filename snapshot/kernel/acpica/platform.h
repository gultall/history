#ifndef GULTALL_ACPICA_PLATFORM_H
#define GULTALL_ACPICA_PLATFORM_H

#define ACPI_MACHINE_WIDTH 64
#define ACPI_USE_LOCAL_CACHE
#define ACPI_USE_NATIVE_DIVIDE
#define ACPI_USE_NATIVE_MATH64
#define ACPI_REDUCED_HARDWARE 1
#define ACPI_SINGLE_THREADED
#define ACPI_FLUSH_CPU_CACHE()

/* Use the compiler and type definitions selected by acenv.h and its fallback
 * libc. Boot owns ACPICA on the BSP, then the sleeping runtime lock
 * serializes all interpreter operations and their deferred notifications. */
#include <stddef.h>

#endif
