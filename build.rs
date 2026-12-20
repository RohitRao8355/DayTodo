fn main() {
    println!("cargo:rerun-if-changed=assets/dayboard.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/dayboard.ico")
        .set("ProductName", "Dayboard")
        .set("FileDescription", "Dayboard")
        .compile()
        .expect("the program icon could not be added");
}
