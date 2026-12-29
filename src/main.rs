#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod bg;
mod config;
mod dialogs;
mod geom;
mod palette;
mod platform;
mod shot;
mod theme;
mod tilefx;
mod ui_common;
mod ui_grid;
mod ui_panel;
mod ui_strip;

// 分配器实测结论（0.9.5）：不改用 mimalloc / jemalloc。本机实测换成 mimalloc 后
// 空闲态 +5.8 MB 工作集 / +10.7 MB 私有，反复抓屏后更是多留 34 MB；
// 默认的 Windows 堆在"抓屏大块分配→释放"之后私有内存只多 0.3 MB，本身就够用。

pub fn shot_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("minidesktop-shot-viewport")
}

pub fn settings_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("minidesktop-settings-viewport")
}

pub fn rename_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("minidesktop-rename-viewport")
}

pub fn editor_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("minidesktop-editor-viewport")
}

/// 窗口图标（任务栏 / Alt-Tab 用）：编译期嵌入 assets/icon-64.png
fn window_icon() -> egui::IconData {
    const PNG: &[u8] = include_bytes!("../assets/icon-64.png");
    match image::load_from_memory(PNG) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            egui::IconData {
                rgba: rgba.into_raw(),
                width: w,
                height: h,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![255, 138, 30, 255],
            width: 1,
            height: 1,
        },
    }
}

fn main() -> eframe::Result<()> {
    // 单例：已经有实例在跑就把它的面板叫出来，本进程直接退出
    if !platform::acquire_single_instance() {
        for _ in 0..20 {
            if platform::wake_existing() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        return Ok(());
    }

    let cfg = config::Config::load();
    let (rx, tx) = platform::start(cfg.hotkey_toggle.clone(), cfg.hotkey_shot.clone());
    let (w, h) = cfg.panel_size();

    // 初始位置：有记录用记录，否则贴主屏右侧
    let (ax, ay, bx, by) = platform::work_area(0, 0);
    let dw = platform::dpi_scale();
    let dh = dw;
    let (px, py) = cfg
        .pos
        .unwrap_or((bx - (w * dw).round() as i32 - 40, ay + 60));
    let px = px.clamp(ax, (bx - (w * dw).round() as i32).max(ax));
    let py = py.clamp(ay, (by - (h * dh).round() as i32).max(ay));
    let pos = [px as f32 / dw, py as f32 / dw];

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        // 关键：不要让 eframe 自行持久化窗口尺寸/位置。
        // 否则"贴边收成细条"的临时尺寸会被写盘，下次启动按细条尺寸开窗，
        // 表现为"窗口莫名消失、怎么都打不开"。尺寸位置一律由 config.json 决定。
        persist_window: false,
        viewport: egui::ViewportBuilder::default()
            .with_title("MiniDesktop")
            .with_icon(window_icon())
            .with_decorations(false)
            // 关键：告诉 eframe/winit "别在任务栏出现"。之前只在 boot 里改 EX 样式，
            // eframe 每次重新套用窗口属性都会把 WS_EX_APPWINDOW 加回来，任务栏按钮因此复活。
            // 设成 false 后 winit 自己维持 WS_EX_TOOLWINDOW，不会再被覆盖。
            .with_taskbar(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(false)
            .with_position(pos)
            .with_inner_size([w, h]),
        ..Default::default()
    };

    eframe::run_native(
        "MiniDesktop",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, cfg, rx, tx)))),
    )
}
