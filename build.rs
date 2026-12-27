// 把 assets/icon.ico 编译进 exe，资源管理器 / 任务栏缩略图才认得图标
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon-256.png");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        // 名字/描述与 Cargo.toml 保持一致，属性面板里也好看
        res.set("ProductName", "MiniDesktop");
        res.set("FileDescription", "MiniDesktop 桌面磁贴启动器");
        if let Err(e) = res.compile() {
            println!("cargo:warning=图标资源编译失败（exe 会用默认图标）：{e}");
        }
    }
}
