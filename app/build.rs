//! Puts the ffmpeg helper for this kind of computer next to the program, where the app looks for it.
fn main() {
    let (target, out) = (std::env::var("TARGET").unwrap(), std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()));
    // only macOS 12.3 and later has it; the app opens without it too
    if target.contains("apple") {
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");
    }
    let end = if target.contains("windows") { ".exe" } else { "" };
    let helper = format!("bin/ffmpeg-{target}{end}");
    println!("cargo:rerun-if-changed=bin");
    // OUT_DIR is target/release/build/<package>/out
    if let (true, Some(beside)) = (std::path::Path::new(&helper).is_file(), out.ancestors().nth(3)) {
        std::fs::copy(&helper, beside.join(format!("ffmpeg{end}"))).expect("the ffmpeg helper can be copied");
    }
}
