fn main() {
    std::thread::spawn(|| {
        if haunt_core::platform::env::var_os("POLTERWARE_BIN").is_some() {
            return;
        }
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                eprintln!("automatic CLI link: {err}");
                return;
            }
        };
        let Some(contents) = exe
            .parent()
            .filter(|p| p.ends_with("Contents/MacOS"))
            .and_then(std::path::Path::parent)
        else {
            return;
        };
        let binary = contents.join("Resources/polterware");
        match std::process::Command::new(binary)
            .arg("--auto-link-cli")
            .arg(exe)
            .status()
        {
            Ok(status) if !status.success() => eprintln!("automatic CLI link: {status}"),
            Err(err) => eprintln!("automatic CLI link: {err}"),
            _ => {}
        }
    });
    haunt_gpui::run();
}
