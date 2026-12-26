fn main() {
    println!("cargo:rerun-if-changed=clipboard.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("clipboard.ico", "1");
    res.set_manifest_file("app.manifest");
    res.set("ProductName", "ClipGrade");
    res.set("FileDescription", "ClipGrade");
    res.compile().expect("compile resources");
}
