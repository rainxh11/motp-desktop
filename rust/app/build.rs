fn main() -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            println!("cargo:rerun-if-changed=assets/motp.ico");
            winresource::WindowsResource::new()
                .set_icon("assets/motp.ico")
                .set("ProductName", "mOTP")
                .set("FileDescription", "mOTP Authenticator")
                .compile()?;
        }
    }
    Ok(())
}
