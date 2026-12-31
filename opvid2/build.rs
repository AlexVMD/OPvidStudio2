//! Puts the logo into the programs: Explorer, the taskbar and shortcuts read it from there.
fn main() {
    println!("cargo:rerun-if-changed=assets/studio/opvid.ico");
    embed_resource::compile("assets/studio/opvid.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("resource compiler of the Windows SDK");
}
