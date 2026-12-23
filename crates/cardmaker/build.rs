//! Gives the Windows helper the name that Windows shows when it asks for permission.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set("FileDescription", "Booty SD Card Writer")
        .set("ProductName", "Booty")
        .compile_for("booty-sd-writer")?;
    Ok(())
}
