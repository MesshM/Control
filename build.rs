fn main() {
    println!("cargo:rerun-if-changed=Assets/control.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("Assets/control.ico", "1");
    res.set("ProductName", "Control");
    res.set("FileDescription", "Control");
    res.set("CompanyName", "MesshM");
    res.set("LegalCopyright", "MesshM");
    res.set_manifest_file("app.manifest");
    res.compile().expect("recursos de Windows");
}
