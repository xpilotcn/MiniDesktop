# MiniDesktop

一个用 Rust + egui 写的轻量桌面磁贴启动器：常驻托盘，一块无边框浮层面板，磁贴点一下就能启动程序、打开网址、跑命令或开目录；贴边自动收起成抓手，鼠标移近再展开。

![MiniDesktop 主界面](assets/screenshot.png)

## 下载使用

到 [Releases](https://github.com/xpilotcn/MiniDesktop/releases/latest) 下 `minidesktop.exe`，双击即用（免安装，配置存在 exe 同目录的 `config.json`）。

- 磁贴：点击执行，右键编辑/删除，空白磁贴点「＋」新增；标题栏右上角「＋」也是新增入口
- 分类：磁贴设置最上面的「分类」下拉可改磁贴归属；也可以在主界面把磁贴拖到左侧/上方某个分组标签上，磁贴一碰到标签就高亮，压住大半时一直是这条亮着，松手即归类
- 分组：左侧竖条切换，右键改名/删除
- 面板自适应：竖版高度按磁贴高度、横版宽度按磁贴宽度贴身收缩，不会把磁贴截到边界外
- 一屏最多 10 行 × 10 列，超出部分出现一条细变色滚动条（可拖动、可滚轮，鼠标靠近变宽）
- 贴边：拖到屏幕边缘自动吸附并收起为细抓手，鼠标移近展开
- 深/浅色主题一键切换，支持背景透明度调节
- 托盘 + 全局热键：显示/隐藏、区域截图（默认 `Ctrl+Alt+D` / `Ctrl+Alt+X`）

## 构建

```powershell
cargo build --release
```

产物在 `target\release\minidesktop.exe`。
