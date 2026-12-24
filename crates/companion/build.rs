fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Everything drawn is in ui/, or in crates/ui, which has the fonts and Craig's logo. It is built into the program.
    let look = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/slint");
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_library_paths([("booty".to_owned(), look)].into())
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config)?;
    // With BOOTY_SOUNDS, a sound that is in that folder is taken instead of Booty's own of the same name.
    println!("cargo::rerun-if-env-changed=BOOTY_SOUNDS");
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sounds");
    let others = std::env::var_os("BOOTY_SOUNDS").filter(|folder| !folder.is_empty()).map(std::path::PathBuf::from);
    if others.as_ref().is_some_and(|folder| !folder.is_dir()) {
        return Err("BOOTY_SOUNDS is not a folder".into());
    }
    for name in ["move", "choose", "back", "drop", "land", "ready", "trouble"] {
        let file = format!("{name}.wav");
        let other = others.as_ref().map(|folder| folder.join(&file)).filter(|other| other.is_file());
        let wave = other.unwrap_or_else(|| own.join(&file));
        println!("cargo::rerun-if-changed={}", wave.display());
        println!("cargo::rustc-env=BOOTY_SOUND_{}={}", name.to_uppercase(), wave.display());
    }
    // What Windows shows for the program: in its folder, on the taskbar, and in the list of what is running.
    #[cfg(windows)]
    {
        println!("cargo::rerun-if-changed=packaging/booty.ico");
        winresource::WindowsResource::new()
            .set_icon("packaging/booty.ico")
            .set("FileDescription", "Booty")
            .set("ProductName", "Booty")
            .compile()?;
    }
    Ok(())
}
