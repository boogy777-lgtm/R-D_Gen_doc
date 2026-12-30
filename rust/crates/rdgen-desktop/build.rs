fn main() {
    #[cfg(windows)]
    {
        use winresource::VersionInfo;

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
            .set("OriginalFilename", "GenDoc.exe")
            .set("InternalName", "GenDoc")
            .set("FileDescription", "GenDoc")
            .set("ProductName", "GenDoc")
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set_version_info(VersionInfo::FILEVERSION, number)
            .set_version_info(VersionInfo::PRODUCTVERSION, number)
            .compile()
            .expect("compile the original Windows application icon");
    }
}
