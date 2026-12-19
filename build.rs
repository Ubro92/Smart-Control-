// Embeds the application icon into the Windows executable. On other targets this is a no-op.
fn main() {
    println!("cargo:rerun-if-changed=camlite.rc");
    println!("cargo:rerun-if-changed=assets/camlite.ico");
    embed_resource::compile_for("camlite.rc", ["camlite"], embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
