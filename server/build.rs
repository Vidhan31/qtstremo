//! Build script for `server`.

fn main() {
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        && output.status.success()
    {
        let sha = String::from_utf8_lossy(&output.stdout);
        println!("cargo:rustc-env=GIT_SHA={}", sha.trim());
    }

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        use chrono::Datelike;

        // .cargo/config sets this for workspace builds: the embedded
        // stream-server library must not link the standalone EXE resource
        // table into the GUI executable.
        if std::env::var("STREAM_SERVER_SKIP_WINDOWS_RESOURCES").is_ok_and(|value| value == "1") {
            return;
        }
        let now = chrono::Local::now();
        let copyright = format!("Copyright © {} Perpetus", now.year());
        let pkg_name = std::env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "server".to_string());
        let exe_name = format!("{pkg_name}.exe");

        let mut res = winres::WindowsResource::new();
        res.set_manifest(
            r#"
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
        <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
        <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
</application>
</assembly>
"#,
        );
        res.set(
            "FileDescription",
            "Stream Server - Torrent Streaming Server",
        );
        res.set("LegalCopyright", &copyright);
        res.set("OriginalFilename", &exe_name);
        let icon_path = "../icons/app.ico";
        if std::path::Path::new(icon_path).exists() {
            res.set_icon_with_id(icon_path, "MAINICON");
        }
        if let Err(e) = res.compile() {
            println!("cargo:warning=Failed to compile Windows resources: {e}");
        }
    }
}
