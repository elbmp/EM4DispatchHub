/// Says that the hub needs no admin rights and which Windows it is made for. The ids are
/// Microsoft's: Windows 10 and 11 share one.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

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
            .set("InternalName", "EM4DispatchHub")
            .set("LegalCopyright", "hypax, Floko122. Apache License 2.0")
            .set_manifest(MANIFEST)
            .compile()
            .expect("embedding the exe icon needs rc.exe from the Windows SDK");
        // Fills in the checksum of the exe, which the linker leaves at 0 otherwise.
        println!("cargo:rustc-link-arg-bins=/RELEASE");
    }
}
