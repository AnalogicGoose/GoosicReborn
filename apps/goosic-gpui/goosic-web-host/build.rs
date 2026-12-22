//! What Windows shows for this program: its name in Task Manager and the volume mixer, and its icon.

fn main() {
    println!("cargo:rerun-if-env-changed=GOOSIC_VERSION");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set("FileDescription", "Goosic Player");
        resource.set("ProductName", "Goosic");
        resource.set("CompanyName", "AnalogicGoose");
        if let Ok(version) = std::env::var("GOOSIC_VERSION") {
            resource.set("ProductVersion", &version);
        }
        resource.set_icon("../../goosic-windows/Goosic.Windows/Assets/Goosic.ico");
        resource.compile().expect("the program's Windows resources");
    }
}
