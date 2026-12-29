fn main() {
    // The hub's icon for the exe in Explorer; the window sets its own at runtime.
    println!("cargo:rerun-if-changed=assets/logo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/logo.ico")
            .set("ProductName", "EM4 Dispatch Hub")
            .set("FileDescription", "EM4 Dispatch Hub")
            .set("CompanyName", "hypax")
            .set("OriginalFilename", "EM4DispatchHub.exe")
            .compile()
            .expect("embedding the exe icon needs rc.exe from the Windows SDK");
    }
}
