#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,winit=error,booty=info")).init();
    #[cfg(windows)]
    allow_windows_own_drawing();
    let done = booty_companion::run();
    // Started from a folder there is no terminal to read, and nothing at all would seem to happen.
    #[cfg(not(target_os = "linux"))]
    if let Err(problem) = &done {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Booty")
            .set_description(format!("Booty cannot start on this computer.\n\n{problem}"))
            .show();
    }
    done
}

/// Windows can draw without a graphics driver, slower. Slint does not use that unless it is told to, and a virtual
/// machine has nothing else. Where there is a real graphics chip, that one is still taken.
#[cfg(windows)]
#[allow(unsafe_code)]
fn allow_windows_own_drawing() {
    // SAFETY: Windows guards its environment itself, so this is sound there at any time.
    unsafe { std::env::set_var("SLINT_WGPU_CPU", "1") };
}
