fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Failed to compile Slint UI");

    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=ui/assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("ui/assets/icon.ico");
        res.set("ProductName", "SoundLane");
        res.set(
            "FileDescription",
            "SoundLane — Serverless P2P Shared Listening",
        );
        res.compile()
            .expect("Failed to embed Windows application icon");
    }
}
