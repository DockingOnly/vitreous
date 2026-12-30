fn main() {
    println!("cargo:rerun-if-changed=eye.ico");
    winresource::WindowsResource::new().set_icon("eye.ico").compile().unwrap();
}
