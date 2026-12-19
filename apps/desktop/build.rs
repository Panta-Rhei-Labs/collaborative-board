fn main() {
    #[cfg(windows)]
    {
        const ICON: &str = "assets/collaboration-board.ico";
        println!("cargo:rerun-if-changed={ICON}");
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .compile()
            .expect("embed Collaboration Board executable icon");
    }
}
