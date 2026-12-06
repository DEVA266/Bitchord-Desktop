#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    {
        // Prevent blank windows or Wayland protocol errors on NVIDIA WebKitGTK drivers
        // while keeping zero-copy DMABUF hardware acceleration active on AMD/Intel GPUs.
        let has_nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists()
            || std::path::Path::new("/dev/nvidia0").exists();
        if has_nvidia && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            unsafe {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }

    bitchord_desktop_lib::run();
}
