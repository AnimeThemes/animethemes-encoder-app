fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/animethemes.ico");
        println!("cargo:rerun-if-changed=assets/app.rc");
        embed_resource::compile("assets/app.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("Could not embed the AnimeThemes application icon");
    }
}
