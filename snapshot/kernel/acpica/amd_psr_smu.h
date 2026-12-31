/* Hardware-discovered AMD MP1 BIOS-to-SMU mailbox over root-complex SMN
 * (ECAM 00:00.0 offset 0xb8/0xbc). ACPICA holds the physical FACS Global Lock
 * around each AML BankField access, while the firmware method owns the mailbox
 * packet. Mediates the 8 MP1 BIOS-to-SMU registers without table fingerprints
 * or command allowlists while preserving pending-command protection. */
#define AMD_SMU_SELECT_OFF 0xb8ULL
#define AMD_SMU_DATA_OFF   0xbcULL
#define AMD_PSR_CMD        0x03b10928u
#define AMD_PSR_REPLY      0x03b10978u
#define AMD_PSR_ARG0       0x03b10998u
#define AMD_PSR_ARG5       0x03b109acu

static UINT32 amd_psr_selected;
/* Retain the outstanding-command bit across AML evaluations. A timed-out AML
 * evaluation cannot safely clear the reply or replace an in-flight command. */
static BOOLEAN amd_psr_smu_pending;

static BOOLEAN amd_psr_smu_valid_index(UINT32 index) {
    return index == AMD_PSR_CMD || index == AMD_PSR_REPLY ||
        (index >= AMD_PSR_ARG0 && index <= AMD_PSR_ARG5 && (index & 3u) == 0);
}

static BOOLEAN amd_psr_smu_address(UINT64 address) {
    if (!gultall_aml_runtime()) return FALSE;
    UINT64 base = gultall_aml_amd_psr_smu_base();
    return base != 0 && address >= base + AMD_SMU_SELECT_OFF &&
        address < base + AMD_SMU_DATA_OFF + 4;
}

static BOOLEAN amd_psr_smu_completed(UINT32 reply) {
    /* A busy reply (0xfc) or PCI error response (all ones) does not
     * establish that the mailbox can accept another packet. */
    return reply == 1 || (reply >= 0xfd && reply <= 0xff);
}

static ACPI_STATUS amd_psr_smu_access(UINT64 address, UINT32 width, BOOLEAN write, UINT64 *value) {
    UINT64 base = gultall_aml_amd_psr_smu_base();
    if (!base || width != 32 || !gultall_aml_facs_held()) goto denied;
    UINT64 select_addr = base + AMD_SMU_SELECT_OFF;
    UINT64 data_addr = base + AMD_SMU_DATA_OFF;
    if (address != select_addr && address != data_addr) goto denied;

    if (address == select_addr) {
        if (!write || !amd_psr_smu_valid_index((UINT32)*value)) goto denied;
        /* Defer the hardware selector write until the data access passes.
         * Both physical accesses then occur atomically inside the FACS hold. */
        amd_psr_selected = (UINT32)*value;
        return AE_OK;
    }

    UINT32 index = amd_psr_selected;
    amd_psr_selected = 0;
    if (!index || !amd_psr_smu_valid_index(index)) goto denied;

    UINT32 data = write ? (UINT32)*value : 0;
    if (write) {
        if (index == AMD_PSR_REPLY && data != 0) goto denied;
        if (index == AMD_PSR_CMD && data == 0) goto denied;
        if (amd_psr_smu_pending) {
            if (index == AMD_PSR_CMD) goto denied;
            UINT32 previous = 0;
            if (!gultall_aml_amd_psr_smu_transfer(AMD_PSR_REPLY, FALSE, &previous) ||
                !amd_psr_smu_completed(previous))
                goto denied;
            amd_psr_smu_pending = FALSE;
        }
    }

    if (!gultall_aml_amd_psr_smu_transfer(index, write, &data)) goto denied;
    if (!write) *value = data;

    if (index == AMD_PSR_CMD && write) {
        amd_psr_smu_pending = TRUE;
    } else if (index == AMD_PSR_REPLY && !write) {
        if (data == ACPI_UINT32_MAX) goto denied;
        if (data != 0 && amd_psr_smu_completed(data)) amd_psr_smu_pending = FALSE;
    }
    return AE_OK;

denied:
    amd_psr_selected = 0;
    gultall_aml_denied(ACPI_ADR_SPACE_SYSTEM_MEMORY, write, address, width, 2);
    return AE_SUPPORT;
}
