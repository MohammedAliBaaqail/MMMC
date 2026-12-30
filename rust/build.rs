fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=../assets/app.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/app.ico");
        res.set("ProductName", "My Mouse My Choice");
        res.set("FileDescription", "My Mouse My Choice Studio");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource failed: {e}");
        }
    }
}
