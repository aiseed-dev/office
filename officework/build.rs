//! Puts the icon and the name of the app into the `.exe`. Without it the taskbar, the Start menu
//! and the Explorer show the default picture of Windows. gpui takes the icon of the window from
//! the same place (the icon with the number 1).
//!
//! Nothing is done for the other systems. The `.ico` is made by `tools/make_icons.py`.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../packaging/icons/dev.aiseed.office.ico");
        // The name in the Task Manager and in "Open with"
        r.set("FileDescription", "aiseed office");
        r.set("ProductName", "aiseed office");
        // The app works without them, so a failure does not stop the build; release.yml checks
        // the finished `.exe`
        if let Err(e) = r.compile() {
            println!("cargo:warning=the icon was not put into the .exe: {e}");
        }
    }
    println!("cargo:rerun-if-changed=../packaging/icons/dev.aiseed.office.ico");
}
