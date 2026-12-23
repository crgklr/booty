fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Everything drawn is in ui/, or in crates/ui, which has the fonts and Craig's logo. It is built into the program.
    let look = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/slint");
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_library_paths([("booty".to_owned(), look)].into())
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config)?;
    Ok(())
}
