use std::{env, process::Command};
fn main() {
    for input in [
        "../tools/generate_terminal_font.py",
        "../tools/generate_splash.py",
        "../gui_mockups/Gultall Panorama.png",
        "../vendor/liberation-sans/LiberationSans-Regular.ttf",
        "../vendor/jetbrains-mono/JetBrainsMonoNL-Regular.ttf",
        "../vendor/jetbrains-mono/JetBrainsMonoNL-Bold.ttf",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    let out = env::var("OUT_DIR").unwrap();
    for generator in [
        "../tools/generate_terminal_font.py",
        "../tools/generate_splash.py",
    ] {
        let result = Command::new("python3")
            .args([generator, &out])
            .status()
            .expect("run artwork and font generators");
        assert!(result.success(), "{generator} failed");
    }
}
