fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Everything drawn is in ui/, fonts and Craig's logo included, and is built into the program.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config)?;
    Ok(())
}
