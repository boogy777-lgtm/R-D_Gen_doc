fn main() {
    #[cfg(windows)]
    {
        const ICON: &str = "../../../Assets/Burservis_B.ico";
        println!("cargo:rerun-if-changed={ICON}");
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .compile()
            .expect("compile the original Windows application icon");
    }
}
