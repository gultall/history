#include "acpi.h"
#include "acclib.h"

extern void *gultall_aml_alloc(ACPI_SIZE size);
extern void gultall_aml_free(void *memory);
extern ACPI_PHYSICAL_ADDRESS gultall_aml_rsdp(void);
extern const void *gultall_aml_table(ACPI_PHYSICAL_ADDRESS, ACPI_SIZE);
extern void *gultall_aml_region(ACPI_PHYSICAL_ADDRESS, UINT64, UINT8, UINT64);
extern UINT64 gultall_aml_time(void);
extern UINT8 gultall_aml_runtime(void);
extern UINT8 gultall_aml_s5_active(void);
extern UINT8 gultall_aml_psr_lock_fixture(void);
extern UINT32 gultall_aml_psr_lock_begin(void);
extern UINT32 gultall_aml_psr_lock_end(void);
extern UINT8 gultall_aml_expired(void);
extern UINT8 gultall_aml_bind_ec(UINT16 data, UINT16 command, UINT8 gpe, UINT8 global_lock);
extern UINT32 gultall_aml_ec(UINT8 address, UINT8 write, UINT8 value);
extern void gultall_aml_denied(UINT8 space, UINT8 write, UINT64 address, UINT32 width, UINT8 reason);
extern void gultall_aml_runtime_denied(UINT8 space, UINT8 write, UINT32 width, UINT8 reason);
extern UINT8 gultall_aml_amd_gpio_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value);
extern UINT8 gultall_aml_s5_ecam_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value);
extern UINT64 gultall_aml_s5_pci_address(UINT32 bdf, UINT32 register_offset);
extern UINT8 gultall_aml_s5_add_gpio(UINT64 base, UINT64 length, UINT8 writable);
extern void gultall_aml_adls_community5(UINT32 base);
extern UINT8 gultall_aml_adls_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value);
extern UINT8 gultall_aml_register_amd_gpio(UINT32 base, UINT32 length);
extern UINT8 gultall_aml_vmware_s5_write(UINT32, UINT16, UINT32, UINT64);
extern UINT8 gultall_aml_virtualbox_debug_io(UINT16 port, UINT32 width);
extern UINT8 gultall_aml_timer_read(UINT16, UINT32);
extern UINT8 gultall_aml_vendor_smi(UINT16 port, UINT32 width, UINT32 value);
extern UINT8 gultall_aml_pm1a_status_high_read(UINT16 port, UINT32 width, UINT32 *value);
extern UINT8 gultall_aml_pm1a_status_high_write(UINT16 port, UINT32 width, UINT32 value);
extern void gultall_aml_enable_i8042(void);
extern void gultall_aml_lap_mode(UINT8 state);
extern void gultall_aml_ac_notified(UINT8 query);
extern UINT64 gultall_aml_amd_psr_smu_base(void);
extern UINT8 gultall_aml_amd_psr_smu_transfer(UINT32 index, UINT8 write, UINT32 *value);
extern UINT8 gultall_aml_facs_held(void);
extern UINT8 gultall_aml_add_debug_buffer(UINT64 base, UINT64 limit);
extern void gultall_aml_delay(UINT64 microseconds);
extern void gultall_aml_sleep(UINT64 microseconds);
extern void gultall_aml_log(const char *text);
extern void gultall_aml_trackpad_namespace(UINT32 node, UINT32 hid, UINT32 match,
                                         UINT32 sta, UINT64 flags);
extern void gultall_aml_trackpad_parent(UINT32 controller, UINT32 dsdt,
                                     UINT32 bytes, UINT32 revision);
extern UINT32 gultall_aml_in(UINT16 port, UINT32 width);
extern void gultall_aml_out(UINT16 port, UINT32 width, UINT32 value);
extern UINT8 gultall_aml_pci_read(UINT16 segment, UINT32 bdf, UINT16 reg, UINT32 width, UINT64 *value);
extern void gultall_aml_pci_write(UINT32 bdf, UINT16 reg, UINT32 width, UINT32 value);

void AcpiOsVprintf(const char *format, va_list args) {
    char buffer[256];
    vsnprintf(buffer, sizeof buffer, format, args);
    gultall_aml_log(buffer);
}
void AcpiOsPrintf(const char *format, ...) {
    va_list args;
    va_start(args, format);
    AcpiOsVprintf(format, args);
    va_end(args);
}

ACPI_STATUS AcpiOsInitialize(void) { return AE_OK; }
ACPI_STATUS AcpiOsTerminate(void) { return AE_OK; }
ACPI_THREAD_ID AcpiOsGetThreadId(void) { return 1; }
ACPI_PHYSICAL_ADDRESS AcpiOsGetRootPointer(void) { return gultall_aml_rsdp(); }
void *AcpiOsAllocate(ACPI_SIZE size) { return gultall_aml_alloc(size); }
void AcpiOsFree(void *memory) { gultall_aml_free(memory); }
UINT64 AcpiOsGetTimer(void) { return gultall_aml_time() / 100; }
void AcpiOsStall(UINT32 microseconds) { gultall_aml_delay(microseconds); }
void AcpiOsSleep(UINT64 milliseconds) {
    gultall_aml_sleep(milliseconds > ACPI_UINT64_MAX / 1000
        ? ACPI_UINT64_MAX : milliseconds * 1000);
}

/* Page ownership remains with firmware and the kernel root owns the mapping.
 * The normal ACPICA SystemMemory handler is replaced below so this callback
 * is used for table storage only. */
void *AcpiOsMapMemory(ACPI_PHYSICAL_ADDRESS address, ACPI_SIZE length) {
    return (void *)gultall_aml_table(address, length);
}
void AcpiOsUnmapMemory(void *address, ACPI_SIZE length) {
    (void)address;
    (void)length;
}

ACPI_STATUS AcpiOsPredefinedOverride(const ACPI_PREDEFINED_NAMES *entry, ACPI_STRING *replacement) {
    (void)entry;
    *replacement = NULL;
    return AE_OK;
}
ACPI_STATUS AcpiOsTableOverride(ACPI_TABLE_HEADER *entry, ACPI_TABLE_HEADER **replacement) {
    (void)entry;
    *replacement = NULL;
    return AE_OK;
}
ACPI_STATUS AcpiOsPhysicalTableOverride(ACPI_TABLE_HEADER *entry,
                                       ACPI_PHYSICAL_ADDRESS *address, UINT32 *length) {
    (void)entry;
    *address = 0;
    *length = 0;
    return AE_OK;
}

/* No competing continuation can signal a blocked semaphore in this
 * synchronous boot host. A deadlock returns an ACPICA error. */
struct semaphore {
    UINT32 max;
    UINT32 units;
};

ACPI_STATUS AcpiOsCreateSemaphore(UINT32 max, UINT32 initial, ACPI_SEMAPHORE *handle) {
    if (initial > max) return AE_BAD_PARAMETER;
    struct semaphore *s = gultall_aml_alloc(sizeof *s);
    if (!s) return AE_NO_MEMORY;
    *s = (struct semaphore){max, initial};
    *handle = s;
    return AE_OK;
}
ACPI_STATUS AcpiOsDeleteSemaphore(ACPI_SEMAPHORE handle) {
    gultall_aml_free(handle);
    return AE_OK;
}
ACPI_STATUS AcpiOsWaitSemaphore(ACPI_SEMAPHORE handle, UINT32 units, UINT16 timeout) {
    struct semaphore *s = handle;
    if (units > s->units) {
        if (timeout != ACPI_WAIT_FOREVER) {
            AcpiOsSleep(timeout);
            return AE_TIME;
        }
        return AE_SUPPORT;
    }
    s->units -= units;
    return AE_OK;
}
ACPI_STATUS AcpiOsSignalSemaphore(ACPI_SEMAPHORE handle, UINT32 units) {
    struct semaphore *s = handle;
    if (units > s->max - s->units) return AE_LIMIT;
    s->units += units;
    return AE_OK;
}

/* The BSP owns ACPICA at boot, then the kernel serializes entire interpreter
 * operations. The SCI top half does not enter ACPICA. */
ACPI_STATUS AcpiOsCreateLock(ACPI_SPINLOCK *handle) {
    static char boot_lock;
    *handle = &boot_lock;
    return AE_OK;
}
void AcpiOsDeleteLock(ACPI_SPINLOCK handle) { (void)handle; }
ACPI_CPU_FLAGS AcpiOsAcquireLock(ACPI_SPINLOCK handle) {
    (void)handle;
    return 0;
}
void AcpiOsReleaseLock(ACPI_SPINLOCK handle, ACPI_CPU_FLAGS flags) {
    (void)handle;
    (void)flags;
}

/* Notify callbacks run after AML unwinds, on the interpreter owner. This
 * host's SCI transport dispatches EC query methods in worker context. */
struct notification {
    struct notification *next;
    ACPI_OSD_EXEC_CALLBACK callback;
    void *context;
};

static struct notification *notifications;
static struct notification **notification_tail = &notifications;

ACPI_STATUS AcpiOsExecute(ACPI_EXECUTE_TYPE type, ACPI_OSD_EXEC_CALLBACK callback, void *context) {
    if (type != OSL_NOTIFY_HANDLER) return AE_SUPPORT;
    if (gultall_aml_expired()) return AE_TIME;
    struct notification *work = AcpiOsAllocate(sizeof *work);
    if (!work) return AE_NO_MEMORY;
    *work = (struct notification){NULL, callback, context};
    *notification_tail = work;
    notification_tail = &work->next;
    return AE_OK;
}

void AcpiOsWaitEventsComplete(void) {
    while (notifications) {
        struct notification *work = notifications;
        notifications = work->next;
        if (!notifications) notification_tail = &notifications;
        work->callback(work->context);
        AcpiOsFree(work);
    }
}
ACPI_STATUS AcpiOsSignal(UINT32 function, void *data) {
    (void)function;
    (void)data;
    return AE_SUPPORT;
}

static BOOLEAN valid_access(UINT64 offset, UINT32 width, UINT32 max_width, UINT64 last) {
    if (!(width == 8 || width == 16 || width == 32 || width == 64) || width > max_width)
        return FALSE;
    UINT64 bytes = width / 8;
    return offset <= last && offset % bytes == 0 && bytes - 1 <= last - offset;
}

#include "amd_psr_smu.h"

ACPI_STATUS AcpiOsReadPort(ACPI_IO_ADDRESS port, UINT32 *value, UINT32 width) {
    if (!valid_access(port, width, 32, 0xffff)) {
        gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_IO, FALSE, port, width, 1);
        return AE_BAD_PARAMETER;
    }
    if (!gultall_aml_runtime()) {
        *value = gultall_aml_in((UINT16)port, width);
        return AE_OK;
    }
    if (gultall_aml_timer_read((UINT16)port, width)) {
        *value = gultall_aml_in((UINT16)port, width);
        return AE_OK;
    }
    if (port == 0x80 && width == 8 && gultall_aml_psr_lock_fixture()) {
        *value = 0;
        return AE_OK;
    }
    if (gultall_aml_pm1a_status_high_read((UINT16)port, width, value))
        return AE_OK;
    gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_IO, FALSE, port, width, 2);
    return AE_SUPPORT;
}
ACPI_STATUS AcpiOsWritePort(ACPI_IO_ADDRESS port, UINT32 value, UINT32 width) {
    if (!valid_access(port, width, 32, 0xffff)) {
        gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_IO, TRUE, port, width, 1);
        return AE_BAD_PARAMETER;
    }
    if (!gultall_aml_runtime()) {
        gultall_aml_out((UINT16)port, width, value);
        return AE_OK;
    }
    /* Discard firmware POST/debug output on ports 0x80/0x81 without issuing
     * wide writes into adjacent ISA ports. */
    if (port == 0x80 || port == 0x81) return AE_OK;
    if (gultall_aml_virtualbox_debug_io((UINT16)port, width)) return AE_OK;
    UINT8 smi = gultall_aml_vendor_smi((UINT16)port, width, value);
    if (smi != 0) return smi == 1 ? AE_OK : AE_SUPPORT;
    if (gultall_aml_pm1a_status_high_write((UINT16)port, width, value)) return AE_OK;
    gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_IO, TRUE, port, width, 2);
    return AE_SUPPORT;
}

static UINT32 bdf(const ACPI_PCI_ID *id) {
    return ((UINT32)id->Bus << 16) | ((UINT32)id->Device << 11) | ((UINT32)id->Function << 8);
}
static BOOLEAN pci_address(const ACPI_PCI_ID *id) {
    return id->Bus < 256 && id->Device < 32 && id->Function < 8;
}
ACPI_STATUS AcpiOsReadPciConfiguration(ACPI_PCI_ID *id, UINT32 reg, UINT64 *value, UINT32 width) {
    if (!pci_address(id) || !valid_access(reg, width, 32, 4095)) {
        if (gultall_aml_runtime())
            gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, FALSE, reg, width, 1);
        return AE_SUPPORT;
    }
    if (gultall_aml_pci_read(id->Segment, bdf(id), (UINT16)reg, width, value))
        return AE_OK;
    if (gultall_aml_runtime())
        gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, FALSE, reg, width, 2);
    return AE_SUPPORT;
}
ACPI_STATUS AcpiOsWritePciConfiguration(ACPI_PCI_ID *id, UINT32 reg, UINT64 value, UINT32 width) {
    if (id->Segment) {
        if (gultall_aml_runtime())
            gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, TRUE, reg, width, 4);
        return AE_SUPPORT;
    }
    if (gultall_aml_runtime()) {
        if (!gultall_aml_s5_active()) {
            gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, TRUE, reg, width, 2);
            return AE_SUPPORT;
        }
        if (!pci_address(id) || !valid_access(reg, width, 32, 4095)) {
            gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, TRUE, reg, width, 1);
            return AE_SUPPORT;
        }
        if (gultall_aml_vmware_s5_write(bdf(id), (UINT16)reg, width, value))
            return AE_OK;
        UINT64 address = gultall_aml_s5_pci_address(bdf(id), reg);
        if (!address) {
            gultall_aml_denied(ACPI_ADR_SPACE_PCI_CONFIG, TRUE, reg, width, 2);
            return AE_SUPPORT;
        }
        return gultall_aml_s5_ecam_access(address, width, TRUE, &value) == 1
            ? AE_OK : AE_SUPPORT;
    }
    if (!pci_address(id) || !valid_access(reg, width, 32, 255)) return AE_SUPPORT;
    gultall_aml_pci_write(bdf(id), (UINT16)reg, width, (UINT32)value);
    return AE_OK;
}

ACPI_STATUS AcpiOsReadMemory(ACPI_PHYSICAL_ADDRESS address, UINT64 *value, UINT32 width) {
    if (!valid_access(address, width, 64, ACPI_UINT64_MAX)) {
        gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_MEMORY, FALSE, address, width, 1);
        return AE_BAD_PARAMETER;
    }
    if (amd_psr_smu_address(address)) return amd_psr_smu_access(address, width, FALSE, value);
    if (gultall_aml_runtime()) {
        UINT8 gpio = gultall_aml_amd_gpio_access(address, width, FALSE, value);
        if (gpio != 0) return gpio == 1 ? AE_OK : AE_SUPPORT;
        if ((width == 8 || width == 32) && !gultall_aml_s5_active()) {
            UINT8 tx = gultall_aml_adls_access(address, width, FALSE, value);
            if (tx != 0) return tx == 1 ? AE_OK : AE_SUPPORT;
        }
        UINT8 result = gultall_aml_s5_ecam_access(address, width, FALSE, value);
        if (result != 0) return result == 1 ? AE_OK : AE_SUPPORT;
    }
    const volatile void *p = gultall_aml_region(address, width / 8, FALSE, 0);
    if (!p) return AE_BAD_ADDRESS;
    switch (width) {
    case 8: *value = *(const volatile UINT8 *)p; break;
    case 16: *value = *(const volatile UINT16 *)p; break;
    case 32: *value = *(const volatile UINT32 *)p; break;
    case 64: *value = *(const volatile UINT64 *)p; break;
    }
    return AE_OK;
}
ACPI_STATUS AcpiOsWriteMemory(ACPI_PHYSICAL_ADDRESS address, UINT64 value, UINT32 width) {
    if (!valid_access(address, width, 64, ACPI_UINT64_MAX)) {
        gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_MEMORY, TRUE, address, width, 1);
        return AE_BAD_PARAMETER;
    }
    if (amd_psr_smu_address(address)) return amd_psr_smu_access(address, width, TRUE, &value);
    BOOLEAN runtime = gultall_aml_runtime();
    BOOLEAN s5 = gultall_aml_s5_active();
    if (runtime) {
        UINT8 gpio = gultall_aml_amd_gpio_access(address, width, TRUE, &value);
        if (gpio != 0) return gpio == 1 ? AE_OK : AE_SUPPORT;
        UINT8 result = gultall_aml_s5_ecam_access(address, width, TRUE, &value);
        if (result != 0) return result == 1 ? AE_OK : AE_SUPPORT;
        if (!s5 && (width == 8 || width == 32)) {
            UINT8 tx = gultall_aml_adls_access(address, width, TRUE, &value);
            if (tx != 0) return tx == 1 ? AE_OK : AE_SUPPORT;
        }
    }
    volatile void *p = gultall_aml_region(address, width / 8, TRUE, value);
    if (!p) return runtime && !s5 ? AE_SUPPORT : AE_BAD_ADDRESS;
    switch (width) {
    case 8: *(volatile UINT8 *)p = (UINT8)value; break;
    case 16: *(volatile UINT16 *)p = (UINT16)value; break;
    case 32: *(volatile UINT32 *)p = (UINT32)value; break;
    case 64: *(volatile UINT64 *)p = value; break;
    }
    return AE_OK;
}

static ACPI_STATUS memory_space(UINT32 function, ACPI_PHYSICAL_ADDRESS address, UINT32 width,
                                UINT64 *value, void *handler, void *region) {
    (void)handler;
    (void)region;
    if (function == ACPI_READ) return AcpiOsReadMemory(address, value, width);
    if (function == ACPI_WRITE) return AcpiOsWriteMemory(address, *value, width);
    return AE_BAD_PARAMETER;
}

struct trackpad {
    UINT64 pci_window_start;
    UINT64 pci_window_end;
    UINT32 controller_mmio;
    UINT32 controller_size;
    UINT32 gpio_mmio;
    UINT32 gpio_size;
    UINT32 controller;
    UINT32 bus_hz;
    UINT32 irq;
    UINT32 gpio_irq;
    UINT16 address;
    UINT16 descriptor;
    UINT8 irq_flags;
    UINT8 gpio_irq_flags;
    UINT8 gpio;
    UINT8 stage;
};

_Static_assert(sizeof(struct trackpad) == 56, "trackpad resource ABI");

struct resources {
    ACPI_HANDLE device;
    ACPI_HANDLE controller;
    ACPI_HANDLE interrupt_controller;
    struct trackpad info;
    BOOLEAN irq_found;
};

static ACPI_STATUS set_irq(struct resources *r, UINT32 irq, UINT8 triggering,
                           UINT8 polarity, UINT8 shareable, BOOLEAN gpio) {
    if (r->irq_found || shareable || polarity > ACPI_ACTIVE_LOW || triggering > ACPI_EDGE_SENSITIVE)
        return AE_BAD_DATA;
    r->irq_found = TRUE;
    r->info.irq = irq;
    r->info.irq_flags = (UINT8)((triggering == ACPI_LEVEL_SENSITIVE ? 1 : 0)
                              | (polarity == ACPI_ACTIVE_LOW ? 2 : 0));
    r->info.gpio = gpio;
    return AE_OK;
}

static ACPI_STATUS read_resource(ACPI_RESOURCE *resource, void *opaque) {
    struct resources *r = opaque;
    switch (resource->Type) {
    case ACPI_RESOURCE_TYPE_SERIAL_BUS: {
        ACPI_RESOURCE_I2C_SERIALBUS *i2c = &resource->Data.I2cSerialBus;
        if (i2c->Type != ACPI_RESOURCE_SERIAL_TYPE_I2C) break;
        ACPI_RESOURCE_SOURCE *source = &i2c->ResourceSource;
        if (r->controller || i2c->ProducerConsumer != ACPI_CONSUMER ||
            i2c->SlaveMode != ACPI_CONTROLLER_INITIATED ||
            i2c->AccessMode != ACPI_I2C_7BIT_MODE ||
            i2c->SlaveAddress < 8 || i2c->SlaveAddress >= 120 ||
            !i2c->ConnectionSpeed || !source->StringPtr || !source->StringLength ||
            source->StringPtr[source->StringLength - 1]) return AE_BAD_DATA;
        ACPI_STATUS status = AcpiGetHandle(r->device, source->StringPtr, &r->controller);
        if (ACPI_FAILURE(status)) return status;
        r->info.address = i2c->SlaveAddress;
        r->info.bus_hz = i2c->ConnectionSpeed;
        break;
    }
    case ACPI_RESOURCE_TYPE_EXTENDED_IRQ: {
        ACPI_RESOURCE_EXTENDED_IRQ *irq = &resource->Data.ExtendedIrq;
        if (irq->ProducerConsumer != ACPI_CONSUMER || irq->InterruptCount != 1 ||
            irq->ResourceSource.StringLength) return AE_BAD_DATA;
        return set_irq(r, irq->Interrupt, irq->Triggering, irq->Polarity, irq->Shareable, FALSE);
    }
    case ACPI_RESOURCE_TYPE_GPIO: {
        ACPI_RESOURCE_GPIO *gpio = &resource->Data.Gpio;
        if (gpio->ConnectionType != ACPI_RESOURCE_GPIO_TYPE_INT) break;
        ACPI_RESOURCE_SOURCE *source = &gpio->ResourceSource;
        if (gpio->ProducerConsumer != ACPI_CONSUMER || gpio->PinTableLength != 1 ||
            !gpio->PinTable || !source->StringPtr || !source->StringLength ||
            source->StringPtr[source->StringLength - 1]) return AE_BAD_DATA;
        ACPI_STATUS status = AcpiGetHandle(r->device, source->StringPtr, &r->interrupt_controller);
        if (ACPI_FAILURE(status)) return status;
        return set_irq(r, gpio->PinTable[0], gpio->Triggering, gpio->Polarity, gpio->Shareable, TRUE);
    }
    }
    return AE_OK;
}

static BOOLEAN matches_hid(ACPI_HANDLE node, const char *expected, size_t length) {
    ACPI_DEVICE_INFO *info;
    if (ACPI_FAILURE(AcpiGetObjectInfo(node, &info))) return FALSE;
    BOOLEAN matches = info->Type == ACPI_TYPE_DEVICE && (info->Valid & ACPI_VALID_HID) &&
        info->HardwareId.Length == length && !memcmp(info->HardwareId.String, (void *)expected, length);
    ACPI_FREE(info);
    return matches;
}

struct platform_resources {
    UINT32 base;
    UINT32 size;
    UINT32 irq;
    UINT8 irq_flags;
    BOOLEAN irq_found;
};

static ACPI_STATUS platform_resource(ACPI_RESOURCE *resource, void *opaque) {
    struct platform_resources *out = opaque;
    if (resource->Type == ACPI_RESOURCE_TYPE_FIXED_MEMORY32) {
        ACPI_RESOURCE_FIXED_MEMORY32 *mem = &resource->Data.FixedMemory32;
        if (out->size || mem->WriteProtect != ACPI_READ_WRITE_MEMORY || !mem->Address ||
            !mem->AddressLength || mem->Address + (UINT64)mem->AddressLength > 0x100000000ull)
            return AE_BAD_DATA;
        out->base = mem->Address;
        out->size = mem->AddressLength;
    } else if (resource->Type == ACPI_RESOURCE_TYPE_EXTENDED_IRQ) {
        ACPI_RESOURCE_EXTENDED_IRQ *irq = &resource->Data.ExtendedIrq;
        if (out->irq_found || irq->ProducerConsumer != ACPI_CONSUMER || irq->InterruptCount != 1 ||
            irq->ResourceSource.StringLength || irq->Polarity > ACPI_ACTIVE_LOW ||
            irq->Triggering > ACPI_EDGE_SENSITIVE) return AE_BAD_DATA;
        out->irq_found = TRUE;
        out->irq = irq->Interrupt;
        out->irq_flags = (UINT8)((irq->Triggering == ACPI_LEVEL_SENSITIVE ? 1 : 0)
                                 | (irq->Polarity == ACPI_ACTIVE_LOW ? 2 : 0));
    }
    return AE_OK;
}

static ACPI_STATUS bind_amd_trackpad(struct resources *r) {
    if (!r->interrupt_controller ||
        !matches_hid(r->controller, "AMDI0010", sizeof "AMDI0010") ||
        !matches_hid(r->interrupt_controller, "AMDI0030", sizeof "AMDI0030")) return AE_SUPPORT;
    struct platform_resources i2c = {0}, gpio = {0};
    ACPI_STATUS status = AcpiWalkResources(r->controller, "_CRS", platform_resource, &i2c);
    if (ACPI_FAILURE(status)) return status;
    status = AcpiWalkResources(r->interrupt_controller, "_CRS", platform_resource, &gpio);
    if (ACPI_FAILURE(status)) return status;
    if (!i2c.size || !gpio.size || !gpio.irq_found) return AE_BAD_DATA;
    r->info.controller_mmio = i2c.base;
    r->info.controller_size = i2c.size;
    r->info.gpio_mmio = gpio.base;
    r->info.gpio_size = gpio.size;
    /* IRQ here is the parent of the GPIO provider. I2C is driven in PIO. */
    r->info.gpio_irq = gpio.irq;
    r->info.gpio_irq_flags = gpio.irq_flags;
    return AE_OK;
}

static ACPI_STATUS read_integer(ACPI_HANDLE node, char *name, ACPI_OBJECT_LIST *args, UINT64 *result) {
    ACPI_OBJECT value;
    ACPI_BUFFER output = {sizeof value, &value};
    ACPI_STATUS status = AcpiEvaluateObjectTyped(node, name, args, &output, ACPI_TYPE_INTEGER);
    if (ACPI_SUCCESS(status)) *result = value.Integer.Value;
    return status;
}

static BOOLEAN read_named_integer(ACPI_HANDLE scope, char *name, UINT64 *result) {
    ACPI_HANDLE node;
    ACPI_OBJECT_TYPE type;
    return ACPI_SUCCESS(AcpiGetHandle(scope, name, &node)) &&
        ACPI_SUCCESS(AcpiGetType(node, &type)) && type == ACPI_TYPE_INTEGER &&
        ACPI_SUCCESS(read_integer(scope, name, NULL, result));
}

static ACPI_STATUS read_pci_window(ACPI_RESOURCE *resource, void *opaque) {
    if (resource->Type != ACPI_RESOURCE_TYPE_ADDRESS64) return AE_OK;
    const ACPI_RESOURCE_ADDRESS64 *r = &resource->Data.Address64;
    const ACPI_ADDRESS64_ATTRIBUTE *a = &r->Address;
    struct trackpad *out = opaque;
    if (r->ResourceType != ACPI_MEMORY_RANGE || r->ProducerConsumer != ACPI_PRODUCER ||
        r->Decode != ACPI_POS_DECODE || r->MinAddressFixed != ACPI_ADDRESS_FIXED ||
        r->MaxAddressFixed != ACPI_ADDRESS_FIXED || !r->Info.Mem.WriteProtect ||
        a->TranslationOffset || !a->AddressLength || a->Maximum == ACPI_UINT64_MAX)
        return AE_OK;
    UINT64 start = a->Minimum < 0x100000000ull ? 0x100000000ull : a->Minimum;
    UINT64 end = a->Maximum + 1;
    if (end <= start || a->AddressLength != end - a->Minimum) return AE_OK;
    if (end - start > out->pci_window_end - out->pci_window_start) {
        out->pci_window_start = start;
        out->pci_window_end = end;
    }
    return AE_OK;
}

static void controller_pci_window(ACPI_HANDLE controller, struct trackpad *out) {
    ACPI_HANDLE root;
    if (ACPI_FAILURE(AcpiGetParent(controller, &root))) return;
    ACPI_DEVICE_INFO *info;
    if (ACPI_FAILURE(AcpiGetObjectInfo(root, &info))) return;
    BOOLEAN is_root = (info->Flags & ACPI_PCI_ROOT_BRIDGE) != 0;
    ACPI_FREE(info);
    if (!is_root) return;

    UINT64 value;
    ACPI_STATUS status = read_integer(root, "_SEG", NULL, &value);
    if (status != AE_NOT_FOUND && (ACPI_FAILURE(status) || value != 0)) return;
    status = read_integer(root, "_BBN", NULL, &value);
    if (status != AE_NOT_FOUND && (ACPI_FAILURE(status) || value != 0)) return;
    if (ACPI_FAILURE(AcpiWalkResources(root, "_CRS", read_pci_window, out))) {
        out->pci_window_start = 0;
        out->pci_window_end = 0;
    }
}

static ACPI_STATUS trackpad_resources(ACPI_HANDLE device, struct trackpad *out) {
    struct resources r = {.device = device};
    out->stage = 8;
    ACPI_STATUS status = AcpiWalkResources(device, "_CRS", read_resource, &r);
    if (ACPI_FAILURE(status)) return status;
    if (!r.controller || !r.irq_found) return AE_BAD_DATA;

    out->stage = 9;
    UINT64 address;
    if (r.info.gpio) {
        status = bind_amd_trackpad(&r);
        if (ACPI_FAILURE(status)) return status;
    } else {
        status = read_integer(r.controller, "_ADR", NULL, &address);
        if (ACPI_FAILURE(status)) return status;
        /* The Intel LPSS controller is directly on segment 0, bus 0. */
        if (address >> 16 != 0x15 || (address & 0xffff) != 0) return AE_SUPPORT;
        r.info.controller = (UINT32)((address >> 16) << 11);
    }

    static UINT8 guid[16] = {
        0xf7, 0xf6, 0xdf, 0x3c, 0x67, 0x42, 0x55, 0x45,
        0xad, 0x05, 0xb3, 0x0a, 0x3d, 0x89, 0x38, 0xde,
    };
    ACPI_OBJECT arguments[4] = {
        {.Buffer = {ACPI_TYPE_BUFFER, sizeof guid, guid}},
        {.Integer = {ACPI_TYPE_INTEGER, 1}},
        {.Integer = {ACPI_TYPE_INTEGER, 1}},
        {.Package = {ACPI_TYPE_PACKAGE, 0, NULL}},
    };
    ACPI_OBJECT_LIST args = {4, arguments};
    out->stage = 10;
    status = read_integer(device, "_DSM", &args, &address);
    if (ACPI_FAILURE(status)) return status;
    if (!address || address > 0xffff) return AE_BAD_DATA;
    r.info.descriptor = (UINT16)address;
    out->stage = 11;
    status = AcpiEvaluateObject(r.controller, "_PS0", NULL, NULL);
    if (ACPI_FAILURE(status) && status != AE_NOT_FOUND) return status;
    out->stage = 12;
    status = AcpiEvaluateObject(device, "_PS0", NULL, NULL);
    if (ACPI_FAILURE(status) && status != AE_NOT_FOUND) return status;
    if (!r.info.gpio) controller_pci_window(r.controller, &r.info);
    *out = r.info;
    return AE_OK;
}

static ACPI_STATUS find_trackpad(ACPI_HANDLE node, UINT32 level, void *data, void **result) {
    (void)level;
    ACPI_STATUS status = trackpad_resources(node, data);
    if (ACPI_FAILURE(status)) return status;
    *result = node;
    return AE_CTRL_TERMINATE;
}

/* AcpiGetDevices hides _HID and _STA evaluation failures while walking.
 * On a miss, report the designated ThinkPad namespace node's status without
 * bypassing ACPICA's device-presence check. */
static void diagnose_trackpad_miss(void) {
    ACPI_HANDLE node;
    ACPI_STATUS found = AcpiGetHandle(ACPI_ROOT_OBJECT, "\\_SB.PC00.I2C0.TPD0", &node);
    if (ACPI_FAILURE(found)) {
        ACPI_STATUS controller = AcpiGetHandle(ACPI_ROOT_OBJECT, "\\_SB.PC00.I2C0", &node);
        ACPI_TABLE_HEADER *table;
        ACPI_STATUS dsdt = AcpiGetTable(ACPI_SIG_DSDT, 1, &table);
        if (ACPI_SUCCESS(dsdt)) {
            gultall_aml_trackpad_parent(controller, dsdt, table->Length, table->OemRevision);
            AcpiPutTable(table);
        } else {
            gultall_aml_trackpad_parent(controller, dsdt, 0, 0);
        }
        gultall_aml_trackpad_namespace(found, AE_NOT_FOUND, FALSE, AE_NOT_FOUND, 0);
        return;
    }
    ACPI_BUFFER output = {ACPI_ALLOCATE_BUFFER, NULL};
    ACPI_STATUS hid = AcpiEvaluateObjectTyped(node, "_HID", NULL, &output, ACPI_TYPE_STRING);
    BOOLEAN match = FALSE;
    if (ACPI_SUCCESS(hid)) {
        const ACPI_OBJECT *value = output.Pointer;
        match = value->String.Length == sizeof "ELAN0685" - 1 &&
                !memcmp(value->String.Pointer, "ELAN0685", sizeof "ELAN0685" - 1);
    }
    ACPI_FREE(output.Pointer);
    UINT64 flags = 0;
    ACPI_STATUS sta = read_integer(node, "_STA", NULL, &flags);
    gultall_aml_trackpad_namespace(found, hid, match, sta, flags);
}

static ACPI_HANDLE embedded_controller;
static BOOLEAN ec_connected;
static BOOLEAN ec_reg_failed;

static ACPI_STATUS ec_space(UINT32 function, UINT64 address, UINT32 width,
                            UINT64 *value, void *handler, void *region) {
    (void)handler;
    (void)region;
    UINT32 bytes = width / 8;
    if (!bytes || width % 8 || bytes > 255 || address > 256 - bytes ||
        (function != ACPI_READ && function != ACPI_WRITE) ||
        (function == ACPI_WRITE && width != 8)) {
        if (gultall_aml_runtime())
            gultall_aml_denied(ACPI_ADR_SPACE_EC, function == ACPI_WRITE, address, width, 2);
        return AE_SUPPORT;
    }
    if (function == ACPI_WRITE)
        return gultall_aml_ec((UINT8)address, TRUE, (UINT8)*value) <= 255 ? AE_OK : AE_TIME;
    /* ACPICA passes the complete destination buffer for wide EC reads.
     * For scalar reads, initialize the entire returned integer. */
    if (bytes <= sizeof *value) *value = 0;
    UINT8 *result = (UINT8 *)value;
    for (UINT32 offset = 0; offset < bytes; ++offset) {
        UINT32 reply = gultall_aml_ec((UINT8)(address + offset), FALSE, 0);
        if (reply > 255) return AE_TIME;
        result[offset] = (UINT8)reply;
    }
    return AE_OK;
}

struct ec_ports {
    UINT16 port[2];
    UINT8 count;
};

static ACPI_STATUS ec_resource(ACPI_RESOURCE *resource, void *opaque) {
    struct ec_ports *ports = opaque;
    UINT16 port;
    if (resource->Type == ACPI_RESOURCE_TYPE_IO) {
        ACPI_RESOURCE_IO *io = &resource->Data.Io;
        if (io->AddressLength != 1 || io->Minimum != io->Maximum) return AE_SUPPORT;
        port = io->Minimum;
    } else if (resource->Type == ACPI_RESOURCE_TYPE_FIXED_IO) {
        ACPI_RESOURCE_FIXED_IO *io = &resource->Data.FixedIo;
        if (io->AddressLength != 1) return AE_SUPPORT;
        port = io->Address;
    } else {
        return AE_OK;
    }
    if (ports->count == 2) return AE_SUPPORT;
    ports->port[ports->count++] = port;
    return AE_OK;
}

static ACPI_STATUS unique_device(ACPI_HANDLE, UINT32, void *, void **);

static BOOLEAN setup_ec(const char *path) {
    ACPI_HANDLE node = NULL;
    BOOLEAN from_ecdt = path &&
        ACPI_SUCCESS(AcpiGetHandle(ACPI_ROOT_OBJECT, (ACPI_STRING)path, &node)) &&
        matches_hid(node, "PNP0C09", sizeof "PNP0C09");
    struct ec_ports ports = {0};
    UINT64 gpe = 0, global_lock = 0;
    if (!from_ecdt) {
        node = NULL;
        if (ACPI_FAILURE(AcpiGetDevices("PNP0C09", unique_device, &node, NULL)) || !node)
            return FALSE;
        if (ACPI_FAILURE(AcpiWalkResources(node, "_CRS", ec_resource, &ports)) || ports.count != 2 ||
            ACPI_FAILURE(read_integer(node, "_GPE", NULL, &gpe)) || gpe > 255)
            return FALSE;
    }
    ACPI_STATUS status = read_integer(node, "_GLK", NULL, &global_lock);
    if (status != AE_NOT_FOUND && ACPI_FAILURE(status)) return FALSE;
    status = AcpiInstallAddressSpaceHandlerNo_Reg(node, ACPI_ADR_SPACE_EC, ec_space, NULL, NULL);
    if (ACPI_FAILURE(status)) return FALSE;
    if (!gultall_aml_bind_ec(ports.port[0], ports.port[1], (UINT8)gpe, global_lock != 0)) {
        AcpiRemoveAddressSpaceHandler(node, ACPI_ADR_SPACE_EC, ec_space);
        return FALSE;
    }
    embedded_controller = node;
    return TRUE;
}

/* ADL-S GPIO has five 64 KiB PCR communities in _CRS order 0,1,3,4,5.
 * Preserve existing S5 discovery on other layouts. Enable runtime output
 * mediation only after the complete device walk and ownership checks. */
struct adls_layout {
    UINT32 first;
    UINT32 count;
    BOOLEAN valid;
};

static ACPI_STATUS map_s5_gpio(ACPI_RESOURCE *resource, void *opaque) {
    if (resource->Type != ACPI_RESOURCE_TYPE_FIXED_MEMORY32) return AE_OK;
    ACPI_RESOURCE_FIXED_MEMORY32 *memory = &resource->Data.FixedMemory32;
    if (!gultall_aml_s5_add_gpio(memory->Address, memory->AddressLength,
                              memory->WriteProtect == ACPI_READ_WRITE_MEMORY)) return AE_SUPPORT;
    struct adls_layout *layout = opaque;
    static const UINT8 community[] = {0, 1, 3, 4, 5};
    if (!layout->count) layout->first = memory->Address;
    if (layout->count >= sizeof community || memory->AddressLength != 0x10000 ||
        (memory->Address & 0xffff) ||
        (UINT64)memory->Address + (community[layout->count] << 16) != layout->first)
        layout->valid = FALSE;
    ++layout->count;
    return AE_OK;
}

static ACPI_STATUS walk_gpio_device(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    (void)level;
    (void)opaque;
    (void)result;
    struct adls_layout layout = {.valid = TRUE};
    if (ACPI_SUCCESS(AcpiWalkResources(node, "_CRS", map_s5_gpio, &layout)) &&
        layout.valid && layout.count == 5 &&
        (matches_hid(node, "INTC1085", sizeof "INTC1085") ||
         matches_hid(node, "INTC1056", sizeof "INTC1056")))
        gultall_aml_adls_community5(layout.first - 0x50000);
    return AE_OK;
}

static ACPI_STATUS walk_amd_gpio_device(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    (void)level;
    (void)opaque;
    (void)result;
    struct platform_resources gpio = {0};
    if (ACPI_SUCCESS(AcpiWalkResources(node, "_CRS", platform_resource, &gpio)) &&
        gpio.size && gpio.irq_found)
        (void)gultall_aml_register_amd_gpio(gpio.base, gpio.size);
    return AE_OK;
}

static void setup_gpio(void) {
    (void)AcpiGetDevices("INTC1085", walk_gpio_device, NULL, NULL);
    (void)AcpiGetDevices("INTC1056", walk_gpio_device, NULL, NULL);
    (void)AcpiGetDevices("AMDI0030", walk_amd_gpio_device, NULL, NULL);
}

struct kbd_ports {
    BOOLEAN has_60;
    BOOLEAN has_64;
};

static ACPI_STATUS check_kbd_resource(ACPI_RESOURCE *resource, void *opaque) {
    struct kbd_ports *ports = opaque;
    UINT16 port = 0;
    if (resource->Type == ACPI_RESOURCE_TYPE_IO) {
        ACPI_RESOURCE_IO *io = &resource->Data.Io;
        if (io->AddressLength == 1 && io->Minimum == io->Maximum) port = io->Minimum;
    } else if (resource->Type == ACPI_RESOURCE_TYPE_FIXED_IO) {
        ACPI_RESOURCE_FIXED_IO *io = &resource->Data.FixedIo;
        if (io->AddressLength == 1) port = io->Address;
    }
    if (port == 0x60) ports->has_60 = TRUE;
    if (port == 0x64) ports->has_64 = TRUE;
    return AE_OK;
}

static ACPI_STATUS check_kbd_device(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    (void)level;
    (void)result;
    struct kbd_ports ports = {0};
    if (ACPI_SUCCESS(AcpiWalkResources(node, "_CRS", check_kbd_resource, &ports)) &&
        ports.has_60 && ports.has_64) {
        *(BOOLEAN *)opaque = TRUE;
        return AE_CTRL_TERMINATE;
    }
    return AE_OK;
}

static void discover_i8042(void) {
    BOOLEAN found = FALSE;
    (void)AcpiGetDevices("PNP0303", check_kbd_device, &found, NULL);
    if (!found) (void)AcpiGetDevices("PNP030B", check_kbd_device, &found, NULL);
    if (found) gultall_aml_enable_i8042();
}

static void setup_debug_buffer(void) {
    ACPI_HANDLE method;
    ACPI_OBJECT_TYPE type;
    UINT64 base, limit;
    if (ACPI_SUCCESS(AcpiGetHandle(ACPI_ROOT_OBJECT, "\\MDBG", &method)) &&
        ACPI_SUCCESS(AcpiGetType(method, &type)) && type == ACPI_TYPE_METHOD &&
        read_named_integer(ACPI_ROOT_OBJECT, "\\DPTR", &base) &&
        read_named_integer(ACPI_ROOT_OBJECT, "\\EPTR", &limit))
        (void)gultall_aml_add_debug_buffer(base, limit);
}

static void read_boot_s5(UINT8 *a, UINT8 *b, UINT8 *s5_aml) {
    ACPI_HANDLE handle;
    ACPI_STATUS pts = AcpiGetHandle(ACPI_ROOT_OBJECT, "\\_PTS", &handle);
    if (pts != AE_NOT_FOUND && ACPI_FAILURE(pts)) return;
    UINT8 type_a, type_b;
    if (ACPI_FAILURE(AcpiGetSleepTypeData(ACPI_STATE_S5, &type_a, &type_b)) ||
        type_a > 7 || type_b > 7) return;
    *s5_aml = ACPI_SUCCESS(pts);
    *a = type_a;
    *b = type_b;
}

static void connect_ec(void) {
    if (!embedded_controller || ec_connected || ec_reg_failed) return;
    ACPI_STATUS status = AcpiExecuteRegMethods(embedded_controller, ACPI_ADR_SPACE_EC);
    if (ACPI_SUCCESS(status)) ec_connected = TRUE;
    else if (status != AE_TIME) ec_reg_failed = TRUE;
}

UINT32 gultall_aml_prepare_s5(void) {
    connect_ec();
    ACPI_OBJECT argument = {.Integer = {ACPI_TYPE_INTEGER, ACPI_STATE_S5}};
    ACPI_OBJECT_LIST args = {1, &argument};
    ACPI_STATUS status = AcpiEvaluateObject(ACPI_ROOT_OBJECT, "\\_PTS", &args, NULL);
    AcpiOsWaitEventsComplete();
    return status;
}

struct power_sample {
    UINT32 remaining, full, state, ac;
    UINT32 battery_info, battery_status;
    UINT32 unit;
    UINT32 present, rate, voltage;
};

static ACPI_STATUS unique_device(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    (void)level;
    (void)result;
    ACPI_HANDLE *found = opaque;
    if (*found) return AE_ALREADY_EXISTS;
    *found = node;
    return AE_OK;
}

static ACPI_STATUS present_battery(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    UINT64 flags;
    ACPI_STATUS status = read_integer(node, "_STA", NULL, &flags);
    if (ACPI_FAILURE(status)) return status;
    if (!(flags & 0x10)) return AE_OK;
    return unique_device(node, level, opaque, result);
}

static ACPI_HANDLE power_button, power_adapter;
static BOOLEAN power_adapter_notified, power_adapter_discovered;

static void power_adapter_notify(ACPI_HANDLE device, UINT32 value, void *opaque) {
    (void)opaque;
    if (device == power_adapter && value == 0x80)
        power_adapter_notified = TRUE;
}

static ACPI_STATUS discover_power_adapter(void) {
    if (power_adapter_discovered) return AE_OK;
    ACPI_HANDLE node = NULL;
    ACPI_STATUS status = AcpiGetDevices("ACPI0003", unique_device, &node, NULL);
    if (status == AE_ALREADY_EXISTS) node = NULL;
    else if (ACPI_FAILURE(status)) return status;
    if (node) {
        status = AcpiInstallNotifyHandler(node, ACPI_DEVICE_NOTIFY, power_adapter_notify, NULL);
        if (ACPI_FAILURE(status)) return status;
    }
    power_adapter = node;
    power_adapter_discovered = TRUE;
    return AE_OK;
}
static BOOLEAN button_pressed, button_subscribed;

static void power_button_notify(ACPI_HANDLE device, UINT32 value, void *opaque) {
    (void)opaque;
    if (device == power_button && value == 0x80) button_pressed = TRUE;
}

UINT32 gultall_aml_enable_notifications(void) {
    connect_ec();
    ACPI_STATUS adapter_status = discover_power_adapter();
    ACPI_STATUS status = AcpiGetDevices("PNP0C0C", unique_device, &power_button, NULL);
    if (ACPI_FAILURE(status)) {
        power_button = NULL;
        return status;
    }
    if (power_button) {
        status = AcpiInstallNotifyHandler(power_button, ACPI_DEVICE_NOTIFY, power_button_notify, NULL);
        if (ACPI_FAILURE(status)) return status;
        button_subscribed = TRUE;
    }
    return adapter_status;
}

/* Only observe the exclusive input described by this controller's own
 * _AEI. Other GPIO resources do not authorize polling another pin. */
struct event_input {
    ACPI_HANDLE controller;
    UINT16 debounce;
    BOOLEAN found;
};

static ACPI_STATUS event_input_resource(ACPI_RESOURCE *resource, void *opaque) {
    if (resource->Type != ACPI_RESOURCE_TYPE_GPIO) return AE_OK;
    struct event_input *input = opaque;
    ACPI_RESOURCE_GPIO *gpio = &resource->Data.Gpio;
    if (!gpio->PinTable || !gpio->PinTableLength) return AE_BAD_DATA;
    for (UINT16 i = 0; i < gpio->PinTableLength; ++i) {
        if (gpio->PinTable[i] != 0) continue;
        ACPI_RESOURCE_SOURCE *source = &gpio->ResourceSource;
        ACPI_HANDLE owner;
        if (input->found || gpio->PinTableLength != 1 ||
            gpio->ConnectionType != ACPI_RESOURCE_GPIO_TYPE_INT ||
            gpio->ProducerConsumer != ACPI_CONSUMER || gpio->Shareable != ACPI_EXCLUSIVE ||
            gpio->Triggering != ACPI_EDGE_SENSITIVE || gpio->Polarity != ACPI_ACTIVE_HIGH ||
            gpio->WakeCapable != ACPI_WAKE_CAPABLE || gpio->PinConfig != ACPI_PIN_CONFIG_DEFAULT ||
            !gpio->DebounceTimeout || gpio->VendorLength || source->Index ||
            !source->StringPtr || !source->StringLength || source->StringPtr[source->StringLength - 1] ||
            ACPI_FAILURE(AcpiGetHandle(input->controller, source->StringPtr, &owner)) ||
            owner != input->controller) return AE_BAD_DATA;
        input->found = TRUE;
        input->debounce = gpio->DebounceTimeout;
    }
    return AE_OK;
}

static ACPI_HANDLE event_controller;

UINT32 gultall_aml_event_input(UINT32 *base, UINT32 *size, UINT16 *debounce) {
    if (!button_subscribed) return AE_OK;
    struct event_input input = {0};
    ACPI_STATUS status = AcpiGetDevices("AMDI0030", unique_device, &input.controller, NULL);
    if (ACPI_FAILURE(status) || !input.controller) return status;
    ACPI_HANDLE handler;
    ACPI_OBJECT_TYPE type;
    if (AcpiGetHandle(input.controller, "_E00", &handler) != AE_NOT_FOUND ||
        ACPI_FAILURE(AcpiGetHandle(input.controller, "_EVT", &handler)) ||
        ACPI_FAILURE(AcpiGetType(handler, &type)) || type != ACPI_TYPE_METHOD)
        return AE_SUPPORT;
    struct platform_resources gpio = {0};
    status = AcpiWalkResources(input.controller, "_CRS", platform_resource, &gpio);
    if (ACPI_FAILURE(status) || !gpio.size || !gpio.irq_found) return AE_BAD_DATA;
    connect_ec();
    status = AcpiWalkResources(input.controller, "_AEI", event_input_resource, &input);
    if (ACPI_FAILURE(status) || !input.found) return status;
    event_controller = input.controller;
    *base = gpio.base;
    *size = gpio.size;
    *debounce = input.debounce;
    return AE_OK;
}

UINT32 gultall_aml_event_dispatch(UINT8 *pressed) {
    if (!event_controller) return AE_NOT_EXIST;
    ACPI_OBJECT arg = {.Integer = {ACPI_TYPE_INTEGER, 0}};
    ACPI_OBJECT_LIST args = {1, &arg};
    button_pressed = FALSE;
    ACPI_STATUS status = AcpiEvaluateObject(event_controller, "_EVT", &args, NULL);
    AcpiOsWaitEventsComplete();
    *pressed = button_pressed;
    return status;
}

static ACPI_HANDLE lid_device, video_bus;
static BOOLEAN brightness_query, brightness_notified;
extern void gultall_panel_lid(UINT8 open);
extern void gultall_aml_lid_observed(UINT8 open);
extern void gultall_panel_brightness(UINT8 brighter);

static void sample_lid(void) {
    static UINT8 previous = 0xff;
    UINT64 open;
    if (!lid_device || ACPI_FAILURE(read_integer(lid_device, "_LID", NULL, &open))) return;
    open = open != 0;
    if (previous != open) {
        previous = (UINT8)open;
        gultall_aml_lid_observed(previous);
    }
    gultall_panel_lid((UINT8)open);
}

/* A video bus defines both display enumeration and firmware policy. Restrict
 * _DOS to a single discoverable bus on the supported active panel platform. */
static ACPI_STATUS find_video_bus(ACPI_HANDLE node, UINT32 level, void *opaque, void **result) {
    ACPI_HANDLE method;
    if (ACPI_FAILURE(AcpiGetHandle(node, "_DOD", &method)) ||
        ACPI_FAILURE(AcpiGetHandle(node, "_DOS", &method))) return AE_OK;
    return unique_device(node, level, opaque, result);
}

static void report_brightness(UINT32 value) {
    if (brightness_query && brightness_notified) return;
    brightness_notified = TRUE;
    gultall_panel_brightness(value == 0x86);
}

static void panel_notify(ACPI_HANDLE node, UINT32 value, void *opaque) {
    (void)opaque;
    if (node == lid_device && value == 0x80) {
        sample_lid();
        return;
    }
    if (value != 0x86 && value != 0x87) return;
    ACPI_HANDLE method, parent;
    if (video_bus) {
        if (node == video_bus ||
            (ACPI_SUCCESS(AcpiGetParent(node, &parent)) && parent == video_bus))
            report_brightness(value);
    } else if (ACPI_SUCCESS(AcpiGetHandle(node, "_BCL", &method)) ||
               ACPI_SUCCESS(AcpiGetHandle(node, "_DOD", &method)) ||
               (ACPI_SUCCESS(AcpiGetParent(node, &parent)) &&
                ACPI_SUCCESS(AcpiGetHandle(parent, "_DOD", &method)))) {
        report_brightness(value);
    }
}

UINT32 gultall_aml_enable_panel(UINT8 native_panel) {
    connect_ec();
    ACPI_STATUS status = AcpiGetDevices("PNP0C0D", unique_device, &lid_device, NULL);
    if (ACPI_FAILURE(status)) {
        lid_device = NULL;
        return status;
    }
    if (!lid_device) return native_panel ? AE_NOT_FOUND : AE_OK;
    sample_lid();
    if (!native_panel) return AE_OK;
    status = AcpiInstallNotifyHandler(ACPI_ROOT_OBJECT, ACPI_DEVICE_NOTIFY, panel_notify, NULL);
    if (ACPI_FAILURE(status)) return status;
    status = AcpiWalkNamespace(ACPI_TYPE_DEVICE, ACPI_ROOT_OBJECT, ACPI_UINT32_MAX,
                               find_video_bus, NULL, &video_bus, NULL);
    if (ACPI_FAILURE(status)) {
        video_bus = NULL;
        return status == AE_ALREADY_EXISTS ? AE_OK : status;
    }
    if (!video_bus) return AE_OK;
    ACPI_OBJECT policy = {.Integer = {ACPI_TYPE_INTEGER, 4}};
    ACPI_OBJECT_LIST args = {1, &policy};
    status = AcpiEvaluateObject(video_bus, "_DOS", &args, NULL);
    AcpiOsWaitEventsComplete();
    return status;
}

/* The Intel DSDT declares VCQL as a one-bit field in MNVS. ACPICA
 * exposes that namespace node as LOCAL_REGION_FIELD and evaluates it
 * through the installed operation-region handler to an Integer. Never
 * invoke a method just to observe the result of a completed EC query. */
static void report_lap_mode(void) {
    static BOOLEAN unavailable_reported;
    ACPI_HANDLE node;
    ACPI_OBJECT_TYPE type;
    UINT64 state;
    if (ACPI_SUCCESS(AcpiGetHandle(ACPI_ROOT_OBJECT, "\\VCQL", &node)) &&
        ACPI_SUCCESS(AcpiGetType(node, &type)) &&
        (type == ACPI_TYPE_INTEGER || type == ACPI_TYPE_LOCAL_REGION_FIELD) &&
        ACPI_SUCCESS(read_integer(ACPI_ROOT_OBJECT, "\\VCQL", NULL, &state)) && state <= 1) {
        gultall_aml_lap_mode((UINT8)state);
    } else if (!unavailable_reported) {
        unavailable_reported = TRUE;
        gultall_aml_lap_mode(ACPI_UINT8_MAX);
    }
}

UINT32 gultall_aml_ec_event(UINT8 query, UINT8 panel_queries, UINT8 *pressed) {
    static const char digits[] = "0123456789ABCDEF";
    char name[] = {'_', 'Q', digits[query >> 4], digits[query & 15], 0};
    *pressed = FALSE;
    if (!embedded_controller) return AE_NOT_EXIST;
    connect_ec();
    button_pressed = FALSE;
    brightness_query = panel_queries && (query == 0x14 || query == 0x15);
    brightness_notified = FALSE;
    power_adapter_notified = FALSE;
    amd_psr_selected = 0;
    ACPI_STATUS status = AcpiEvaluateObject(embedded_controller, name, NULL, NULL);
    if (ACPI_SUCCESS(status) && query == 0x3c)
        report_lap_mode();
    AcpiOsWaitEventsComplete();
    if (ACPI_SUCCESS(status) && power_adapter_notified)
        gultall_aml_ac_notified(query);
    /* TP-N3T routes these queries through firmware display state. A valid
     * DG2 backend can still handle the key if the firmware sends no Notify. */
    if (ACPI_SUCCESS(status) && brightness_query && !brightness_notified)
        report_brightness(query == 0x14 ? 0x86 : 0x87);
    brightness_query = FALSE;
    *pressed = button_pressed;
    /* A query without an optional handler is harmless. A missing name
     * inside an existing handler is an evaluation failure. */
    if (status == AE_NOT_FOUND) {
        ACPI_HANDLE handler;
        if (AcpiGetHandle(embedded_controller, name, &handler) == AE_NOT_FOUND)
            return AE_OK;
    }
    return status;
}

/* The Rust worker owns the FADT GPE blocks and passes only eligible
 * sources back for dispatch. An ambiguous edge/level pair is not armed. */
static void gpe_name(char name[5], UINT8 number, char trigger) {
    static const char digits[] = "0123456789ABCDEF";
    name[0] = '_';
    name[1] = trigger;
    name[2] = digits[number >> 4];
    name[3] = digits[number & 15];
    name[4] = 0;
}

static ACPI_HANDLE gpe_scope;

void gultall_aml_discover_gpes(UINT8 *modes) {
    if (ACPI_FAILURE(AcpiGetHandle(ACPI_ROOT_OBJECT, "\\_GPE", &gpe_scope))) return;
    for (UINT16 number = 0; number < 256; ++number) {
        for (UINT8 mode = 1; mode <= 2; ++mode) {
            ACPI_HANDLE method;
            ACPI_OBJECT_TYPE type;
            char name[5];
            gpe_name(name, (UINT8)number, mode == 1 ? 'E' : 'L');
            if (ACPI_SUCCESS(AcpiGetHandle(gpe_scope, name, &method)) &&
                ACPI_SUCCESS(AcpiGetType(method, &type)) && type == ACPI_TYPE_METHOD) {
                modes[number] = modes[number] ? 0 : mode;
            }
        }
    }
}

UINT32 gultall_aml_gpe_event(UINT8 number, UINT8 *pressed) {
    char name[5];
    gpe_name(name, number, 'E');
    button_pressed = FALSE;
    ACPI_HANDLE method;
    if (AcpiGetHandle(gpe_scope, name, &method) == AE_NOT_FOUND) name[1] = 'L';
    ACPI_STATUS status = AcpiEvaluateObject(gpe_scope, name, NULL, NULL);
    AcpiOsWaitEventsComplete();
    *pressed = button_pressed;
    return status;
}

/* Invalid fields stay unknown without discarding other valid observations. */
static ACPI_STATUS battery_package(ACPI_HANDLE node, char *method, UINT32 count,
                                   const UINT32 *indices, UINT32 **fields, UINT32 field_count) {
    ACPI_BUFFER buffer = {ACPI_ALLOCATE_BUFFER, NULL};
    ACPI_STATUS status = AcpiEvaluateObjectTyped(node, method, NULL, &buffer, ACPI_TYPE_PACKAGE);
    if (ACPI_SUCCESS(status)) {
        ACPI_OBJECT *package = buffer.Pointer;
        status = AE_BAD_DATA;
        if (package->Package.Count >= count) {
            ACPI_OBJECT *values = package->Package.Elements;
            status = AE_OK;
            for (UINT32 i = 0; i < field_count; ++i) {
                ACPI_OBJECT *value = &values[indices[i]];
                if (value->Type == ACPI_TYPE_INTEGER && value->Integer.Value <= ACPI_UINT32_MAX)
                    *fields[i] = (UINT32)value->Integer.Value;
                else
                    status = AE_BAD_DATA;
            }
        }
    }
    if (buffer.Pointer) AcpiOsFree(buffer.Pointer);
    return status;
}

static ACPI_STATUS battery_capacity(ACPI_HANDLE node, char *method, UINT32 count,
                                   UINT32 unit_index, UINT32 full_index, struct power_sample *sample) {
    UINT32 unit = ACPI_UINT32_MAX, capacity = ACPI_UINT32_MAX;
    const UINT32 indices[] = {unit_index, full_index};
    UINT32 *fields[] = {&unit, &capacity};
    ACPI_STATUS status = battery_package(node, method, count, indices, fields, 2);
    if (ACPI_FAILURE(status)) return status;
    if (unit > 1 || capacity == 0 || capacity == ACPI_UINT32_MAX) return AE_BAD_DATA;
    sample->unit = unit;
    sample->full = capacity;
    return AE_OK;
}

UINT32 gultall_aml_sample_ac(struct power_sample *sample) {
    connect_ec();
    sample_lid();
    ACPI_STATUS status = discover_power_adapter();
    if (ACPI_FAILURE(status)) return status;
    ACPI_HANDLE adapter = power_adapter;
    if (adapter) {
        UINT64 connected;
        amd_psr_selected = 0;
        BOOLEAN lock_scope = gultall_aml_psr_lock_fixture() ||
            gultall_aml_amd_psr_smu_base() != 0;
        status = lock_scope ? gultall_aml_psr_lock_begin() : AE_OK;
        if (ACPI_SUCCESS(status)) {
            status = read_integer(adapter, "_PSR", NULL, &connected);
            if (lock_scope) {
                ACPI_STATUS cleanup = gultall_aml_psr_lock_end();
                if (ACPI_FAILURE(cleanup)) status = cleanup;
            }
        }
        if (ACPI_SUCCESS(status)) {
            if (connected <= 1) sample->ac = (UINT32)connected;
            else status = AE_BAD_DATA;
        }
    }
    AcpiOsWaitEventsComplete();
    return status;
}

UINT32 gultall_aml_sample_battery(struct power_sample *sample) {
    connect_ec();
    ACPI_HANDLE battery = NULL;
    ACPI_STATUS status = AcpiGetDevices("PNP0C0A", present_battery, &battery, NULL);
    if (ACPI_SUCCESS(status)) sample->present = battery != NULL;
    sample->battery_info = ACPI_FAILURE(status) ? status : AE_NOT_EXIST;
    sample->battery_status = sample->battery_info;
    if (ACPI_SUCCESS(status) && battery) {
        /* Some firmware uses the unit established by _BIX/_BIF to compute
         * _BST. Establish it before sampling rate and remaining capacity. */
        status = battery_capacity(battery, "_BIX", 20, 1, 3, sample);
        if (ACPI_FAILURE(status) && !gultall_aml_expired()) {
            ACPI_STATUS legacy = battery_capacity(battery, "_BIF", 13, 0, 2, sample);
            if (legacy != AE_NOT_FOUND || status == AE_NOT_FOUND) status = legacy;
        }
        sample->battery_info = status;
        if (gultall_aml_expired()) {
            sample->battery_status = AE_TIME;
        } else {
            const UINT32 indices[] = {0, 1, 2, 3};
            UINT32 *fields[] = {&sample->state, &sample->rate, &sample->remaining, &sample->voltage};
            sample->battery_status = battery_package(battery, "_BST", 4, indices, fields, 4);
            if (ACPI_SUCCESS(sample->battery_status) && sample->remaining == ACPI_UINT32_MAX)
                sample->battery_status = AE_BAD_DATA;
        }
    }
    AcpiOsWaitEventsComplete();
    return AE_OK;
}

static ACPI_STATUS initialize_aml_objects(struct trackpad *out) {
    if (out) out->stage = 5;
    ACPI_STATUS status = AcpiEnableSubsystem(ACPI_NO_FACS_INIT | ACPI_NO_ACPI_ENABLE |
                                             ACPI_NO_EVENT_INIT | ACPI_NO_HANDLER_INIT);
    if (ACPI_FAILURE(status)) return status;
    if (out) out->stage = 6;
    return AcpiInitializeObjects(ACPI_FULL_INITIALIZATION);
}

static ACPI_STATUS discover_trackpad(struct trackpad *out) {
    void *node = NULL;
    out->stage = 7;
    ACPI_STATUS status = AcpiGetDevices("ELAN0685", find_trackpad, out, &node);
    if (ACPI_SUCCESS(status) && !node) status = AcpiGetDevices("ELAN0688", find_trackpad, out, &node);
    if (ACPI_SUCCESS(status) && !node) {
        diagnose_trackpad_miss();
        status = AE_NOT_FOUND;
    }
    return status;
}

/* Keep the namespace for power, events and other runtime clients, even
 * when optional trackpad and embedded-controller discovery find no device. */
UINT32 gultall_aml_boot(struct trackpad *out, UINT8 *a, UINT8 *b, UINT8 *retain, UINT8 *s5_aml,
                         UINT8 *ec_bound, const char *ec_path) {
    *s5_aml = FALSE;
    *ec_bound = FALSE;
    *retain = FALSE;
    if (out) out->stage = 1;
    ACPI_STATUS status = AcpiInitializeSubsystem();
    if (ACPI_FAILURE(status)) goto done;
    /* Match Linux ACPICA slack compatibility for implicit returns across all
     * firmware rather than gating it on one captured table. */
    AcpiGbl_EnableInterpreterSlack = TRUE;
    if (out) out->stage = 2;
    status = AcpiInitializeTables(NULL, 0, TRUE);
    if (ACPI_FAILURE(status)) goto done;
    if (out) out->stage = 3;
    status = AcpiInstallAddressSpaceHandlerNo_Reg(
        ACPI_ROOT_OBJECT, ACPI_ADR_SPACE_SYSTEM_MEMORY, memory_space, NULL, NULL);
    if (ACPI_FAILURE(status)) goto done;
    if (out) out->stage = 4;
    status = AcpiLoadTables();
    if (ACPI_FAILURE(status)) goto done;
    status = initialize_aml_objects(out);
    if (ACPI_FAILURE(status)) goto done;
    discover_i8042();
    setup_gpio();
    setup_debug_buffer();
    *ec_bound = setup_ec(ec_path);
    if (a) read_boot_s5(a, b, s5_aml);
    *retain = TRUE;
    return out ? discover_trackpad(out) : AE_OK;
done:
    AcpiTerminate();
    return status;
}
