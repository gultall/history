#include <assert.h>
#include <stdio.h>

#include "acpi.h"
/* Run the kernel OSL with the host C library. */
#define _ACCLIB_H
#include "../kernel/acpica/osl.c"

#define TEST_SMU_BASE 0xe0000000ULL
#define TEST_SMU_SELECT (TEST_SMU_BASE + AMD_SMU_SELECT_OFF)
#define TEST_SMU_DATA   (TEST_SMU_BASE + AMD_SMU_DATA_OFF)

static char ec_namespace;
static char adapter_namespace;
static char vcql_node;
static ACPI_OBJECT_TYPE vcql_type = ACPI_TYPE_INTEGER;
static UINT64 vcql_value = 1;
static unsigned vcql_reads;
static char video_node;
enum scenario { NORMAL, DENIED, TIMEOUT, NO_LOCK, PCI_ERROR, BUSY, REJECTED, MULTI_PACKET };
static enum scenario scenario;
static BOOLEAN facs_held;
static BOOLEAN command_fired;
static BOOLEAN connected = TRUE;
static UINT64 smu_base = TEST_SMU_BASE;
BOOLEAN AcpiGbl_EnableInterpreterSlack = TRUE;
static unsigned hardware_writes;
static unsigned mailbox_reads;
static unsigned mailbox_writes;
static unsigned denials;
static UINT8 last_denied_space;
static UINT8 last_denied_write;
static UINT8 last_denied_reason;
static ACPI_STATUS ec_reg_status = AE_OK;
static unsigned ec_reg_calls;
static unsigned pts_calls;
static ACPI_STATUS ec_query_status = AE_OK;
static BOOLEAN ec_query_emit_brightness_notify;
static unsigned brightness_steps;
static UINT8 last_brightness_dir;
static unsigned lap_mode_reports;
static UINT8 last_lap_mode;

UINT8 gultall_aml_runtime(void) { return TRUE; }
UINT8 gultall_aml_s5_active(void) { return FALSE; }
UINT8 gultall_aml_facs_held(void) { return facs_held; }
UINT8 gultall_aml_psr_lock_fixture(void) { return FALSE; }
UINT32 gultall_aml_psr_lock_begin(void) { return AE_OK; }
UINT32 gultall_aml_psr_lock_end(void) { return AE_OK; }
UINT64 gultall_aml_amd_psr_smu_base(void) { return smu_base; }
void gultall_aml_lid_observed(UINT8 open) { (void)open; }
void gultall_panel_lid(UINT8 open) { (void)open; }
void gultall_panel_brightness(UINT8 brighter) {
    ++brightness_steps;
    last_brightness_dir = brighter;
}
void gultall_aml_free(void *memory) { (void)memory; }
void gultall_aml_enable_i8042(void) {}
void gultall_aml_lap_mode(UINT8 state) {
    ++lap_mode_reports;
    last_lap_mode = state;
}
void gultall_aml_ac_notified(UINT8 query) { (void)query; }
UINT8 gultall_aml_register_amd_gpio(UINT32 base, UINT32 length) {
    (void)base;
    (void)length;
    return 1;
}
UINT8 gultall_aml_add_debug_buffer(UINT64 base, UINT64 limit) {
    (void)base;
    (void)limit;
    return 1;
}

void gultall_aml_denied(UINT8 space, UINT8 write, UINT64 address, UINT32 width, UINT8 reason) {
    (void)address;
    assert(width <= 64);
    ++denials;
    last_denied_space = space;
    last_denied_write = write;
    last_denied_reason = reason;
}

void gultall_aml_runtime_denied(UINT8 space, UINT8 write, UINT32 width, UINT8 reason) {
    gultall_aml_denied(space, write, 0, width, reason);
}

void gultall_aml_out(UINT16 port, UINT32 width, UINT32 value) {
    (void)port;
    (void)width;
    (void)value;
    ++hardware_writes;
}

UINT8 gultall_aml_timer_read(UINT16 port, UINT32 width) {
    (void)port;
    (void)width;
    return 0;
}

UINT8 gultall_aml_vendor_smi(UINT16 port, UINT32 width, UINT32 value) {
    (void)port;
    (void)width;
    (void)value;
    return 0;
}

UINT8 gultall_aml_pm1a_status_high_read(UINT16 port, UINT32 width, UINT32 *value) {
    (void)port;
    (void)width;
    (void)value;
    return 0;
}

UINT8 gultall_aml_pm1a_status_high_write(UINT16 port, UINT32 width, UINT32 value) {
    (void)port;
    (void)width;
    (void)value;
    return 0;
}

UINT8 gultall_aml_virtualbox_debug_io(UINT16 port, UINT32 width) {
    (void)port;
    (void)width;
    return 0;
}

UINT8 gultall_aml_vmware_s5_write(UINT32 bdf, UINT16 reg, UINT32 width, UINT64 value) {
    (void)bdf;
    (void)reg;
    (void)width;
    (void)value;
    return 0;
}

UINT8 gultall_aml_adls_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value) {
    (void)width;
    (void)write;
    (void)address;
    (void)value;
    return 0;
}

UINT8 gultall_aml_amd_gpio_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value) {
    (void)address;
    (void)width;
    (void)write;
    (void)value;
    return 0;
}

void *gultall_aml_region(ACPI_PHYSICAL_ADDRESS address, UINT64 len, UINT8 write, UINT64 value) {
    (void)len;
    (void)value;
    gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_MEMORY, write, address, (UINT32)(len * 8), 2);
    return NULL;
}

UINT8 gultall_aml_s5_ecam_access(UINT64 address, UINT32 width, UINT8 write, UINT64 *value) {
    (void)address;
    (void)width;
    (void)write;
    (void)value;
    return 0;
}

UINT8 gultall_aml_amd_psr_smu_transfer(UINT32 index, UINT8 write, UINT32 *value) {
    assert(facs_held);
    if (!write) {
        assert(index == AMD_PSR_REPLY);
        ++mailbox_reads;
        if (!command_fired || scenario == TIMEOUT) *value = 0;
        else if (scenario == PCI_ERROR) *value = ACPI_UINT32_MAX;
        else if (scenario == BUSY) *value = 0xfc;
        else if (scenario == REJECTED) *value = 0xff;
        else *value = 1;
        return TRUE;
    }

    ++mailbox_writes;
    if (index == AMD_PSR_CMD) {
        assert(*value != 0);
        command_fired = TRUE;
    } else if (index == AMD_PSR_REPLY) {
        assert(*value == 0);
        command_fired = FALSE;
    } else {
        assert(index >= AMD_PSR_ARG0 && index <= AMD_PSR_ARG5);
    }
    return TRUE;
}

static ACPI_STATUS write_bank(UINT32 index, UINT32 data) {
    ACPI_STATUS status = AcpiOsWriteMemory(TEST_SMU_SELECT, index, 32);
    if (ACPI_FAILURE(status)) return status;
    return AcpiOsWriteMemory(TEST_SMU_DATA, data, 32);
}

static ACPI_STATUS read_reply(UINT64 *value) {
    assert(AcpiOsWriteMemory(TEST_SMU_SELECT, AMD_PSR_REPLY, 32) == AE_OK);
    return AcpiOsReadMemory(TEST_SMU_DATA, value, 32);
}

ACPI_STATUS AcpiExecuteRegMethods(ACPI_HANDLE handle, ACPI_ADR_SPACE_TYPE space) {
    assert(handle == &ec_namespace && space == ACPI_ADR_SPACE_EC);
    ++ec_reg_calls;
    return ec_reg_status;
}

ACPI_STATUS AcpiGetHandle(ACPI_HANDLE parent, const char *pathname, ACPI_HANDLE *ret_handle) {
    if (parent == ACPI_ROOT_OBJECT && !strcmp(pathname, "\\VCQL")) {
        *ret_handle = &vcql_node;
        return AE_OK;
    }
    if (parent == &ec_namespace && !strcmp(pathname, "GPFX")) {
        *ret_handle = &ec_namespace;
        return AE_OK;
    }
    if (parent == &ec_namespace && !strcmp(pathname, "_Q3C")) {
        *ret_handle = &ec_namespace;
        return AE_OK;
    }
    if (parent == &video_node && !strcmp(pathname, "_BCL")) {
        *ret_handle = &video_node;
        return AE_OK;
    }
    return AE_NOT_FOUND;
}

ACPI_STATUS AcpiGetType(ACPI_HANDLE object, ACPI_OBJECT_TYPE *out_type) {
    if (object == &vcql_node) {
        *out_type = vcql_type;
        return AE_OK;
    }
    return AE_NOT_FOUND;
}

ACPI_STATUS AcpiGetParent(ACPI_HANDLE object, ACPI_HANDLE *out_parent) {
    (void)object;
    (void)out_parent;
    return AE_NOT_FOUND;
}

ACPI_STATUS AcpiEvaluateObject(ACPI_HANDLE object, ACPI_STRING pathname,
                               ACPI_OBJECT_LIST *external_params, ACPI_BUFFER *return_buffer) {
    (void)return_buffer;
    if (object == ACPI_ROOT_OBJECT && !strcmp(pathname, "\\_PTS")) {
        assert(external_params && external_params->Count == 1 &&
               external_params->Pointer[0].Integer.Value == ACPI_STATE_S5);
        ++pts_calls;
        return AE_OK;
    }
    if (object == &ec_namespace && pathname && pathname[0] == '_' && pathname[1] == 'Q') {
        if (ACPI_SUCCESS(ec_query_status) && ec_query_emit_brightness_notify)
            panel_notify(&video_node, !strcmp(pathname, "_Q14") ? 0x86 : 0x87, NULL);
        return ec_query_status;
    }
    return AE_NOT_FOUND;
}

ACPI_STATUS AcpiGetDevices(char *hid, ACPI_WALK_CALLBACK callback, void *context, void **result) {
    assert(!strcmp(hid, "ACPI0003"));
    return callback(&adapter_namespace, 0, context, result);
}

ACPI_STATUS AcpiInstallNotifyHandler(ACPI_HANDLE device, UINT32 type, ACPI_NOTIFY_HANDLER handler,
                                     void *context) {
    (void)device;
    (void)type;
    (void)handler;
    (void)context;
    return AE_OK;
}

ACPI_STATUS AcpiEvaluateObjectTyped(ACPI_HANDLE node, ACPI_STRING path, ACPI_OBJECT_LIST *args,
                                   ACPI_BUFFER *output, ACPI_OBJECT_TYPE type) {
    assert(!args && type == ACPI_TYPE_INTEGER && output->Length == sizeof(ACPI_OBJECT));
    ACPI_OBJECT *value = output->Pointer;
    value->Integer.Type = ACPI_TYPE_INTEGER;
    if (node == ACPI_ROOT_OBJECT && !strcmp(path, "\\VCQL")) {
        ++vcql_reads;
        value->Integer.Value = vcql_value;
        return AE_OK;
    }
    assert(node == &adapter_namespace && !strcmp(path, "_PSR"));

    /* POST debug writes on 0x80/0x81 are discarded without touching host I/O. */
    assert(AcpiOsWritePort(0x80, 0x5f535452, 32) == AE_OK);
    assert(AcpiOsWritePort(0x80, 'x', 8) == AE_OK);
    assert(AcpiOsWritePort(0x81, 0xaa, 8) == AE_OK);
    if (scenario == DENIED) return AcpiOsWritePort(0x61, 0xf5, 8);

    facs_held = scenario != NO_LOCK;
    if (!facs_held) return write_bank(AMD_PSR_REPLY, 0);

    unsigned writes = mailbox_writes;
    /* Reject invalid SMN register and nonzero reply clear. */
    assert(write_bank(0x03b10900, 0) == AE_SUPPORT);
    assert(write_bank(AMD_PSR_REPLY, 1) == AE_SUPPORT);
    assert(mailbox_writes == writes);

    ACPI_STATUS status = write_bank(AMD_PSR_REPLY, 0);
    if (ACPI_FAILURE(status)) {
        facs_held = FALSE;
        return status;
    }
    UINT64 reply;
    assert(read_reply(&reply) == AE_OK && reply == 0);
    for (UINT32 offset = 0; offset < 24; offset += 4)
        assert(write_bank(AMD_PSR_ARG0 + offset, scenario == MULTI_PACKET ? offset + 1 : 0) == AE_OK);
    assert(write_bank(AMD_PSR_CMD, 0) == AE_SUPPORT);
    UINT32 cmd = scenario == MULTI_PACKET ? 0x25 : (connected ? 0x11 : 0x12);
    assert(write_bank(AMD_PSR_CMD, cmd) == AE_OK);
    assert(mailbox_writes == writes + 8);
    status = read_reply(&reply);
    if (ACPI_FAILURE(status)) {
        facs_held = FALSE;
        return status;
    }
    if (scenario == TIMEOUT) {
        facs_held = FALSE;
        assert(reply == 0);
        return AE_TIME;
    }
    if (scenario == MULTI_PACKET) {
        /* Second SMU packet in the same AML evaluation (e.g., _Q26 DYTC -> ALIB). */
        assert(reply == 1);
        assert(write_bank(AMD_PSR_REPLY, 0) == AE_OK);
        assert(write_bank(AMD_PSR_ARG0, 0x1234) == AE_OK);
        assert(write_bank(AMD_PSR_CMD, 0x26) == AE_OK);
        assert(read_reply(&reply) == AE_OK && reply == 1);
    }
    facs_held = FALSE;
    value->Integer.Value = connected;
    return AE_OK;
}

int main(void) {
    embedded_controller = &ec_namespace;
    struct power_sample sample = {.ac = ACPI_UINT32_MAX};

    /* Normal AC transition without any table fingerprint. */
    assert(gultall_aml_sample_ac(&sample) == AE_OK && sample.ac == 1);
    assert(mailbox_reads == 2 && hardware_writes == 0);

    /* Multi-packet nonzero-arg SMU command (used by _Q26 DYTC -> ALIB(0x0C)). */
    scenario = MULTI_PACKET;
    assert(gultall_aml_sample_ac(&sample) == AE_OK && sample.ac == 1);

    /* Denied SystemIO port logs through unified denial reporter. */
    unsigned prev_denials = denials;
    scenario = DENIED;
    assert(gultall_aml_sample_ac(&sample) == AE_SUPPORT);
    assert(denials > prev_denials && last_denied_space == ACPI_ADR_SPACE_SYSTEM_IO &&
           last_denied_write == TRUE);

    /* Missing FACS lock denies SMU access. */
    scenario = NO_LOCK;
    assert(gultall_aml_sample_ac(&sample) == AE_SUPPORT);

    /* Pending-command protection across timeout, PCI error, and busy reply,
     * including direct argument, command, and reply-clear writes (R45H-05). */
    scenario = TIMEOUT;
    assert(gultall_aml_sample_ac(&sample) == AE_TIME);
    assert(amd_psr_smu_pending);
    unsigned writes = mailbox_writes;
    enum scenario blocked_states[] = {TIMEOUT, PCI_ERROR, BUSY};
    for (size_t i = 0; i < sizeof blocked_states / sizeof blocked_states[0]; ++i) {
        scenario = blocked_states[i];
        facs_held = TRUE;
        prev_denials = denials;
        assert(write_bank(AMD_PSR_ARG0, 123) == AE_SUPPORT);
        assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_SYSTEM_MEMORY &&
               last_denied_write == TRUE);
        assert(mailbox_writes == writes && amd_psr_smu_pending);

        prev_denials = denials;
        assert(write_bank(AMD_PSR_ARG5, 456) == AE_SUPPORT);
        assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_SYSTEM_MEMORY &&
               last_denied_write == TRUE);
        assert(mailbox_writes == writes && amd_psr_smu_pending);

        prev_denials = denials;
        assert(write_bank(AMD_PSR_CMD, 0x11) == AE_SUPPORT);
        assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_SYSTEM_MEMORY &&
               last_denied_write == TRUE);
        assert(mailbox_writes == writes && amd_psr_smu_pending);

        prev_denials = denials;
        assert(write_bank(AMD_PSR_REPLY, 0) == AE_SUPPORT);
        assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_SYSTEM_MEMORY &&
               last_denied_write == TRUE);
        assert(mailbox_writes == writes && amd_psr_smu_pending);
        facs_held = FALSE;

        assert(gultall_aml_sample_ac(&sample) == AE_SUPPORT);
        assert(mailbox_writes == writes && amd_psr_smu_pending);
    }

    /* Arg-first reuse after hardware completes the prior command in background. */
    scenario = NORMAL;
    facs_held = TRUE;
    assert(write_bank(AMD_PSR_ARG0, 0x77) == AE_OK);
    assert(mailbox_writes == writes + 1 && !amd_psr_smu_pending);
    facs_held = FALSE;

    /* Full _PSR packet reuse after a second timeout clears pending on completion. */
    scenario = TIMEOUT;
    assert(gultall_aml_sample_ac(&sample) == AE_TIME);
    assert(amd_psr_smu_pending);
    writes = mailbox_writes;
    scenario = NORMAL;
    assert(gultall_aml_sample_ac(&sample) == AE_OK && sample.ac == 1);
    assert(mailbox_writes == writes + 8 && !amd_psr_smu_pending);

    /* Rejected SMU status (0xff) also completes the mailbox cleanly. */
    scenario = REJECTED;
    assert(gultall_aml_sample_ac(&sample) == AE_OK);
    assert(!amd_psr_smu_pending);

    /* R45H-02: AcpiOsReadMemory null-mapping and nonzero-segment PCI write report denials. */
    UINT64 dummy = 0;
    prev_denials = denials;
    assert(AcpiOsReadMemory(0x100000, &dummy, 32) == AE_BAD_ADDRESS);
    assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_SYSTEM_MEMORY &&
           last_denied_write == FALSE);

    ACPI_PCI_ID seg1 = {.Segment = 1, .Bus = 0, .Device = 0, .Function = 0};
    prev_denials = denials;
    assert(AcpiOsWritePciConfiguration(&seg1, 0x10, 0, 32) == AE_SUPPORT);
    assert(denials == prev_denials + 1 && last_denied_space == ACPI_ADR_SPACE_PCI_CONFIG &&
           last_denied_write == TRUE && last_denied_reason == 4);

    /* R45H-01: Failed EC _REG does not block unrelated _PSR or _PTS(5). */
    ec_connected = FALSE;
    ec_reg_failed = FALSE;
    ec_reg_calls = 0;
    ec_reg_status = AE_TIME;
    scenario = NORMAL;
    assert(gultall_aml_sample_ac(&sample) == AE_OK && sample.ac == 1);
    assert(ec_reg_calls == 1 && !ec_connected && !ec_reg_failed);
    /* Transient AE_TIME remains retryable; permanent AE_SUPPORT latches ec_reg_failed. */
    ec_reg_status = AE_SUPPORT;
    unsigned prev_pts = pts_calls;
    assert(gultall_aml_prepare_s5() == AE_OK && pts_calls == prev_pts + 1);
    assert(ec_reg_calls == 2 && !ec_connected && ec_reg_failed);
    assert(gultall_aml_sample_ac(&sample) == AE_OK && sample.ac == 1);
    assert(ec_reg_calls == 2);

    /* R45H-01: TP_N3T_PANEL_QUIRK positive and negative OSL event coverage. */
    ec_reg_failed = FALSE;
    ec_reg_status = AE_OK;
    UINT8 pressed = 1;
    brightness_steps = 0;
    ec_query_status = AE_OK;
    ec_query_emit_brightness_notify = FALSE;
    assert(gultall_aml_ec_event(0x14, TRUE, &pressed) == AE_OK && !pressed);
    assert(brightness_steps == 1 && last_brightness_dir == 1);
    assert(gultall_aml_ec_event(0x15, TRUE, &pressed) == AE_OK && !pressed);
    assert(brightness_steps == 2 && last_brightness_dir == 0);
    /* Deduplicate when firmware emits Notify(0x86) during _Q14. */
    ec_query_emit_brightness_notify = TRUE;
    assert(gultall_aml_ec_event(0x14, TRUE, &pressed) == AE_OK);
    assert(brightness_steps == 3 && last_brightness_dir == 1);
    ec_query_emit_brightness_notify = FALSE;
    /* Outside scope: panel_queries=0, other EC queries, or failed _Q14 must not step. */
    assert(gultall_aml_ec_event(0x14, FALSE, &pressed) == AE_OK);
    assert(gultall_aml_ec_event(0x15, FALSE, &pressed) == AE_OK);
    assert(gultall_aml_ec_event(0x16, TRUE, &pressed) == AE_OK);
    lap_mode_reports = 0;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_OK);
    assert(lap_mode_reports == 1 && last_lap_mode == 1);
    /* P16 VCQL is a one-bit operation-region field. AcpiGetType returns
     * its namespace type, whereas evaluation returns an Integer. */
    vcql_type = ACPI_TYPE_LOCAL_REGION_FIELD;
    vcql_value = 0;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_OK);
    assert(lap_mode_reports == 2 && last_lap_mode == 0);
    vcql_value = 1;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_OK);
    assert(lap_mode_reports == 3 && last_lap_mode == 1);
    vcql_type = ACPI_TYPE_METHOD;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_OK);
    assert(vcql_reads == 3 && lap_mode_reports == 4 && last_lap_mode == ACPI_UINT8_MAX);
    vcql_type = ACPI_TYPE_INTEGER;
    vcql_value = 2;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_OK);
    assert(vcql_reads == 4 && lap_mode_reports == 4);
    /* An absent optional handler and a missing name inside _Q3C differ. */
    ec_query_status = AE_NOT_FOUND;
    assert(gultall_aml_ec_event(0x76, TRUE, &pressed) == AE_OK);
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_NOT_FOUND);
    assert(vcql_reads == 4 && lap_mode_reports == 4);
    ec_query_status = AE_SUPPORT;
    assert(gultall_aml_ec_event(0x3c, TRUE, &pressed) == AE_SUPPORT);
    assert(vcql_reads == 4 && lap_mode_reports == 4);
    assert(gultall_aml_ec_event(0x14, TRUE, &pressed) == AE_SUPPORT);
    assert(brightness_steps == 3);

    /* Only one exclusive, rising, controller-local event owns pin 0.
     * Neighbour descriptors cannot select a pin or change debounce. */
    struct event_input input = {.controller = &ec_namespace};
    ACPI_RESOURCE resource = {.Type = ACPI_RESOURCE_TYPE_GPIO};
    ACPI_RESOURCE_GPIO *gpio = &resource.Data.Gpio;
    UINT16 pins[] = {61, 0};
    gpio->PinTable = pins;
    gpio->PinTableLength = 1;
    gpio->ConnectionType = ACPI_RESOURCE_GPIO_TYPE_INT;
    gpio->ProducerConsumer = ACPI_CONSUMER;
    gpio->WakeCapable = ACPI_WAKE_CAPABLE;
    gpio->ResourceSource.StringPtr = "GPFX";
    gpio->ResourceSource.StringLength = sizeof "GPFX";
    gpio->DebounceTimeout = 327;
    assert(event_input_resource(&resource, &input) == AE_OK && !input.found);
    gpio->PinTableLength = 2;
    assert(event_input_resource(&resource, &input) == AE_BAD_DATA);
    gpio->PinTableLength = 1;
    gpio->PinTable = &pins[1];
    gpio->Triggering = ACPI_LEVEL_SENSITIVE;
    assert(event_input_resource(&resource, &input) == AE_BAD_DATA);
    gpio->Triggering = ACPI_EDGE_SENSITIVE;
    gpio->Shareable = ACPI_SHARED;
    assert(event_input_resource(&resource, &input) == AE_BAD_DATA);
    gpio->Shareable = ACPI_EXCLUSIVE;
    gpio->Polarity = ACPI_ACTIVE_LOW;
    assert(event_input_resource(&resource, &input) == AE_BAD_DATA);
    gpio->Polarity = ACPI_ACTIVE_HIGH;
    assert(event_input_resource(&resource, &input) == AE_OK);
    assert(input.found && input.debounce == 327);
    assert(event_input_resource(&resource, &input) == AE_BAD_DATA);

    assert(hardware_writes == 0);
    return 0;
}
