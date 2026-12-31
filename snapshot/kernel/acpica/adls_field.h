/* Included in the pinned ACPICA exfldio.c before field extraction/insertion.
 * ACPICA normally decomposes AnyAcc into bytes. A PADCFG0 word must reach
 * the owner as one request before even its low byte may be committed. */
extern UINT8 gultall_aml_runtime (void);
extern UINT8 gultall_aml_s5_active (void);
extern UINT8 gultall_aml_adls_pad (UINT64 Address);
extern void gultall_aml_denied (UINT8, UINT8, UINT64, UINT32, UINT8);

static ACPI_STATUS
GultallPadField (ACPI_OPERAND_OBJECT **Field, ACPI_OPERAND_OBJECT *Local,
                   UINT8 Write)
{
    ACPI_OPERAND_OBJECT *Obj = *Field;
    ACPI_OPERAND_OBJECT *Region;
    ACPI_STATUS Status;
    UINT64 Address;
    UINT8 Flags;

    if ((Obj->Common.Type != ACPI_TYPE_LOCAL_REGION_FIELD &&
         Obj->Common.Type != ACPI_TYPE_LOCAL_BANK_FIELD) ||
        (Obj->CommonField.StartFieldBitOffset < 8 &&
         Obj->CommonField.BitLength <= 8U - Obj->CommonField.StartFieldBitOffset) ||
        !gultall_aml_runtime () || gultall_aml_s5_active ())
        return AE_OK;

    Region = Obj->CommonField.RegionObj;
    if (Region->Region.SpaceId != ACPI_ADR_SPACE_SYSTEM_MEMORY)
        return AE_OK;

    /* Resolve deferred OperationRegion addresses before choosing a width.
     * Normal datum dispatch rechecks the region with the selected width. */
    Status = AcpiExSetupRegion (Obj, 0);
    if (ACPI_FAILURE (Status))
        return Status;

    Address = Region->Region.Address + Obj->CommonField.BaseByteOffset;
    if (!gultall_aml_adls_pad (Address))
        return AE_OK;

    Flags = Obj->CommonField.FieldFlags;
    if (Obj->Common.Type == ACPI_TYPE_LOCAL_REGION_FIELD &&
        Obj->CommonField.BitLength == 32 &&
        Obj->CommonField.StartFieldBitOffset == 0 &&
        (Flags & AML_FIELD_ACCESS_TYPE_MASK) == AML_FIELD_ACCESS_ANY &&
        (Flags & AML_FIELD_UPDATE_RULE_MASK) == AML_FIELD_UPDATE_PRESERVE &&
        Region->Region.Length >= 4 &&
        Obj->CommonField.BaseByteOffset <= Region->Region.Length - 4)
    {
        /* The local copy borrows all references for this call. Never change
         * the namespace object or cache a choice across region evaluations. */
        *Local = *Obj;
        Local->CommonField.AccessByteWidth = 4;
        *Field = Local;
        return AE_OK;
    }
    if (Write)
    {
        gultall_aml_denied (ACPI_ADR_SPACE_SYSTEM_MEMORY, TRUE, Address,
            Obj->CommonField.BitLength, 1);
        return AE_SUPPORT;
    }
    return AE_OK;
}
