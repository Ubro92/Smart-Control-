// Embeds the application icon into the Windows executable. On other targets this is a no-op.
fn main() {
    println!("cargo:rerun-if-changed=tabula.rc");
    println!("cargo:rerun-if-changed=assets/tabula.ico");
    embed_resource::compile_for("tabula.rc", ["tabula"], embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
