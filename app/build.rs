fn main() {
    println!("cargo:rerun-if-changed=../assets/app.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../assets/app.ico").set("ProductName", "VIceTubeRadio").set("FileDescription", "VIceTubeRadio");
    r.compile().expect("the exe's icon and version");
}
