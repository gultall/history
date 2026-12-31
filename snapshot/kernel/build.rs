use std::{env, fs, path::Path, process::Command};

#[path = "acpica/global_lock_build.rs"]
mod global_lock_build;

fn run(command: &mut Command) {
    let status = command.status().expect("launch ACPI build tool");
    assert!(status.success(), "ACPI build command failed: {command:?}");
}

fn compile_acpi(source: &Path, path: &Path, object: &Path) {
    run(Command::new("clang")
        .args([
            "-c",
            "-target",
            "x86_64-none-elf",
            "-Os",
            "-ffreestanding",
            "-fno-stack-protector",
            "-fno-pic",
            "-mno-red-zone",
            "-mcmodel=kernel",
            "-mgeneral-regs-only",
            "-ffunction-sections",
            "-fdata-sections",
            "-DGULTALL_ACPICA",
            "-I",
        ])
        .arg(source.join("include"))
        .arg(path)
        .arg("-o")
        .arg(object));
}

fn main() {
    println!("cargo:rerun-if-changed=acpica");
    println!("cargo:rerun-if-changed=../vendor/acpica/acpica-2627fcce.tar.gz");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none") {
        return;
    }
    let out = env::var_os("OUT_DIR").unwrap();
    let output = Path::new(&out);
    run(Command::new("tar")
        .args(["xf", "../vendor/acpica/acpica-2627fcce.tar.gz", "-C"])
        .arg(output));
    let source = output.join("acpica/source");
    let platform = source.join("include/platform");
    fs::copy("acpica/platform.h", platform.join("acgultall.h")).unwrap();
    let env_header = platform.join("acenv.h");
    let upstream = fs::read_to_string(&env_header).unwrap();
    let marker = "#if defined(_LINUX) || defined(__linux__)";
    assert_eq!(upstream.matches(marker).count(), 1);
    fs::write(env_header, upstream.replace(marker,
        "#if defined(GULTALL_ACPICA)\n#include \"acgultall.h\"\n#elif defined(_LINUX) || defined(__linux__)")).unwrap();
    // Check the firmware operation budget at ACPICA's common opcode loop.
    let parser = source.join("components/parser/psloop.c");
    let upstream = fs::read_to_string(&parser).unwrap();
    let marker = "    while ((ParserState->Aml < ParserState->AmlEnd) || (Op))\n    {\n";
    assert_eq!(upstream.matches(marker).count(), 1);
    fs::write(&parser, upstream.replace(marker,
        &format!("{marker}        extern UINT8 gultall_aml_expired(void);\n        if (gultall_aml_expired())\n        {{\n            return_ACPI_STATUS (AE_TIME);\n        }}\n"))).unwrap();
    // Diagnose unsupported spaces through the same bounded host policy as
    // denied accesses. Leave missing handlers disconnected in the namespace.
    let region = source.join("components/events/evregion.c");
    let upstream = fs::read_to_string(&region).unwrap();
    let marker = "    if (!HandlerDesc)\n    {\n";
    assert_eq!(upstream.matches(marker).count(), 1);
    fs::write(&region, upstream.replace(marker,
        &format!("{marker}        extern void gultall_aml_runtime_denied (UINT8, UINT8, UINT32, UINT8);\n        gultall_aml_runtime_denied (RegionObj->Region.SpaceId,\n            (UINT8) (Function & ACPI_IO_MASK), BitWidth, 0);\n"))).unwrap();
    // Suppress ACPICA's serial table inventory. Keep zero-address header
    // dumps, which the pinned upstream uses when diagnosing DSDT corruption.
    let table_printer = source.join("components/tables/tbprint.c");
    let upstream = fs::read_to_string(&table_printer).unwrap();
    let marker = "    ACPI_TABLE_HEADER       LocalHeader;\n";
    assert_eq!(upstream.matches(marker).count(), 1);
    fs::write(
        table_printer,
        upstream.replace(
            marker,
            &format!("{marker}\n    if (Address)\n    {{\n        return;\n    }}\n"),
        ),
    )
    .unwrap();
    global_lock_build::install(&source);
    // Select a single native datum for ADL-S PADCFG0 before ACPICA splits
    // AnyAcc fields. Keep its region handler, bounds checks and locking.
    let field = source.join("components/executer/exfldio.c");
    let mut code = fs::read_to_string(&field).unwrap();
    let marker = "ACPI_STATUS\nAcpiExExtractFromField (";
    assert_eq!(code.matches(marker).count(), 1);
    code = code.replace(
        marker,
        &format!("{}\n{marker}", include_str!("acpica/adls_field.h")),
    );
    for (op, write) in [("ExtractFrom", "FALSE"), ("InsertInto", "TRUE")] {
        let marker = format!("    ACPI_FUNCTION_TRACE (Ex{op}Field);");
        assert_eq!(code.matches(&marker).count(), 1);
        code = code.replace(&marker, &format!(
            "    ACPI_OPERAND_OBJECT LocalPad;\n{marker}\n    Status = GultallPadField (&ObjDesc, &LocalPad, {write});\n    if (ACPI_FAILURE (Status)) return_ACPI_STATUS (Status);"
        ));
    }
    fs::write(field, code).unwrap();
    let mut sources = Vec::new();
    for directory in fs::read_dir(source.join("components")).unwrap() {
        for file in fs::read_dir(directory.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "c")
                && path
                    .file_name()
                    .is_some_and(|name| name != "rsdump.c" && name != "rsdumpinfo.c")
            {
                sources.push(path);
            }
        }
    }
    sources.push("acpica/osl.c".into());
    sources.sort();
    let objects: Vec<_> = sources
        .iter()
        .map(|path| output.join(path.file_name().unwrap()).with_extension("o"))
        .collect();
    let jobs = env::var("GULTALL_ACPI_JOBS")
        .map(|value| {
            value
                .parse::<std::num::NonZeroUsize>()
                .expect("positive ACPICA job count")
                .get()
        })
        .unwrap_or(1);
    let chunk_size = sources.len().div_ceil(jobs);
    std::thread::scope(|scope| {
        for (sources, objects) in sources.chunks(chunk_size).zip(objects.chunks(chunk_size)) {
            let source = &source;
            scope.spawn(move || {
                for (path, object) in sources.iter().zip(objects) {
                    compile_acpi(source, path, object);
                }
            });
        }
    });
    run(Command::new("llvm-ar")
        .arg("rcs")
        .arg(output.join("libgultall_acpi.a"))
        .args(objects));
    println!("cargo:rustc-link-search=native={}", output.display());
    println!("cargo:rustc-link-lib=static=gultall_acpi");
}
