// Cargo does not track external linker inputs passed through rustflags.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(guest)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("gultall") {
        println!("cargo:rustc-cfg=guest");
    }
    println!("cargo:rerun-if-env-changed=PDF_MLIBC");
    if let Ok(lib) = std::env::var("PDF_MLIBC") {
        println!("cargo:rerun-if-changed={lib}/crt1.o");
        println!("cargo:rerun-if-changed={lib}/libc.a");
        println!("cargo:rerun-if-changed=../mlibc.ld");
    }
}
