/// The window commands the page may call (window.rs and desktop.rs). The page comes from the app's own local server, which
/// Tauri counts as a remote origin: those only reach commands listed here and allowed in capabilities/.
#[cfg(feature = "desktop")]
const COMMANDS: &[&str] = &[
    "window_frame",
    "window_cmd",
    "window_maximized",
    "window_theme",
    "pick_elf_path",
    "pick_save_path",
    "pick_log_path",
    "save_text_file",
    "save_data_url",
    "app_data_info",
    "app_data_open",
    "app_data_notice",
    "app_data_wipe",
    "claude_status",
    "claude_register",
];

fn main() {
    // One version for every binary: the one in package.json
    println!("cargo:rerun-if-changed=../package.json");
    let pkg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string("../package.json").expect("../package.json")).expect("package.json");
    println!("cargo:rustc-env=JANN_VERSION={}", pkg["version"].as_str().expect("package.json version"));

    // The app identifier names the window's data folder: appdata.rs may delete only that one (and the data folder)
    #[cfg(feature = "desktop")]
    {
        println!("cargo:rerun-if-changed=tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("tauri.conf.json").expect("tauri.conf.json"))
            .expect("tauri.conf.json");
        println!("cargo:rustc-env=JANN_IDENTIFIER={}", conf["identifier"].as_str().expect("tauri.conf.json identifier"));
    }

    // Only the desktop build has a Tauri window (icons, capabilities, the app manifest)
    #[cfg(feature = "desktop")]
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
