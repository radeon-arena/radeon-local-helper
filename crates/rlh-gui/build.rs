// 给 rlh-gui.exe 嵌入 AMD 图标（开始菜单、桌面快捷方式、任务栏用）。
fn main() {
    println!("cargo:rerun-if-changed=../../assets/rlh.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/rlh.ico");
        r.set("FileDescription", "Radeon Deploy Helper");
        r.set("ProductName", "Radeon Deploy Helper");
        r.compile().expect("嵌入图标失败");
    }
}
