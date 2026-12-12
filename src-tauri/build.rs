fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(
            tauri_build::AppManifest::new().commands(&["open_external", "notify", "set_chrome", "set_full_screen"]),
        ),
    )
    .expect("failed to run tauri-build");
}
