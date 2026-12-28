fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // 把图标与版本信息嵌入 exe（资源管理器/任务栏用）；缺少 rc.exe 时只告警，不阻断构建。
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico");
    res.set("ProductName", "HandyPort");
    res.set("FileDescription", "HandyPort");
    res.set("LegalCopyright", "Copyright (c) 2026 remloyal");
    if let Err(err) = res.compile() {
        println!("cargo:warning=无法嵌入 Windows 图标资源: {err}");
    }
}
