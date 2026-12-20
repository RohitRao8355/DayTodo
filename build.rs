fn main() {
    println!("cargo:rerun-if-changed=assets/daytodo.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/daytodo.ico")
        .set("ProductName", "Daytodo")
        .set("FileDescription", "Daytodo")
        .compile()
        .expect("the program icon could not be added");
}
