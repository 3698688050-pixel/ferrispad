// Embed the app icon + version metadata into ferrispad.exe (Windows only).
#[cfg(windows)]
fn main() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/ferrispad.ico");
    res.set("ProductName", "FerrisPad");
    res.set("FileDescription", "FerrisPad — Notepad replacement");
    res.set("LegalCopyright", "MIT License");
    if let Err(e) = res.compile() {
        panic!("failed to compile Windows resources: {e}");
    }
}

#[cfg(not(windows))]
fn main() {}
