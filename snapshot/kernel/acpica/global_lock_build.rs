//! Scoped ACPICA host integration for the firmware Global Lock.
use std::{fs, path::Path};

fn patch(root: &Path, file: &str, edits: &[(&str, &str)]) {
    let path = root.join(file);
    let mut code = fs::read_to_string(&path).unwrap();
    for (old, new) in edits {
        assert_eq!(code.matches(old).count(), 1, "ACPICA {file} changed: {old}");
        code = code.replace(old, new);
    }
    fs::write(path, code).unwrap();
}

pub fn install(root: &Path) {
    // The reduced ACPICA build supplies no-op hardware lock hooks. The
    // executor keeps its ownership tracking and calls our serialized host
    // implementation for the hardware handshake.
    patch(
        root,
        "components/executer/exmutex.c",
        &[
            (
                "/* Local prototypes */",
                r#"extern UINT8 gultall_aml_hardware_lock_active (void);
extern UINT32 gultall_aml_hardware_lock_acquire (UINT16);
extern UINT32 gultall_aml_hardware_lock_release (void);

static ACPI_STATUS
GultallReleaseGlobalLock (void)
{
    if (gultall_aml_hardware_lock_active ())
    {
        return gultall_aml_hardware_lock_release ();
    }
    return AcpiEvReleaseGlobalLock ();
}

/* Local prototypes */"#,
            ),
            (
                "        Status = AcpiEvAcquireGlobalLock (Timeout);",
                r#"        if (gultall_aml_hardware_lock_active ())
        {
            Status = gultall_aml_hardware_lock_acquire (Timeout);
        }
        else
        {
            Status = AcpiEvAcquireGlobalLock (Timeout);
        }"#,
            ),
            (
                "        Status = AcpiEvReleaseGlobalLock ();",
                "        Status = GultallReleaseGlobalLock ();",
            ),
            (
                "            (void) AcpiEvReleaseGlobalLock ();",
                "            (void) GultallReleaseGlobalLock ();",
            ),
        ],
    );
    // Upstream logs failed Field(..., Lock, ...) acquisition and continues.
    // Enforce the synchronization requirement at every field access caller.
    patch(
        root,
        "include/acinterp.h",
        &[(
            "void\nAcpiExAcquireGlobalLock (",
            "ACPI_STATUS\nAcpiExAcquireGlobalLock (",
        )],
    );
    patch(
        root,
        "components/executer/exutils.c",
        &[(
            "void\nAcpiExAcquireGlobalLock (",
            "ACPI_STATUS\nAcpiExAcquireGlobalLock (",
        )],
    );
    let utils = root.join("components/executer/exutils.c");
    let code = fs::read_to_string(&utils).unwrap();
    let start = code.find("ACPI_STATUS\nAcpiExAcquireGlobalLock (").unwrap();
    let end = start + code[start..].find("\n}\n").unwrap();
    let acquire = &code[start..end];
    assert_eq!(acquire.matches("return_VOID;").count(), 2);
    let acquire = acquire
        .replacen("return_VOID;", "return_ACPI_STATUS (AE_OK);", 1)
        .replace("return_VOID;", "return_ACPI_STATUS (Status);");
    fs::write(
        utils,
        format!("{}{}{}", &code[..start], acquire, &code[end..]),
    )
    .unwrap();

    let acquire = "    AcpiExAcquireGlobalLock (ObjDesc->CommonField.FieldFlags);";
    let wrapper = |failure: &str| {
        format!(
            r#"    Status = AcpiExAcquireGlobalLock (ObjDesc->CommonField.FieldFlags);
    if (ACPI_FAILURE (Status))
    {{
{failure}
    }}"#
        )
    };
    let field = root.join("components/executer/exfield.c");
    let code = fs::read_to_string(&field).unwrap();
    assert_eq!(code.matches(acquire).count(), 2);
    let code = code
        .replacen(acquire, &wrapper("        goto Exit;"), 1)
        .replace(acquire, &wrapper("        return_ACPI_STATUS (Status);"));
    fs::write(field, code).unwrap();

    let serial = root.join("components/executer/exserial.c");
    let code = fs::read_to_string(&serial).unwrap();
    let parts = code.split(acquire).collect::<Vec<_>>();
    assert_eq!(parts.len(), 5);
    let gpio = wrapper("        return_ACPI_STATUS (Status);");
    let bus = wrapper(
        "        AcpiUtRemoveReference (BufferDesc);\n        return_ACPI_STATUS (Status);",
    );
    fs::write(
        serial,
        [
            parts[0], &gpio, parts[1], &gpio, parts[2], &bus, parts[3], &bus, parts[4],
        ]
        .concat(),
    )
    .unwrap();
}
