fn main() {
    #[cfg(windows)]
    {
        use winresource::VersionInfo;

        let name = match env!("CARGO_PKG_NAME") {
            "rdgen-desktop" => "GenDoc",
            "rdgen-mcp" => "GenDoc_CLI",
            _ => unreachable!("unknown Windows executable"),
        };
        const ICON: &str = "../../../Assets/Burservis_B.ico";
        println!("cargo:rerun-if-changed={ICON}");
        println!("cargo:rerun-if-env-changed=RDGEN_PILOT_VERSION");
        let version = std::env::var("RDGEN_PILOT_VERSION")
            .unwrap_or_else(|_| concat!(env!("CARGO_PKG_VERSION"), ".0").to_owned());
        let number = version.split('.').fold(0_u64, |value, part| {
            (value << 16) | u64::from(part.parse::<u16>().expect("Windows version component"))
        });
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("OriginalFilename", &format!("{name}.exe"))
            .set("InternalName", name)
            .set("FileDescription", name)
            .set("ProductName", "GenDoc")
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set_version_info(VersionInfo::FILEVERSION, number)
            .set_version_info(VersionInfo::PRODUCTVERSION, number)
            .compile()
            .expect("compile the Windows icon and version resources");
    }
}
