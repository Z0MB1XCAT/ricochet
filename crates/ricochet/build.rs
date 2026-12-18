//! Gives `ricochet.exe` its icon, name and version.

fn main() {
    println!("cargo::rerun-if-changed=assets/ricochet.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/ricochet.ico")
        .set("ProductName", "Ricochet")
        // Windows shows this as the name of the program, as in Task Manager.
        .set("FileDescription", "Ricochet")
        .set("LegalCopyright", "MIT or Apache-2.0");
    resource.compile().expect("the Windows SDK's resource compiler is needed");
}
