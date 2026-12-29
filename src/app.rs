use std::sync::mpsc::{Receiver, Sender};

use eframe::Frame;
use egui::{
    Align, Align2, Color32, FontId, Layout as UiLayout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::bg::Wallpaper;
use crate::config::{
    font_file, Action, BgMode, Config, Dock, Layout, Tile, GRID_BAR, GROUP_NAME_MAX, MID_GAP,
    STRIP_ADD_H, STRIP_ADD_V, STRIP_ARROW, STRIP_GAP, TILE_NAME_MAX, VPAD,
};
use crate::dialogs::{self, DlgResult, GroupDraft, SettingsOut, TileDraft};
use crate::platform::{self, AppEvent, TrayCmd};
use crate::shot::{Shot, ShotAction};
use raw_window_handle::HasRawWindowHandle;

const STRIP_W: f32 = 22.0;
const STRIP_H: f32 = 26.0;
/// 拖窗口时，指针进入屏幕边缘这么多像素以内就算"想吸附"（显示提示，松手即贴边）
const SNAP_ZONE: i32 = 14;

/// 验收用开关：exe 同目录存在 `fx-preview.flag` 时，所有磁块按"完全悬浮"画出，
/// 方便在没有真实鼠标的环境（PiP 截图验收）里看动效参数。只读一次，不影响正常运行。
fn fx_preview() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("fx-preview.flag")))
            .map(|p| p.exists())
            .unwrap_or(false)
    })
}

/// 日志开关：exe 同目录存在 `log.flag` 时，release 版也把运行日志写进 dock.log
fn log_flag() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("log.flag")))
            .map(|p| p.exists())
            .unwrap_or(false)
    })
}

/// 验收用开关 2：exe 同目录存在 `drag-preview.flag` 时，把"正拖着一个磁块/分组标签"的
/// 样子直接画出来（指针位置按面板中部固定点算），方便 PiP 截图确认拖动时的浮起与幽灵块。
/// 截图自检开关：exe 同目录 shot-stress.flag 内容写次数（如 3）= 连抓 N 次并丢弃；
/// 写 show = 抓一次并停在截图覆盖层上（用于截图核对界面）
enum ShotStress {
    Times(u32),
    Show,
}

/// 截图热键自检开关：exe 同目录放 shot-tray.flag（内容随意）即触发
fn tray_shot_flag() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("shot-tray.flag")))
        .map(|p| p.exists())
        .unwrap_or(false)
}

fn shot_stress() -> Option<ShotStress> {
    let s = std::env::var_os("MINIDESKTOP_SHOT_STRESS")
        .map(|v| v.to_string_lossy().to_string())
        .or_else(|| {
            let p = std::env::current_exe()
                .ok()?
                .parent()?
                .join("shot-stress.flag");
            std::fs::read_to_string(p)
                .ok()
                .map(|s| s.trim().to_string())
        })?;
    if s.eq_ignore_ascii_case("show") {
        Some(ShotStress::Show)
    } else {
        s.parse::<u32>().ok().map(ShotStress::Times)
    }
}

fn drag_preview() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("drag-preview.flag")))
            .map(|p| p.exists())
            .unwrap_or(false)
    })
}

/// 验收用开关 3：exe 同目录存在 `handle-preview.flag` 时，程序启动后立刻收起成抓手条并保持
/// 不自动展开，方便在 PiP 里截图核对抓手条的尺寸 / 圆角 / 抓手点。
fn handle_preview() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("handle-preview.flag")))
            .map(|p| p.exists())
            .unwrap_or(false)
    })
}

/// 给出窗口矩形的名义边距内，窗口该吸附到哪条边（不要与 dock_tick 的贴边判定混用：
/// 那个判定看的是窗口自身是否已经在边缘，这里看的是指针/窗口是否靠近边缘）
fn snap_zone(wl: i32, wt: i32, ww: i32, wh: i32) -> Option<Dock> {
    let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
    if wl <= ax + SNAP_ZONE {
        Some(Dock::Left)
    } else if wl + ww >= bx - SNAP_ZONE {
        Some(Dock::Right)
    } else if wt <= ay + SNAP_ZONE {
        Some(Dock::Top)
    } else if wt + wh >= by - SNAP_ZONE {
        Some(Dock::Bottom)
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Hiding { at: f64 },
    Active,
}

#[derive(Clone, Copy)]
pub struct Box4 {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub struct App {
    cfg: Config,
    rx: Receiver<AppEvent>,
    tx: Sender<TrayCmd>,
    hwnd: Option<platform::Handle>,
    stage: Stage,
    shot: Option<Shot>,
    visible: bool,
    retracted: bool,
    panel_rect: Option<Box4>,
    saved_pos: Option<(i32, i32)>,
    hide_rect: Option<(i32, i32)>,
    pin_pos: Option<(i32, i32)>,
    pin_until: f64,
    last_hover: f64,
    tile_draft: Option<TileDraft>,
    group_draft: Option<GroupDraft>,
    tile_menu: Option<(usize, Rect)>,
    group_menu: Option<(usize, Rect)>,
    menu_at: f64,
    settings_open: bool,
    /// 打开设置窗时的配置快照，点「关闭」就回滚到这里
    settings_base: Option<Config>,
    /// 标签条滚动窗口的起始下标
    strip_start: usize,
    /// 上一帧画出来的分组标签矩形（磁块拖到标签上松手 → 改归属，落点按这里判）
    strip_pills: Vec<(usize, Rect)>,
    /// 正被拖着的磁块压住的标签（重叠最多且够明显的那条），松手就归到这个分组
    strip_drop: Option<usize>,
    /// 截图稳定性自检只跑一次
    shot_stress_done: bool,
    /// 上一帧选中的分组（只在切换分组时把标签条自动滚到它那里）
    strip_active: usize,
    /// 位置变了之后延后落盘的时刻
    pos_save_at: Option<f64>,
    drag_tile: Option<usize>,
    drag_group: Option<usize>,
    /// 拖起来时指针相对被拖块左上角的偏移，幽灵块靠它跟手（不跳位）
    drag_grab: Vec2,
    /// 自己拖窗口：起点光标 (cx, cy) + 起点窗口 (wx, wy)
    win_drag: Option<(i32, i32, i32, i32)>,
    /// 拖动中靠近屏幕哪条边（松手就吸附到这条边）
    snap_hint: Option<Dock>,
    /// 面板尺寸：公式算出的基准 + 实测溢出的补偿（磁块间距调大时保证磁块不被裁掉）
    base_size: (f32, f32),
    panel_extra: Vec2,
    /// 本帧内容超出面板可绘区域的量
    panel_over: Vec2,
    /// 实测：面板顶到网格顶的偏移（用来精确算面板高度，别让最后一行被裁）
    grid_off: f32,
    /// 磁块网格的滚动位置（超出行/列上限时生效，不写进配置）
    grid_scroll: Vec2,
    /// 拖滚动条时要跳到的位置：只在拖动/点击期间喂给 ScrollArea，避免每帧回喂把滚轮吃掉
    grid_seek: Option<Vec2>,
    /// 收起后多久才允许再展开（吸附收起时指针就在旁边，立刻展开会"弹回去"）
    expand_at: f64,
    wall: Wallpaper,
    fonts_key: String,
    booted: bool,
    last_size: (i32, i32),
    placed: bool,
    frames: u32,
    boot_at: f64,
    msg: Option<(String, f64)>,
    /// 已经应用到 egui 的主题（深色 true / 浅色 false），用于每帧比对设置里的改动
    applied_dark: bool,
    /// 本次截图是不是从"面板藏在托盘"的背景下发起的（截完要收回托盘）
    shot_from_tray: bool,
    /// 截图热键自检：收进托盘的时刻、是否已做（shot-tray.flag）
    tray_shot_at: f64,
    tray_shot_done: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: Config,
        rx: Receiver<AppEvent>,
        tx: Sender<TrayCmd>,
    ) -> Self {
        // 主题：深浅两套配色 + 控件尺寸统一从这里下发（弹窗、菜单、输入框都跟着走）
        crate::theme::apply(&cc.egui_ctx, cfg.theme.is_dark());
        let applied_dark = cfg.theme.is_dark();
        // 把 egui 上下文交给平台层：托盘线程收到全局热键 / 托盘菜单事件时要主动叫一帧，
        // 否则后台（失焦或被隐藏在托盘）的窗口不出帧，事件就一直压着不处理
        crate::platform::set_ctx(cc.egui_ctx.clone());
        let keys = needed_fonts(&cfg);
        let (defs, _loaded) = build_fonts(&keys);
        cc.egui_ctx.set_fonts(defs);
        let fonts_key = keys.join(",");
        Self {
            cfg,
            rx,
            tx,
            hwnd: None,
            stage: Stage::Idle,
            shot: None,
            visible: true,
            retracted: false,
            panel_rect: None,
            saved_pos: None,
            hide_rect: None,
            pin_pos: None,
            pin_until: 0.0,
            last_hover: 0.0,
            tile_draft: None,
            group_draft: None,
            tile_menu: None,
            group_menu: None,
            menu_at: 0.0,
            settings_open: false,
            settings_base: None,
            strip_start: 0,
            strip_pills: Vec::new(),
            strip_drop: None,
            shot_stress_done: false,
            strip_active: usize::MAX,
            pos_save_at: None,
            drag_tile: None,
            drag_group: None,
            drag_grab: Vec2::ZERO,
            win_drag: None,
            snap_hint: None,
            base_size: (0.0, 0.0),
            panel_extra: Vec2::ZERO,
            panel_over: Vec2::ZERO,
            grid_off: 0.0,
            grid_scroll: Vec2::ZERO,
            grid_seek: None,
            expand_at: 0.0,
            wall: Wallpaper::new(),
            fonts_key,
            booted: false,
            last_size: (0, 0),
            placed: false,
            frames: 0,
            boot_at: 0.0,
            msg: None,
            applied_dark,
            shot_from_tray: false,
            tray_shot_at: 0.0,
            tray_shot_done: false,
        }
    }

    // ---------------- 启动 / 事件 ----------------

    fn boot(&mut self, frame: &mut Frame) {
        if let Ok(h) = frame.raw_window_handle() {
            if let raw_window_handle::RawWindowHandle::Win32(w) = h {
                self.hwnd = Some(w.hwnd.get() as platform::Handle);
            }
        }
        if let Some(h) = self.hwnd {
            platform::set_main_hwnd(h);
            // 程序只驻留托盘，不进任务栏：①去掉 APPWINDOW 加 TOOLWINDOW；
            // ②把主窗口认给托盘窗口当"被拥有窗口"，系统就不会给它建任务栏按钮
            platform::hide_from_taskbar(h);
            if let Some(t) = platform::tray_hwnd() {
                platform::set_owner(h, t);
                platform::hide_from_taskbar(h);
            } else {
                self.dlog("boot: tray hwnd 还没建好，稍后在 guard 里补 owner");
            }
        }
        self.booted = true;
        // 自检开关（只在手动设了环境变量/放了 qa.flag 时生效，不影响正常使用）：
        // MINIDESKTOP_QA 或 exe 同目录 qa.flag 写 tile|group|settings，启动即打开对应弹窗，方便逐窗截图核对排版
        let qa = std::env::var_os("MINIDESKTOP_QA")
            .map(|v| v.to_string_lossy().to_string())
            .or_else(|| {
                let p = std::env::current_exe().ok()?.parent()?.join("qa.flag");
                std::fs::read_to_string(p)
                    .ok()
                    .map(|s| s.trim().to_string())
            });
        if let Some(qa) = qa {
            match qa.as_str() {
                "tile" => {
                    if let Some(t) = self.cfg.group().and_then(|g| g.tiles.first()).cloned() {
                        let gi = self.cfg.active_group;
                        self.tile_draft = Some(crate::dialogs::TileDraft::new(0, &t, false, gi));
                    }
                }
                "group" => {
                    if let Some(g) = self.cfg.groups.first().cloned() {
                        self.group_draft = Some(crate::dialogs::GroupDraft::new(0, &g));
                    }
                }
                "settings" => self.settings_open = true,
                _ => {}
            }
        }
    }

    fn set_visible(&mut self, ctx: &egui::Context, v: bool) {
        // 位置从哪来 —— 这里踩过两个坑，顺序是踩完才定下来的：
        // ① 隐藏→显示这一趟，Win32 可能把窗口挪到 (0,0)（SW_RESTORE 的还原落位），
        //    所以必须在 ShowWindow **之前**把位置摆好，显示后读到的矩形不可信；
        // ② hide_rect 只在"从面板隐藏的时候"记一次，用户把它拖到别处后它就是旧值，
        //    所以它只能排第二位，第一位是"显示前读到的真实矩形"（隐藏状态下 GetWindowRect
        //    照样返回原位），第三位才是配置里的实时位置 cfg.pos（sync_pos_tick 每帧对齐）。
        let mut pre: Option<(i32, i32)> = None;
        if v {
            if let Some(h) = self.hwnd {
                let (wl, wt, ww, wh) = platform::window_rect(h);
                if ww > 8 && wh > 8 && (wl, wt) != (0, 0) {
                    pre = Some((wl, wt));
                }
            }
        }
        // 隐藏前记下真实矩形：Win32 隐藏再显示后 eframe 会把窗口落回 0,0
        if !v && self.visible {
            if let Some(h) = self.hwnd {
                let (wl, wt, ww, wh) = platform::window_rect(h);
                if ww > 8 && wh > 8 {
                    self.hide_rect = Some((wl, wt));
                }
            }
        }
        // 显示前先把窗口摆到该在的位置（此时还没 ShowWindow，挪一个隐藏窗口无副作用）
        if v && !self.retracted {
            if let Some(h) = self.hwnd {
                let ppp = ctx.pixels_per_point();
                let (pw, ph) = self.cfg.panel_size();
                let (wp, hp) = ((pw * ppp).round() as i32, (ph * ppp).round() as i32);
                let (ax, ay, bx, by) = platform::work_area(0, 0);
                let src = pre
                    .or_else(|| {
                        // hide_rect 用完就作废：留着它，下次拖动后再点托盘会把它拽回旧位置
                        let r = self.hide_rect.take();
                        r
                    })
                    .or(self.cfg.pos)
                    .unwrap_or((bx - wp - 40, ay + 60));
                let x = src.0.clamp(ax, (bx - wp).max(ax));
                let y = src.1.clamp(ay, (by - hp).max(ay));
                self.dlog(&format!(
                    "show: pre={pre:?} cfg.pos={:?} -> set {},{} {}x{}",
                    self.cfg.pos, x, y, wp, hp
                ));
                platform::set_rect(h, x, y, wp, hp);
                self.pin_pos = Some((x, y));
                self.pin_until = self.now(ctx) + 0.6;
            }
        }
        self.visible = v;
        platform::set_main_visible(v);
        self.dlog(&format!(
            "set_visible({}) -> main_visible={} retracted={}",
            v,
            platform::main_visible(),
            self.retracted
        ));
        if v {
            self.last_hover = self.now(ctx);
            if self.retracted {
                // 收成细条时被隐藏，唤回就直接展开
                self.expand(ctx);
            }
            if let Some(h) = self.hwnd {
                platform::bring_topmost(h);
            }
        }
        ctx.request_repaint();
    }

    fn pump(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Toggle => {
                    // 以 Win32 里的真实状态为准（热键处理线程已经把窗口显示/隐藏过了），
                    // 别用 self.visible 反推：两边一旦不同步，热键就会"越按越出不来"。
                    let v = platform::main_visible();
                    self.dlog(&format!(
                        "pump Toggle -> sync visible={v} (app had {})",
                        self.visible
                    ));
                    self.set_visible(ctx, v);
                }
                AppEvent::Show => self.set_visible(ctx, true),
                AppEvent::Hide => self.set_visible(ctx, false),
                AppEvent::Settings => {
                    self.settings_open = true;
                    ctx.request_repaint();
                }
                AppEvent::Screenshot => {
                    if self.stage == Stage::Idle {
                        // 面板原先藏在托盘：平台侧已把它挪到屏幕外显示（为了出帧），
                        // 位置用平台记下的原位还原，截完再收回托盘
                        if let Some((x, y)) = platform::take_pre_shot_pos() {
                            self.panel_rect = Some(Box4 { x, y, w: 0, h: 0 });
                            self.shot_from_tray = true;
                        } else if let Some(h) = self.hwnd {
                            let (x, y, w, hh) = platform::window_rect(h);
                            self.panel_rect = Some(Box4 { x, y, w, h: hh });
                            platform::move_window(h, -20000, -20000);
                        }
                        self.stage = Stage::Hiding {
                            at: ctx.input(|i| i.time),
                        };
                        ctx.request_repaint_after(std::time::Duration::from_millis(40));
                    }
                }
                AppEvent::Quit => {
                    let _ = self.tx.send(TrayCmd::Quit);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// 结束截图会话：退出叠加层；若这次是从托盘状态下发起的，把面板重新收回托盘
    fn end_shot(&mut self) {
        self.stage = Stage::Idle;
        self.shot = None;
        if self.shot_from_tray {
            self.shot_from_tray = false;
            self.visible = false;
            platform::set_main_visible(false);
            self.dlog("shot done: 面板收回到托盘");
        }
    }

    fn restore_panel_pos(&mut self) {
        if let (Some(h), Some(r)) = (self.hwnd, self.panel_rect) {
            platform::move_window(h, r.x, r.y);
        }
        self.panel_rect = None;
    }

    fn capture_now(&mut self, ctx: &egui::Context) {
        let (x1, y1, x2, y2) = platform::virtual_screen();
        let (w, h) = (x2 - x1, y2 - y1);
        match platform::capture_rect(x1, y1, w, h) {
            Some(cap) => {
                let scale = ctx.pixels_per_point();
                self.shot = Some(Shot::new(ctx, cap, scale, crate::shot::Mode::Region));
                self.stage = Stage::Active;
                self.restore_panel_pos();
                ctx.request_repaint();
            }
            None => {
                self.stage = Stage::Idle;
                self.restore_panel_pos();
                self.msg = Some(("抓屏失败".into(), ctx.input(|i| i.time)));
            }
        }
    }

    fn now(&self, ctx: &egui::Context) -> f64 {
        ctx.input(|i| i.time)
    }

    fn store_png(&self, img: &egui::ColorImage) {
        let dir = std::path::PathBuf::from(&self.cfg.shot_save_dir);
        let _ = std::fs::create_dir_all(&dir);
        let stamp = platform::local_stamp();
        let mut n = 1;
        let path = loop {
            let p = dir.join(format!("{stamp}_{n}.png"));
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        let (w, h) = (img.size()[0], img.size()[1]);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for c in img.pixels() {
            rgba.extend_from_slice(&[c.r(), c.g(), c.b(), 255]);
        }
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w as u32, h as u32, rgba)
        {
            let _ = buf.save(&path);
        }
    }

    /// 把图片写到用户选的路径：按扩展名挑编码（jpg/bmp/webp/png，其余按 png）
    fn save_png_to(&self, img: &egui::ColorImage, path: &str) -> bool {
        let (w, h) = (img.size()[0], img.size()[1]);
        let lower = path.to_ascii_lowercase();
        let is_jpg = lower.ends_with(".jpg") || lower.ends_with(".jpeg");
        if is_jpg {
            // JPEG 不支持 alpha：先拼 RGB
            let mut rgb = Vec::with_capacity(w * h * 3);
            for c in img.pixels() {
                rgb.extend_from_slice(&[c.r(), c.g(), c.b()]);
            }
            let Some(buf) =
                image::ImageBuffer::<image::Rgb<u8>, Vec<u8>>::from_raw(w as u32, h as u32, rgb)
            else {
                return false;
            };
            return image::save_buffer_with_format(
                path,
                &buf,
                w as u32,
                h as u32,
                image::ColorType::Rgb8,
                image::ImageFormat::Jpeg,
            )
            .is_ok();
        }
        let mut rgba = Vec::with_capacity(w * h * 4);
        for c in img.pixels() {
            rgba.extend_from_slice(&[c.r(), c.g(), c.b(), 255]);
        }
        let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w as u32, h as u32, rgba)
        else {
            return false;
        };
        let fmt = if lower.ends_with(".bmp") {
            image::ImageFormat::Bmp
        } else if lower.ends_with(".webp") {
            image::ImageFormat::WebP
        } else {
            image::ImageFormat::Png
        };
        image::save_buffer_with_format(path, &buf, w as u32, h as u32, image::ColorType::Rgba8, fmt)
            .is_ok()
    }

    fn copy_clip(&self, img: &egui::ColorImage) {
        let (w, h) = (img.size()[0], img.size()[1]);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for c in img.pixels() {
            rgba.extend_from_slice(&[c.r(), c.g(), c.b(), c.a()]);
        }
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_image(arboard::ImageData {
                width: w,
                height: h,
                bytes: std::borrow::Cow::Owned(rgba),
            });
        }
    }

    // ---------------- 贴边 / 自动隐藏 ----------------

    fn dlog(&self, msg: &str) {
        // release 版默认不写日志；exe 同目录放一个空文件 log.flag 就打开日志，
        // 便于现场排查"界面莫名消失"这类只在用户机上出现的问题。
        let on = cfg!(debug_assertions) || log_flag();
        if !on {
            let _ = msg;
            return;
        }
        {
            use std::io::Write;
            let p = std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(|d| d.join("dock.log")))
                .unwrap_or_else(|| std::path::PathBuf::from("dock.log"));
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
            {
                let _ = writeln!(f, "{} {}", platform::local_stamp(), msg);
            }
        }
    }

    fn busy(&self) -> bool {
        self.tile_draft.is_some()
            || self.group_draft.is_some()
            || self.settings_open
            || self.drag_tile.is_some()
            || self.drag_group.is_some()
    }

    /// 拖动窗口（自己实现）+ 靠近边缘的吸附感应。每帧按光标绝对位移挪窗口，
    /// 指针进入屏幕边缘 SNAP_ZONE 内就点亮对应边并显示「松手吸附」，
    /// 松手时命中感应区就贴边、落盘 dock，并（若开了贴边隐藏）立刻收起成抓手。
    fn drag_win_tick(&mut self, ctx: &egui::Context) {
        let Some((sx, sy, wl0, wt0)) = self.win_drag else {
            return;
        };
        let Some(h) = self.hwnd else {
            self.win_drag = None;
            self.snap_hint = None;
            return;
        };
        let (cx, cy) = platform::cursor_pos();
        let down = ctx.input(|i| i.pointer.any_down());
        let (_, _, ww, wh) = platform::window_rect(h);

        if down {
            let x = wl0 + (cx - sx);
            let y = wt0 + (cy - sy);
            platform::move_window(h, x, y);
            self.snap_hint = snap_zone(x, y, ww, wh);
            self.pin_pos = None;
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }

        // 松手
        platform::release_mouse();
        self.win_drag = None;
        let (wl, wt, ww, wh) = platform::window_rect(h);
        if let Some(dock) = snap_zone(wl, wt, ww, wh) {
            let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
            let (x, y) = match dock {
                Dock::Left => (ax, wt),
                Dock::Right => (bx - ww, wt),
                Dock::Top => (wl, ay),
                Dock::Bottom => (wl, by - wh),
            };
            platform::move_window(h, x, y);
            self.dlog(&format!("snap {dock:?} -> {},{}", x, y));
            self.cfg.dock = Some(dock);
            self.cfg.pos = Some((x, y));
            self.cfg.save();
            self.saved_pos = Some((x, y));
            self.pin_pos = Some((x, y));
            self.pin_until = self.now(ctx) + 0.5;
            if self.cfg.edge_hide {
                self.retract(ctx);
            }
        } else {
            // 没贴边：清掉 dock，记住新位置（停手 0.4 秒后再落盘，避免频繁写盘）
            if self.cfg.dock.is_some() {
                self.cfg.dock = None;
            }
            self.cfg.pos = Some((wl, wt));
            self.pos_save_at = Some(self.now(ctx) + 0.4);
            self.dlog(&format!(
                "drag end -> {},{} cfg.pos={:?}",
                wl, wt, self.cfg.pos
            ));
        }
        self.snap_hint = None;
        ctx.request_repaint();
    }

    fn dock_tick(&mut self, ctx: &egui::Context) {
        if self.stage != Stage::Idle || !self.visible || self.panel_rect.is_some() {
            return;
        }
        let Some(h) = self.hwnd else { return };
        let now = self.now(ctx);
        // 弹窗/拖动期间不收起：否则一开设置窗，主面板就被判定为"鼠标离开"收成细条
        if self.busy() {
            self.last_hover = now;
        }
        let (cx, cy) = platform::cursor_pos();
        let (wl, wt, ww, wh) = platform::window_rect(h);

        if self.retracted {
            // 验收开关：只看不展开，方便在 PiP 里截图核对抓手条的尺寸与圆角
            if handle_preview() {
                return;
            }
            if now > self.expand_at
                && cx >= wl - 6
                && cx <= wl + ww + 6
                && cy >= wt - 6
                && cy <= wt + wh + 6
            {
                self.expand(ctx);
            }
            return;
        }

        // 贴边判定只看窗口自身位置。旧逻辑用"鼠标所在屏"的 work_area，鼠标挪到副屏时
        // 会跳过重算、沿用上次的 dock 值，于是离边缘很远的正常面板也被判定为贴边，
        // 鼠标一离开就收成 6px 细条 —— 这就是"主窗口时不时自己消失"的根因。
        let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
        let near = 18;
        // 按"到四条边的距离"取最小者，而不是固定优先级：面板贴在左上角时
        // 左、上两条边同时命中，旧写法永远判成 Left，于是明明顶部吸附却收起成侧边竖条。
        let dl = (wl - ax).abs();
        let dr = (bx - (wl + ww)).abs();
        let dt = (wt - ay).abs();
        let db = (by - (wt + wh)).abs();
        let cands = [
            (Dock::Left, dl),
            (Dock::Right, dr),
            (Dock::Top, dt),
            (Dock::Bottom, db),
        ];
        let best = cands
            .iter()
            .filter(|(_, d)| *d <= near)
            .min_by_key(|(_, d)| *d)
            .map(|(k, _)| *k);
        let dock = match best {
            None => None,
            Some(k) => {
                // 角上两条边贴得一样近时，沿用上一次的判定，避免在两个角之间来回跳
                let dist = |e: Dock| {
                    cands
                        .iter()
                        .find(|(c, _)| *c == e)
                        .map(|(_, d)| *d)
                        .unwrap_or(i32::MAX)
                };
                match self.cfg.dock {
                    Some(prev) if prev != k && (dist(prev) - dist(k)).abs() <= 1 => Some(prev),
                    _ => Some(k),
                }
            }
        };
        if dock != self.cfg.dock {
            self.dlog(&format!(
                "dock change {:?} -> {:?} at {},{} {}x{}",
                self.cfg.dock, dock, wl, wt, ww, wh
            ));
            self.cfg.dock = dock;
            if !self.retracted {
                self.cfg.pos = Some((wl, wt));
            }
            self.cfg.save();
        }

        let inside = cx >= wl && cx <= wl + ww && cy >= wt && cy <= wt + wh;
        // 验收开关：启动后直接收起成抓手条，不用真的把鼠标挪出去
        if handle_preview() && now > self.boot_at + 0.4 && self.cfg.dock.is_some() {
            self.retract(ctx);
            return;
        }
        if inside {
            self.last_hover = now;
        } else if self.cfg.edge_hide && dock.is_some() && !self.busy() && now > self.boot_at + 4.0 {
            // 展开后鼠标一离开主界面就立刻收起（不再等 0.9 秒）
            self.retract(ctx);
        }
    }

    /// 看门狗：面板本该显示，却被压成细条或跑到屏幕外时强行拉回来（对付"窗口莫名其妙没了"）
    fn guard_tick(&mut self, ctx: &egui::Context) {
        let Some(h) = self.hwnd else { return };
        // ① 每帧巡检任务栏样式（只纠正 EX 样式，不做隐藏/显示刷新，不会闪）
        platform::sync_taskbar_style(h);
        // ② owner 补挂（托盘窗口可能比主窗口晚一点点建好）
        if platform::owner_of(h) == std::ptr::null_mut() {
            if let Some(t) = platform::tray_hwnd() {
                platform::set_owner(h, t);
                platform::hide_from_taskbar(h);
                self.dlog("guard: owner 补挂完成");
            }
        }
        // ② 被最小化（点到任务栏按钮、Alt+Tab 之类）→ 直接还原：本程序只该在托盘里
        if platform::is_minimized(h) {
            self.dlog("guard: 发现窗口被最小化，强制还原");
            platform::set_main_visible(true);
        }
        // ③ 该显示却不可见（隐藏后没唤回、ShowWindow 失败）→ 强拉回来。
        // 启动那几帧窗口还没真正露面，等 1 秒再开始管，免得把"首帧未显示"当成故障反复 Show。
        if self.placed
            && self.visible
            && !self.retracted
            && self.stage == Stage::Idle
            && self.now(ctx) > self.boot_at + 1.0
            && !platform::is_visible_win(h)
        {
            self.dlog("guard: visible=true 但窗口不可见，强制显示");
            platform::set_main_visible(true);
        }
        if !self.visible || self.retracted || self.stage != Stage::Idle || self.win_drag.is_some() {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let (pw, ph) = self.cfg.panel_size();
        let want_w = (pw * ppp).round() as i32;
        let want_h = (ph * ppp).round() as i32;
        let (wl, wt, ww, wh) = platform::window_rect(h);
        let too_small = ww < (want_w as f32 * 0.6) as i32 || wh < (want_h as f32 * 0.6) as i32;
        let off = platform::window_visible_ratio(h) < 0.35;
        if too_small || off {
            let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
            // 用窗口"当前"位置来纠偏，不要用可能已经过期的 cfg.pos：
            // 旧写法在切分组导致面板变尺寸时会把窗口瞬移回上次落盘的位置。
            let x = wl.clamp(ax, (bx - want_w).max(ax));
            let y = wt.clamp(ay, (by - want_h).max(ay));
            self.dlog(&format!(
                "guard: rect {},{} {}x{} -> reset to {},{} {}x{} (too_small={too_small} off={off})",
                wl, wt, ww, wh, x, y, want_w, want_h
            ));
            platform::set_rect(h, x, y, want_w, want_h);
            platform::bring_topmost(h);
            self.pin_pos = Some((x, y));
            self.pin_until = self.now(ctx) + 0.6;
        }
    }

    fn retract(&mut self, ctx: &egui::Context) {
        let Some(h) = self.hwnd else { return };
        let (wl, wt, ww, wh) = platform::window_rect(h);
        self.saved_pos = Some((wl, wt));
        self.dlog(&format!(
            "retract dock={:?} from {},{} {}x{}",
            self.cfg.dock, wl, wt, ww, wh
        ));
        let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
        let ppp = ctx.pixels_per_point();
        // 收起后的抓手：靠屏幕边一条 15×40 的透明提示条，只画「⋮⋮」那样的抓手点
        let (hw, hh) = Self::handle_size();
        let thick = (hw * ppp).round().max(8.0) as i32;
        let long = (hh * ppp).round().max(16.0) as i32;
        let mid_y = wt + wh / 2 - long / 2;
        let mid_x = wl + ww / 2 - long / 2;
        // 先切到"抓手模式"再改窗口尺寸：否则改尺寸那一帧还会按面板内容去画，
        // 磁块被挤成几十像素后留下的暖色色块会一直透在抓手底下（看着就是个橙色小方块）。
        self.retracted = true;
        match self.cfg.dock {
            Some(Dock::Left) => platform::set_rect(h, ax, mid_y.clamp(ay, by - long), thick, long),
            Some(Dock::Right) => {
                platform::set_rect(h, bx - thick, mid_y.clamp(ay, by - long), thick, long)
            }
            Some(Dock::Top) => platform::set_rect(h, mid_x.clamp(ax, bx - long), ay, long, thick),
            Some(Dock::Bottom) => {
                platform::set_rect(h, mid_x.clamp(ax, bx - long), by - thick, long, thick)
            }
            None => {
                self.retracted = false;
                return;
            }
        }
        // 抓手条要矩形 + 3px 微圆角：先关掉 Win11 的窗口圆角
        platform::set_window_round_corners(h, false);
        ctx.request_repaint();
        // 立刻展开：只留一点点冷却，避免刚收起就把旁边指针又弹回来
        self.expand_at = self.now(ctx) + 0.25;
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }

    fn expand(&mut self, ctx: &egui::Context) {
        let Some(h) = self.hwnd else { return };
        let (pw, ph) = self.cfg.panel_size();
        let ppp = ctx.pixels_per_point();
        let (wp, hp) = ((pw * ppp).round() as i32, (ph * ppp).round() as i32);
        let (ax, ay, bx, by) = platform::work_area(0, 0);
        let (x, y) = match self.saved_pos {
            Some((sx, sy)) => (
                sx.clamp(ax, (bx - wp).max(ax)),
                sy.clamp(ay, (by - hp).max(ay)),
            ),
            None => match self.cfg.dock {
                Some(Dock::Right) => (bx - wp, ay),
                Some(Dock::Bottom) => (ax, by - hp),
                _ => (ax, ay),
            },
        };
        platform::set_rect(h, x, y, wp, hp);
        // 回到面板：恢复系统圆角（面板自己的圆角照旧由绘制层负责）
        platform::set_window_round_corners(h, true);
        self.dlog(&format!(
            "expand saved={:?} dock={:?} -> {},{} {}x{}",
            self.saved_pos, self.cfg.dock, x, y, wp, hp
        ));
        self.retracted = false;
        self.last_hover = self.now(ctx);
        self.pin_pos = Some((x, y));
        self.pin_until = self.now(ctx) + 0.6;
        platform::bring_topmost(h);
    }

    /// 展开后 eframe 会按旧的 viewport 尺寸重新落位，这里把位置再钉几帧
    fn pin_tick(&mut self, ctx: &egui::Context) {
        let Some((x, y)) = self.pin_pos else { return };
        if self.now(ctx) > self.pin_until || self.retracted {
            self.pin_pos = None;
            return;
        }
        if let Some(h) = self.hwnd {
            let (wl, wt, _, _) = platform::window_rect(h);
            if wl != x || wt != y {
                platform::move_window(h, x, y);
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(40));
    }

    // ---------------- 面板绘制 ----------------

    fn panel_bg(&self) -> Color32 {
        match self.cfg.bg_mode {
            BgMode::Image if self.wall.texture().is_some() => Color32::TRANSPARENT,
            _ => {
                let c = self.cfg.bg_color;
                Color32::from_rgba_unmultiplied(c[0], c[1], c[2], self.cfg.bg_alpha_val())
            }
        }
    }

    /// 壁纸铺满整个窗口 + 遮罩
    fn paint_wallpaper(&self, ui: &Ui) {
        if self.cfg.bg_mode != BgMode::Image {
            return;
        }
        let Some(tex) = self.wall.texture() else {
            return;
        };
        let full = ui.ctx().viewport_rect();
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // 背景透明度：0 = 全透明、100 = 不透明，壁纸本身也跟着淡出
        let a = self.cfg.bg_alpha_val();
        ui.painter()
            .image(tex.id(), full, uv, Color32::from_white_alpha(a));
        let m = (self.cfg.bg_mask as u32 * a as u32 / 255) as u8;
        if m > 0 {
            ui.painter()
                .rect_filled(full, 0.0, Color32::from_black_alpha(m));
        }
    }

    /// 收起后抓手条的尺寸（宽 × 长）。调试版可用环境变量 MD_HANDLE=60x120 放大看效果
    fn handle_size() -> (f32, f32) {
        #[cfg(debug_assertions)]
        {
            if let Ok(s) = std::env::var("MD_HANDLE") {
                let mut it = s.split('x');
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    if let (Ok(a), Ok(b)) = (a.trim().parse::<f32>(), b.trim().parse::<f32>()) {
                        return (a.clamp(6.0, 200.0), b.clamp(8.0, 400.0));
                    }
                }
            }
        }
        // 厚 20、长 45：左右贴边时是 宽20×高45，上下贴边时自动换成 宽45×高20
        (20.0, 45.0)
    }

    /// 收起后的抓手：3px 圆角的小矩形底 + 一排「::::」似的抓手短线（左右贴边时竖排、上下贴边时横排）
    fn draw_handle(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter();
        let vertical = rect.height() >= rect.width();
        let pal = crate::theme::pal_of(ui);
        // 底必须完全不透明：只要留一点 alpha，窗口后面的桌面/壁纸就会透上来，
        // 正好压在暖色区域时抓手中间就多一个"橙色方块"（0.8.0~0.8.2 一直是这个）。
        let fill = if pal.dark {
            Color32::from_rgb(32, 36, 42)
        } else {
            Color32::from_rgb(246, 246, 243)
        };
        p.rect_filled(rect, 3.0, fill);
        p.rect_stroke(
            rect,
            3.0,
            Stroke::new(
                1.0,
                if pal.dark {
                    Color32::from_white_alpha(70)
                } else {
                    Color32::from_black_alpha(40)
                },
            ),
            StrokeKind::Inside,
        );
        let light = if pal.dark {
            Color32::from_white_alpha(225)
        } else {
            Color32::from_black_alpha(150)
        };
        let dark = if pal.dark {
            Color32::from_black_alpha(120)
        } else {
            Color32::from_white_alpha(120)
        };
        let dash_len = 7.0f32; // 每根短线的长
        let dash_th = 1.8f32; // 短线的粗
        let gap = 3.4f32; // 线与线之间
        let span = if vertical {
            rect.height()
        } else {
            rect.width()
        };
        let n = (((span - 4.0 + gap) / (dash_th + gap)).floor() as usize).clamp(3, 12);
        let total = n as f32 * dash_th + (n as f32 - 1.0) * gap;
        let start = if vertical {
            rect.center().y - total * 0.5
        } else {
            rect.center().x - total * 0.5
        };
        for i in 0..n {
            let off = start + i as f32 * (dash_th + gap);
            let r = if vertical {
                Rect::from_min_size(
                    Pos2::new(rect.center().x - dash_len * 0.5, off),
                    Vec2::new(dash_len, dash_th),
                )
            } else {
                Rect::from_min_size(
                    Pos2::new(off, rect.center().y - dash_len * 0.5),
                    Vec2::new(dash_th, dash_len),
                )
            };
            // 先垫一层暗影，浅色壁纸上也能看清
            p.rect_filled(r.translate(Vec2::splat(0.8)), 1.0, dark);
            p.rect_filled(r, 1.0, light);
        }
    }

    fn draw_panel(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.paint_wallpaper(ui);
        // 拖动窗口只认标题行的空白区（右侧留给设置/关闭按钮；横版还要避开左上角的标签条）。
        // 这个 interact 推迟到标签条/按钮都画完之后：注册得早会在按下瞬间把事件抢走，
        // 导致磁贴右上角编辑按钮和齿轮时灵时不灵。
        let bg = ui.max_rect();
        let mut strip_right = bg.min.x;

        let mut hide = false;
        ui.horizontal(|ui| {
            // 横版：标签条提升到标题行，与右侧的设置/关闭同一高度
            if self.cfg.layout == Layout::Horizontal {
                self.draw_strip(ui, false);
                strip_right = ui.min_rect().max.x;
            }
            ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                // 关闭 → 收进托盘
                let (xr, xresp) = ui.allocate_exact_size(Vec2::new(24.0, 20.0), Sense::click());
                let xc = if xresp.hovered() {
                    Color32::from_rgb(255, 150, 150)
                } else {
                    Color32::from_white_alpha(150)
                };
                if xresp.hovered() {
                    ui.painter()
                        .circle_filled(xr.center(), 8.0, Color32::from_white_alpha(30));
                }
                let r = 4.2;
                let p = ui.painter();
                let cc = xr.center();
                p.line_segment(
                    [Pos2::new(cc.x - r, cc.y - r), Pos2::new(cc.x + r, cc.y + r)],
                    Stroke::new(1.6, xc),
                );
                p.line_segment(
                    [Pos2::new(cc.x + r, cc.y - r), Pos2::new(cc.x - r, cc.y + r)],
                    Stroke::new(1.6, xc),
                );
                if xresp.clicked() || click_in(ui, xr) {
                    hide = true;
                }
                ui.add_space(2.0);

                let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 20.0), Sense::click());
                let c = if resp.hovered() {
                    Color32::from_rgb(235, 240, 250)
                } else {
                    Color32::from_white_alpha(150)
                };
                let p = ui.painter();
                let ctr = rect.center();
                let r = 5.0;
                p.circle_stroke(ctr, r, Stroke::new(1.4, c));
                p.circle_filled(ctr, 1.6, c);
                for k in 0..8 {
                    let a = std::f32::consts::TAU * (k as f32) / 8.0;
                    let (s, co) = (a.sin(), a.cos());
                    p.line_segment(
                        [
                            Pos2::new(ctr.x + co * r, ctr.y + s * r),
                            Pos2::new(ctr.x + co * (r + 2.6), ctr.y + s * (r + 2.6)),
                        ],
                        Stroke::new(1.4, c),
                    );
                }
                if resp.clicked() || click_in(ui, rect) {
                    if !self.settings_open {
                        // 记住打开时的那一刻配置，点「关闭」要能整体回滚
                        self.settings_base = Some(self.cfg.clone());
                    }
                    self.settings_open = true;
                }

                // 主题切换按钮：放在齿轮左边，一眼能看出点它会切到哪边
                ui.add_space(2.0);
                let (trect, tresp) = ui.allocate_exact_size(Vec2::new(24.0, 20.0), Sense::click());
                if tresp.hovered() {
                    ui.painter()
                        .circle_filled(trect.center(), 8.0, Color32::from_white_alpha(30));
                }
                let tc = if tresp.hovered() {
                    Color32::from_rgb(255, 226, 150)
                } else {
                    Color32::from_white_alpha(150)
                };
                let ctr = trect.center();
                let p = ui.painter();
                if self.cfg.theme.is_dark() {
                    // 当前深色 → 画太阳（点了变浅色）
                    let r = 3.4;
                    p.circle_filled(ctr, r, tc);
                    for k in 0..8 {
                        let a = std::f32::consts::TAU * (k as f32) / 8.0;
                        let (s, co) = (a.sin(), a.cos());
                        p.line_segment(
                            [
                                Pos2::new(ctr.x + co * (r + 1.6), ctr.y + s * (r + 1.6)),
                                Pos2::new(ctr.x + co * (r + 3.4), ctr.y + s * (r + 3.4)),
                            ],
                            Stroke::new(1.5, tc),
                        );
                    }
                } else {
                    // 当前浅色 → 画月亮（点了变深色）
                    p.circle_stroke(ctr, 5.2, Stroke::new(1.5, tc));
                    p.circle_filled(Pos2::new(ctr.x + 2.6, ctr.y - 1.6), 4.6, self.panel_bg());
                }
                if tresp.clicked() || click_in(ui, trect) {
                    self.cfg.theme.toggle();
                    crate::theme::apply(&ctx, self.cfg.theme.is_dark());
                    self.applied_dark = self.cfg.theme.is_dark();
                    self.cfg.save();
                    self.dlog(&format!("theme -> {}", self.cfg.theme.label()));
                }

                // 新增磁块按钮：在主题按钮左边，和网格末尾的「+」槽同一套流程
                ui.add_space(2.0);
                let (prect, presp) = ui.allocate_exact_size(Vec2::new(24.0, 20.0), Sense::click());
                if presp.hovered() {
                    ui.painter()
                        .circle_filled(prect.center(), 8.0, Color32::from_white_alpha(30));
                }
                let pc = if presp.hovered() {
                    Color32::from_rgb(150, 240, 190)
                } else {
                    Color32::from_white_alpha(150)
                };
                let ctr = prect.center();
                let r = 4.6;
                let p = ui.painter();
                p.line_segment(
                    [Pos2::new(ctr.x - r, ctr.y), Pos2::new(ctr.x + r, ctr.y)],
                    Stroke::new(1.7, pc),
                );
                p.line_segment(
                    [Pos2::new(ctr.x, ctr.y - r), Pos2::new(ctr.x, ctr.y + r)],
                    Stroke::new(1.7, pc),
                );
                if presp.clicked() || click_in(ui, prect) {
                    self.start_add_tile();
                }
            });
        });

        // 标题行与内容之间、以及横版下标签条与磁块之间：用左右边距 pad
        // 标签条与磁块之间的横向留白固定为 MID_GAP，这样调左右边距只会让两侧边框同步增减
        let pad = self.cfg.panel_pad.clamp(0.0, 40.0);
        ui.spacing_mut().item_spacing = Vec2::new(pad, pad);
        match self.cfg.layout {
            Layout::Vertical => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = MID_GAP;
                    self.draw_strip(ui, true);
                    self.draw_grid(ui, bg.min.y);
                });
            }
            Layout::Horizontal => {
                // 标签条已经在标题行里跟设置/关闭并排画过了，这里只画磁块
                ui.spacing_mut().item_spacing.y = MID_GAP;
                self.draw_grid(ui, bg.min.y);
            }
        }

        // 标题行空白区就是拖窗口的手柄：横版从标签条右侧起，右侧 74px 留给设置/关闭
        let drag_x0 = if self.cfg.layout == Layout::Horizontal {
            (strip_right + 4.0).max(bg.min.x + 4.0)
        } else {
            bg.min.x
        };
        let drag_x1 = (bg.max.x - 108.0).max(drag_x0 + 24.0);
        let drag_rect = Rect::from_min_size(
            Pos2::new(drag_x0, bg.min.y + 4.0),
            Vec2::new(drag_x1 - drag_x0, 22.0),
        );
        let drag = ui.interact(drag_rect, ui.id().with("md_drag"), Sense::drag());
        if drag.drag_started() {
            // 不用 StartDrag：那会把控制权交给 Windows 的模态移动循环，拖动期间本程序不出帧，
            // 就画不出"靠近边缘"的吸附提示。改成自己挪窗口（抓鼠标，指针跑出窗口也不掉拖）。
            if let Some(h) = self.hwnd {
                let (cx, cy) = platform::cursor_pos();
                let (wl, wt, _, _) = platform::window_rect(h);
                self.win_drag = Some((cx, cy, wl, wt));
                platform::capture_mouse(h);
            }
        }

        // 内容超出可绘区域多少（间距调大、磁块变多时会超出）→ 交给 ui() 把窗口撑大
        let over = ui.min_rect().max - ui.max_rect().max;
        self.panel_over = Vec2::new(over.x.max(0.0), over.y.max(0.0));

        // 磁贴 / 分组的"编辑·删除"菜单：画在面板内部的浮层里，不会被窗口边界裁掉
        self.draw_menu(ui);
        self.paint_snap_hint(ui, bg);

        if hide {
            self.set_visible(&ctx, false);
        }
    }

    /// 拖动中靠近屏幕边缘时的吸附提示：对应边亮起一道半透明高亮 + 「松手吸附」字样
    fn paint_snap_hint(&self, ui: &Ui, bg: Rect) {
        let Some(dock) = self.snap_hint else { return };
        let p = ui.painter();
        let t = 5.0;
        let hi = Color32::from_rgba_unmultiplied(120, 190, 255, 150);
        let bar = match dock {
            Dock::Left => Rect::from_min_size(bg.min, Vec2::new(t, bg.height())),
            Dock::Right => {
                Rect::from_min_size(Pos2::new(bg.max.x - t, bg.min.y), Vec2::new(t, bg.height()))
            }
            Dock::Top => Rect::from_min_size(bg.min, Vec2::new(bg.width(), t)),
            Dock::Bottom => {
                Rect::from_min_size(Pos2::new(bg.min.x, bg.max.y - t), Vec2::new(bg.width(), t))
            }
        };
        p.rect_filled(bar, 2.0, hi);
        let ctr = match dock {
            Dock::Left => Pos2::new(bg.min.x + t + 54.0, bg.min.y + 16.0),
            Dock::Right => Pos2::new(bg.max.x - t - 54.0, bg.min.y + 16.0),
            Dock::Top => Pos2::new(bg.center().x, bg.min.y + 16.0),
            Dock::Bottom => Pos2::new(bg.center().x, bg.max.y - 16.0),
        };
        let txt = Rect::from_center_size(ctr, Vec2::new(84.0, 20.0));
        p.rect_filled(txt, 4.0, Color32::from_rgba_unmultiplied(20, 30, 45, 210));
        p.text(
            ctr,
            Align2::CENTER_CENTER,
            "松手吸附",
            FontId::proportional(12.0),
            Color32::from_rgb(200, 226, 255),
        );
    }

    /// 分组条：竖版在左侧、横版在上方。右键出菜单，拖动可排序。
    fn draw_strip(&mut self, ui: &mut Ui, vertical: bool) {
        let total = self.cfg.groups.len();
        let active = self.cfg.active_group;
        let mut switch_to: Option<usize> = None;
        let mut menu_for: Option<(usize, Rect)> = None;
        let mut edit_for: Option<usize> = None;
        let mut add = false;
        // (分组下标, 标签矩形)；下标 == total 表示"+"按钮
        let mut pills: Vec<(usize, Rect)> = Vec::new();
        let strip_bg = Color32::from_white_alpha(18);
        let mut dragging = self.drag_group;
        let mut ptr = ui.ctx().pointer_interact_pos();
        // 验收开关：假装正拖着第一个分组标签，指针落在标签条中段
        let preview_drag = drag_preview() && dragging.is_none() && total > 0;
        let strip_w = self.cfg.strip_w();
        let strip_h = self.cfg.strip_h();
        let fs = self.cfg.group_fs();
        let fam = family_of(&self.cfg.group_font_family);
        // 正拖着的磁块占的那块矩形：高亮和松手落点都按"磁块与标签的重叠面积"判，
        // 不再只看指针——贴着标签边一碰就亮，压住大半就一直亮着，随时松手都能丢进去
        let drag_box: Option<Rect> = match (self.drag_tile, ptr) {
            (Some(_), Some(p)) => Some(Rect::from_min_size(
                p - self.drag_grab,
                Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0)),
            )),
            _ => None,
        };

        // 标签条一次最多露几个（含"+"）：竖版 10、横版 3。超了只在这条里滚动，面板不再变长/变宽。
        let cap = self.cfg.strip_cap(vertical).max(1);
        let items = total + 1;
        let overflow = items > cap;
        let shown = items.min(cap);
        let max_start = items.saturating_sub(shown);
        let mut start = self.strip_start.min(max_start);
        // 只在"选中的分组变了"时把它滚进可见范围；手动翻页时不跟选中项打架
        if active != self.strip_active {
            self.strip_active = active;
            if active < start {
                start = active;
            } else if active >= start + shown {
                start = (active + 1).saturating_sub(shown);
            }
        }
        start = start.min(max_start);
        self.strip_start = start;

        if vertical {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = STRIP_GAP;
                // 上翻箭头
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ARROW), Sense::click());
                    let can = start > 0;
                    paint_arrow(ui.painter(), r, true, true, can);
                    if resp.clicked() && can {
                        self.strip_start = start.saturating_sub(shown);
                    }
                }
                for k in start..(start + shown) {
                    if k == total {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ADD_V), Sense::click());
                        ui.painter().rect_filled(rect, 5.0, strip_bg);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "+",
                            FontId::proportional(15.0),
                            Color32::from_rgb(200, 210, 230),
                        );
                        if resp.clicked() {
                            add = true;
                        }
                        continue;
                    }
                    let i = k;
                    let name: String = self.cfg.groups[i]
                        .name
                        .chars()
                        .take(GROUP_NAME_MAX)
                        .collect();
                    let g = &self.cfg.groups[i];
                    let gcolor = g.fg;
                    let tag = g.tag_bg;
                    let chars: Vec<char> = name.chars().collect();
                    let h = self.cfg.pill_h(g);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, h), Sense::click_and_drag());
                    pills.push((i, rect));
                    let is_on = i == active;
                    let hover = resp.hovered();
                    let is_src = dragging == Some(i) && ptr.is_some();
                    if is_src {
                        // 被拎起来的那一个：原位只留空槽，实体在 Foreground 层跟手
                        let p = ui.painter();
                        p.rect_filled(rect, 5.0, Color32::from_white_alpha(8));
                        p.rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(1.0, Color32::from_white_alpha(80)),
                            StrokeKind::Inside,
                        );
                    } else {
                        let bg = pill_bg(tag, is_on, hover, false);
                        paint_pill_v(
                            ui.painter(),
                            rect,
                            &chars,
                            gcolor,
                            fs,
                            fam.clone(),
                            is_on,
                            hover,
                            bg,
                        );
                    }
                    if dragging.is_some() {
                        if let Some(q) = ptr {
                            if rect.contains(q) && !is_src {
                                ui.painter().rect_stroke(
                                    rect.expand(1.0),
                                    6.0,
                                    Stroke::new(2.0, Color32::from_rgb(255, 214, 102)),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    // 磁块拖到标签上的高亮统一在下面按重叠面积画，这一分支只保留分组自身拖动的金框
                    if resp.clicked() && self.tile_menu.is_none() && self.group_menu.is_none() {
                        switch_to = Some(i);
                    }
                    if resp.secondary_clicked() {
                        let p = resp.interact_pointer_pos().unwrap_or(rect.center());
                        menu_for = Some((i, Rect::from_min_size(p, Vec2::ZERO)));
                    }
                    if resp.double_clicked() {
                        edit_for = Some(i);
                    }
                    if resp.drag_started() {
                        self.drag_group = Some(i);
                        if let Some(p) = ui.ctx().pointer_interact_pos() {
                            self.drag_grab = p - rect.min;
                        }
                    }
                }
                // 下翻箭头
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ARROW), Sense::click());
                    let can = start < max_start;
                    paint_arrow(ui.painter(), r, true, false, can);
                    if resp.clicked() && can {
                        self.strip_start = (start + shown).min(max_start);
                    }
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = STRIP_GAP;
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(STRIP_ARROW, strip_h), Sense::click());
                    paint_arrow(ui.painter(), r, false, true, start > 0);
                    if resp.clicked() && start > 0 {
                        self.strip_start = start.saturating_sub(shown);
                    }
                }
                for k in start..(start + shown) {
                    if k == total {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(STRIP_ADD_H, strip_h), Sense::click());
                        ui.painter().rect_filled(rect, 5.0, strip_bg);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "+",
                            FontId::proportional(15.0),
                            Color32::from_rgb(200, 210, 230),
                        );
                        if resp.clicked() {
                            add = true;
                        }
                        continue;
                    }
                    let i = k;
                    let name: String = self.cfg.groups[i]
                        .name
                        .chars()
                        .take(GROUP_NAME_MAX)
                        .collect();
                    let g = &self.cfg.groups[i];
                    let gcolor = g.fg;
                    let tag = g.tag_bg;
                    let w = self.cfg.pill_w(g);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(w, strip_h), Sense::click_and_drag());
                    pills.push((i, rect));
                    let is_on = i == active;
                    let hover = resp.hovered();
                    let is_src = dragging == Some(i) && ptr.is_some();
                    if is_src {
                        let p = ui.painter();
                        p.rect_filled(rect, 5.0, Color32::from_white_alpha(8));
                        p.rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(1.0, Color32::from_white_alpha(80)),
                            StrokeKind::Inside,
                        );
                    } else {
                        let bg = pill_bg(tag, is_on, hover, false);
                        paint_pill_h(
                            ui.painter(),
                            rect,
                            &name,
                            gcolor,
                            fs,
                            fam.clone(),
                            is_on,
                            hover,
                            bg,
                        );
                    }
                    if dragging.is_some() {
                        if let Some(q) = ptr {
                            if rect.contains(q) && !is_src {
                                ui.painter().rect_stroke(
                                    rect.expand(1.0),
                                    6.0,
                                    Stroke::new(2.0, Color32::from_rgb(255, 214, 102)),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    // 磁块拖到标签上的高亮统一在下面按重叠面积画，这一分支只保留分组自身拖动的金框
                    if resp.clicked() && self.tile_menu.is_none() && self.group_menu.is_none() {
                        switch_to = Some(i);
                    }
                    if resp.secondary_clicked() {
                        let p = resp.interact_pointer_pos().unwrap_or(rect.center());
                        menu_for = Some((i, Rect::from_min_size(p, Vec2::ZERO)));
                    }
                    if resp.double_clicked() {
                        edit_for = Some(i);
                    }
                    if resp.drag_started() {
                        self.drag_group = Some(i);
                        if let Some(p) = ui.ctx().pointer_interact_pos() {
                            self.drag_grab = p - rect.min;
                        }
                    }
                }
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(STRIP_ARROW, strip_h), Sense::click());
                    paint_arrow(ui.painter(), r, false, false, start < max_start);
                    if resp.clicked() && start < max_start {
                        self.strip_start = (start + shown).min(max_start);
                    }
                }
            });
        }

        // 验收开关：标签位置要画完才知道，这里再补上"假装在拖"的指针位置
        if preview_drag {
            if let Some((i, r)) = pills.first().copied() {
                dragging = Some(i);
                ptr = Some(if vertical {
                    Pos2::new(r.center().x, r.min.y + r.height() * 1.8)
                } else {
                    Pos2::new(r.max.x + r.width() * 1.9, r.center().y)
                });
            }
        }

        // 拖动中的分组标签：被拎起来的那一块在最上层跟手（横版沿横轴、竖版沿纵轴），
        // 位置由指针决定，松手时的落点仍按 pills 判。
        if let (Some(from), Some(p)) = (dragging, ptr) {
            if ui.ctx().input(|i| i.pointer.any_down()) || drag_preview() {
                if let Some(orig) = pills.iter().find(|(i, _)| *i == from).map(|(_, r)| *r) {
                    if let Some(g) = self.cfg.groups.get(from) {
                        let name: String = g.name.chars().take(GROUP_NAME_MAX).collect();
                        let gcolor = g.fg;
                        let bg = pill_bg(g.tag_bg, true, true, true);
                        let ghost = if vertical {
                            Rect::from_min_size(
                                Pos2::new(orig.min.x, p.y - self.drag_grab.y),
                                orig.size(),
                            )
                        } else {
                            Rect::from_min_size(
                                Pos2::new(p.x - self.drag_grab.x, orig.min.y),
                                orig.size(),
                            )
                        };
                        let layer =
                            egui::LayerId::new(egui::Order::Foreground, ui.id().with("pill_ghost"));
                        let gp = ui.ctx().layer_painter(layer);
                        crate::tilefx::paint_lift_shadow(&gp, ghost, 6.0, 0.85);
                        if vertical {
                            let chars: Vec<char> = name.chars().collect();
                            paint_pill_v(
                                &gp,
                                ghost,
                                &chars,
                                gcolor,
                                fs,
                                fam.clone(),
                                true,
                                true,
                                bg,
                            );
                        } else {
                            paint_pill_h(
                                &gp,
                                ghost,
                                &name,
                                gcolor,
                                fs,
                                fam.clone(),
                                true,
                                true,
                                bg,
                            );
                        }
                    }
                }
            }
        }

        // 滚轮在标签条上滚：直接翻窗口，不必去点小箭头
        if overflow && self.drag_group.is_none() {
            let strip_rect = ui.min_rect();
            if let Some(p) = ptr {
                if strip_rect.contains(p) {
                    let dy = ui.ctx().input(|i| i.smooth_scroll_delta.y);
                    if dy.abs() > 0.5 {
                        let next = if dy < 0.0 {
                            start + 1
                        } else {
                            start.saturating_sub(1)
                        };
                        self.strip_start = next.min(max_start);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        // 拖动排序：松手时看落在哪个分组上
        if let Some(from) = self.drag_group {
            if ui.ctx().input(|i| i.pointer.any_released()) {
                let to =
                    ptr.and_then(|p| pills.iter().find(|(_, r)| r.contains(p)).map(|(i, _)| *i));
                if let Some(to) = to {
                    if to != from && to < total {
                        let g = self.cfg.groups.remove(from);
                        self.cfg.groups.insert(to, g);
                        self.cfg.active_group = to;
                        self.cfg.save();
                    }
                }
                self.drag_group = None;
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        // 记下这一帧各标签的位置：磁块拖过来松手时按它判落点
        self.strip_pills = pills.clone();

        // 磁块被拎着时：按"磁块矩形与标签矩形"的重叠面积选目标，重叠最多的那条整条亮起。
        // 只要真碰上一点（重叠 > 1px²）就亮；压住大半后自然是这条赢，一直亮着；松手就归到它。
        // 验收开关 drag-preview.flag：没有真拖动时，假装磁块正压在第 2 条标签上，方便截图核对高亮
        self.strip_drop = None;
        let drop_box: Option<Rect> = drag_box.or_else(|| {
            if drag_preview() && self.strip_pills.len() > 1 {
                self.strip_pills.get(1).map(|(_, r)| {
                    Rect::from_center_size(
                        r.center(),
                        Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0)),
                    )
                })
            } else {
                None
            }
        });
        if let Some(dr) = drop_box {
            let mut best: Option<(usize, f32)> = None;
            for (i, r) in self.strip_pills.iter() {
                let it = r.intersect(dr);
                if it.is_positive() {
                    let ratio = it.area() / r.area().max(1.0);
                    if best.map(|(_, b)| ratio > b).unwrap_or(true) {
                        best = Some((*i, ratio));
                    }
                }
            }
            if let Some((i, _)) = best {
                // 不设比例闸门：碰到就亮，避免"已经压上去了却没反应"
                self.strip_drop = Some(i);
            }
            if let Some(i) = self.strip_drop {
                if let Some(r) = self
                    .strip_pills
                    .iter()
                    .find(|(k, _)| *k == i)
                    .map(|(_, r)| *r)
                {
                    let p = ui.painter();
                    // 淡淡一层光晕 + 贴边亮绿框：不盖住标签文字，又能一眼看出"松手就丢这里"
                    p.rect_filled(
                        r.expand(3.0),
                        8.0,
                        Color32::from_rgba_unmultiplied(120, 240, 180, 46),
                    );
                    p.rect_stroke(
                        r.expand(2.5),
                        7.0,
                        Stroke::new(3.0, Color32::from_rgb(150, 255, 190)),
                        StrokeKind::Middle,
                    );
                }
            }
        }

        if let Some((i, r)) = menu_for {
            self.cfg.active_group = i;
            self.group_menu = Some((i, r));
            self.tile_menu = None;
            self.menu_at = ui.ctx().input(|i| i.time);
        }
        if let Some(i) = switch_to {
            if self.cfg.active_group != i {
                self.cfg.active_group = i;
                self.cfg.save();
            }
        }
        if add {
            let n = self.cfg.groups.len() + 1;
            let g = self.cfg.new_group(n);
            self.cfg.groups.push(g);
            self.cfg.active_group = self.cfg.groups.len() - 1;
            self.cfg.fixup();
            self.cfg.save();
            // 新分组在末尾，滚到能看见它的位置
            self.strip_start = usize::MAX;
        }
        // 双击分组标签：直接打开编辑分组
        if let Some(i) = edit_for {
            if self.tile_menu.is_none() && self.group_menu.is_none() {
                if let Some(g) = self.cfg.groups.get(i) {
                    self.group_draft = Some(GroupDraft::new(i, g));
                }
                if self.cfg.active_group != i {
                    self.cfg.active_group = i;
                    self.cfg.save();
                }
            }
        }
    }

    /// 画一块磁块（底板 + 动效 + 居中文字），返回实际画出来的视觉矩形。
    /// 网格里的常驻块、拖动时跟手的幽灵块都走这一条路，保证长得一模一样。
    fn paint_tile_at(
        &self,
        p: &egui::Painter,
        base: Rect,
        t: &Tile,
        fx: crate::config::HoverFx,
        tf: f32,
        ptr: Option<Pos2>,
    ) -> Rect {
        let label = if t.label.trim().is_empty() {
            auto_label(&t.action)
        } else {
            t.label.clone()
        };
        let label: String = label.chars().take(TILE_NAME_MAX).collect();
        let global_a = self.cfg.tile_alpha as f32 / 255.0;
        let a = (t.bg[3] as f32 * global_a).round().clamp(0.0, 255.0) as u8;
        let bg = Color32::from_rgba_unmultiplied(t.bg[0], t.bg[1], t.bg[2], a);
        let fa = (t.fg[3] as f32).round().clamp(0.0, 255.0) as u8;
        let fg = Color32::from_rgba_unmultiplied(t.fg[0], t.fg[1], t.fg[2], fa);
        let vis = crate::tilefx::visual_rect(base, fx, tf);
        crate::tilefx::paint_tile(p, base, vis, self.cfg.tile_radius, bg, fx, tf, ptr);
        let fam = family_of(&self.cfg.font_family);
        let tsize = fit_text_size(p, vis, &label, self.cfg.font_size, &fam);
        let shadow = if self.cfg.font_shadow {
            Some(Color32::from_black_alpha(130))
        } else {
            None
        };
        paint_centered(p, vis, &label, tsize, fam, fg, self.cfg.font_bold, shadow);
        vis
    }

    /// 新增磁块：只开设置窗 + 在网格末尾画一块"预览磁块"，配置里什么都不加；
    /// 点「保存」才真正落地，点「取消」预览块直接消失。标题栏的「＋」和网格里的「+」槽都走这里。
    fn start_add_tile(&mut self) {
        let count = self.cfg.group().map(|g| g.tiles.len()).unwrap_or(0);
        let nt = self.cfg.new_tile();
        let gi = self.cfg.active_group;
        self.tile_draft = Some(TileDraft::new(count, &nt, true, gi));
    }

    fn draw_grid(&mut self, ui: &mut Ui, content_top: f32) {
        let cols = self.cfg.grid_cols();
        let rows = self.cfg.grid_rows();
        let view_cols = self.cfg.view_cols();
        let view_rows = self.cfg.view_rows();
        let gap = self.cfg.tile_gap.clamp(0.0, 40.0);
        let size = Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0));
        let count = self.cfg.group().map(|g| g.tiles.len()).unwrap_or(0);
        // 新建磁块还没保存时，网格末尾先画一块"预览磁块"（不写进配置）；
        // 分类选的是别的分组时不画，免得预览落在当前分组、保存后却跑到别处
        let preview: Option<Tile> = match &self.tile_draft {
            Some(d) if d.is_new && d.group == self.cfg.active_group => Some(d.apply()),
            _ => None,
        };
        let total = count + usize::from(preview.is_some());
        let mut slots: Vec<Rect> = Vec::new();
        let mut run: Option<usize> = None;
        let mut menu: Option<(usize, Rect)> = None;
        let mut add = false;
        // 菜单开着的时候，磁贴本身的点击一律不响应，避免"点菜单顺带把磁贴跑了"
        let menu_busy = self.tile_menu.is_some() || self.group_menu.is_some();
        let mut ptr = ui.ctx().pointer_interact_pos();
        let mut dragging = self.drag_tile;
        // 验收开关：假装正在拖着第一块（指针放在面板中间偏右），好截图看效果
        if drag_preview() && dragging.is_none() && count > 0 {
            dragging = Some(0);
            let m = ui.max_rect();
            ptr = Some(Pos2::new(
                m.center().x + size.x * 0.55,
                m.center().y - size.y * 0.1,
            ));
        }
        let mut hover_tip: Option<(usize, Rect)> = None;

        // 可视区（一屏最多 10 行 / 10 列）与内容区（实际行×列）分开算：
        // 内容超出就在可视区里滚动，面板本身永远只按可视区大小长，磁块不会被panel边缘截断。
        let view = Vec2::new(
            view_cols as f32 * size.x + (view_cols - 1) as f32 * gap,
            view_rows as f32 * size.y + (view_rows - 1) as f32 * gap,
        );
        let content = Vec2::new(
            cols as f32 * size.x + (cols - 1) as f32 * gap,
            rows as f32 * size.y + (rows - 1) as f32 * gap,
        );
        let max_scroll = Vec2::new((content.x - view.x).max(0.0), (content.y - view.y).max(0.0));
        self.grid_scroll.x = self.grid_scroll.x.clamp(0.0, max_scroll.x);
        self.grid_scroll.y = self.grid_scroll.y.clamp(0.0, max_scroll.y);
        let origin = ui.cursor().min;
        // 实测"面板顶 → 网格顶"的偏移：面板顶 = 内容区顶 - 上内边距(VPAD)
        {
            let off = origin.y - (content_top - crate::config::VPAD);
            if off.is_finite() && off >= 0.0 {
                self.grid_off = off;
            }
        }

        if let Some(seek) = self.grid_seek {
            self.grid_scroll = seek;
        }
        let mut sa = egui::ScrollArea::both()
            .id_salt("tile_grid")
            .max_width(view.x)
            .max_height(view.y)
            .auto_shrink([false, false])
            // 自绘那条可变色滚动条，egui 自带的关掉，免得两条叠在一起
            .scroll_bar_visibility(egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(egui::containers::scroll_area::ScrollSource {
                // 拖动磁块排序要吃掉指针拖动，所以滚动区自己不接管拖拽
                drag: egui::containers::scroll_area::DragScroll::Never,
                mouse_wheel: true,
                scroll_bar: false,
            });
        if let Some(seek) = self.grid_seek {
            sa = sa
                .horizontal_scroll_offset(seek.x)
                .vertical_scroll_offset(seek.y);
        }
        // 套一个尺寸正好等于可视区（最多 10 行 × 10 列）的容器：
        // ScrollArea 的可用宽高被锁死，不会因为外层多一点空间就露出半列/半行磁块。
        let out = ui
            .allocate_ui_with_layout(view, UiLayout::top_down(Align::Min), |ui| {
                let inner = sa.show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                        for _r in 0..rows {
                            ui.horizontal(|ui| {
                                for _c in 0..cols {
                                    let idx = slots.len();
                                    let (rect, resp) =
                                        ui.allocate_exact_size(size, Sense::click_and_drag());
                                    slots.push(rect);
                                    if idx < total {
                                        let is_prev = idx >= count;
                                        let t = if is_prev {
                                            preview.clone().unwrap()
                                        } else {
                                            self.cfg.group().unwrap().tiles[idx].clone()
                                        };
                                        // 字号 / 字体 / 粗体统一走全局设置，磁块不再单独设置
                                        let fx = self.cfg.hover_fx;
                                        let held = resp.hovered() || resp.dragged();
                                        // 被拎走的那块在原位只留一个虚线空位，实体跟着指针走
                                        let is_src = dragging == Some(idx) && ptr.is_some();
                                        let fx_t = if fx == crate::config::HoverFx::None {
                                            0.0
                                        } else if fx_preview() {
                                            1.0
                                        } else {
                                            ui.ctx().animate_bool_with_time(
                                                ui.id().with(("tile_fx", idx)),
                                                held && !is_src,
                                                0.12,
                                            )
                                        };
                                        let vis = if is_src {
                                            let p = ui.painter();
                                            p.rect_filled(
                                                rect,
                                                self.cfg.tile_radius,
                                                Color32::from_black_alpha(45),
                                            );
                                            p.rect_stroke(
                                                rect,
                                                self.cfg.tile_radius,
                                                Stroke::new(1.2, Color32::from_white_alpha(120)),
                                                StrokeKind::Inside,
                                            );
                                            rect
                                        } else {
                                            self.paint_tile_at(
                                                ui.painter(),
                                                rect,
                                                &t,
                                                fx,
                                                fx_t,
                                                ui.ctx().pointer_hover_pos(),
                                            )
                                        };
                                        // 右上角"⋯"编辑入口（热区 34px，用户反馈原来太小），跟着视觉矩形一起浮
                                        let btn = Rect::from_center_size(
                                            Pos2::new(vis.max.x - 17.0, vis.min.y + 17.0),
                                            Vec2::splat(34.0),
                                        );
                                        if is_prev {
                                            // 预览磁块（弹窗还没保存）：虚框示意，不做任何交互
                                            ui.painter().rect_stroke(
                                                vis,
                                                self.cfg.tile_radius,
                                                Stroke::new(1.4, Color32::from_white_alpha(120)),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                Pos2::new(vis.center().x, vis.max.y - 9.0),
                                                Align2::CENTER_CENTER,
                                                "预览",
                                                FontId::proportional(10.0),
                                                Color32::from_white_alpha(150),
                                            );
                                        } else if resp.hovered() || resp.dragged() {
                                            let p = ui.painter();
                                            p.circle_filled(
                                                btn.center(),
                                                12.0,
                                                Color32::from_black_alpha(120),
                                            );
                                            p.circle_stroke(
                                                btn.center(),
                                                12.0,
                                                Stroke::new(1.0, Color32::from_white_alpha(110)),
                                            );
                                            dots3(p, btn.center());
                                        }
                                        if !is_prev && resp.clicked() && !menu_busy {
                                            let p = resp
                                                .interact_pointer_pos()
                                                .unwrap_or(rect.center());
                                            if btn.contains(p) {
                                                menu = Some((
                                                    idx,
                                                    Rect::from_min_size(btn.center(), Vec2::ZERO),
                                                ));
                                            } else {
                                                run = Some(idx);
                                            }
                                        }
                                        if !is_prev && resp.secondary_clicked() {
                                            let p = resp
                                                .interact_pointer_pos()
                                                .unwrap_or(rect.center());
                                            menu = Some((idx, Rect::from_min_size(p, Vec2::ZERO)));
                                        }
                                        if !is_prev && resp.drag_started() {
                                            self.drag_tile = Some(idx);
                                            if let Some(p) = ui.ctx().pointer_interact_pos() {
                                                self.drag_grab = p - rect.min;
                                            }
                                        }
                                        if !is_prev && resp.hovered() && !resp.dragged() {
                                            hover_tip = Some((idx, rect));
                                        }
                                        if !is_prev && dragging.is_some() {
                                            if let Some(p) = ptr {
                                                if rect.contains(p) {
                                                    ui.painter().rect_stroke(
                                                        rect,
                                                        self.cfg.tile_radius,
                                                        Stroke::new(
                                                            2.0,
                                                            Color32::from_rgb(255, 214, 102),
                                                        ),
                                                        StrokeKind::Inside,
                                                    );
                                                }
                                            }
                                        }
                                    } else if idx == total {
                                        ui.painter().rect_stroke(
                                            rect,
                                            self.cfg.tile_radius,
                                            Stroke::new(1.2, Color32::from_white_alpha(70)),
                                            StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            "+",
                                            FontId::proportional(24.0),
                                            Color32::from_white_alpha(160),
                                        );
                                        if resp.clicked() && !menu_busy {
                                            add = true;
                                        }
                                    }
                                }
                            });
                        }
                    });
                });
                inner
            })
            .inner;

        // 滚轮/滚动区自己算出的偏移量回写；拖动滚动条期间以拖动目标为准，偏离超过阈值就继续喂
        let landed = Vec2::new(
            out.state.offset().x.clamp(0.0, max_scroll.x),
            out.state.offset().y.clamp(0.0, max_scroll.y),
        );
        match self.grid_seek {
            Some(seek) if (landed - seek).length() < 1.5 => {
                self.grid_scroll = landed;
                self.grid_seek = None;
            }
            Some(seek) => self.grid_scroll = seek,
            None => self.grid_scroll = landed,
        }

        // 自绘滚动条：细、会缓慢变色，鼠标靠近/拖动时变宽
        let pad = self.cfg.panel_pad.clamp(0.0, 40.0);
        self.draw_grid_bars(ui, origin, view, content, max_scroll, pad);

        // 备注提示：画在面板内部的浮层（egui 自带 tooltip 会被窗口边界裁掉）
        if let Some((i, r)) = hover_tip {
            if self.tile_menu.is_none() && self.group_menu.is_none() {
                if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(i)) {
                    if t.show_remark && !t.remark.trim().is_empty() {
                        let tip = t.remark.clone();
                        draw_tip(ui, r, &tip);
                    }
                }
            }
        }

        // 拖动中的磁块：实体跟着指针走、画在最上层，并叠一层更浓的"拎起来"投影。
        // 原位由上面的 is_src 分支留虚线空位，这里只负责那只会跑的块。
        if let (Some(from), Some(p)) = (dragging, ptr) {
            if ui.ctx().input(|i| i.pointer.any_down()) || drag_preview() {
                if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(from)).cloned() {
                    let fx = self.cfg.hover_fx;
                    let base = Rect::from_min_size(p - self.drag_grab, size);
                    let vis = crate::tilefx::visual_rect(base, fx, 1.0);
                    let layer =
                        egui::LayerId::new(egui::Order::Foreground, ui.id().with("tile_ghost"));
                    let gp = ui.ctx().layer_painter(layer);
                    crate::tilefx::paint_lift_shadow(&gp, vis, self.cfg.tile_radius, 1.0);
                    self.paint_tile_at(&gp, base, &t, fx, 1.0, Some(p));
                }
            }
        }

        // 拖动排序：松手时落到指针所在格
        if let Some(from) = self.drag_tile {
            if ui.ctx().input(|i| i.pointer.any_released()) {
                // 落在分组标签上 = 改归属（高亮的那条就是目标，标签由 draw_strip 画在前面）
                let over_pill = self.strip_drop;
                if let Some(gi) = over_pill.filter(|gi| *gi != self.cfg.active_group) {
                    let ai = self.cfg.active_group;
                    let ok = gi < self.cfg.groups.len()
                        && ai < self.cfg.groups.len()
                        && from < self.cfg.groups[ai].tiles.len();
                    if ok {
                        let t = self.cfg.groups[ai].tiles.remove(from);
                        self.cfg.groups[gi].tiles.push(t);
                        self.cfg.fixup();
                        self.cfg.save();
                        self.strip_active = self.cfg.active_group;
                    }
                } else if let Some(to) = ptr.and_then(|p| slots.iter().position(|r| r.contains(p)))
                {
                    let to = to.min(count);
                    if to != from {
                        if let Some(g) = self.cfg.group_mut() {
                            if from < g.tiles.len() {
                                let t = g.tiles.remove(from);
                                let at = to.min(g.tiles.len());
                                g.tiles.insert(at, t);
                            }
                        }
                        self.cfg.save();
                    }
                }
                self.drag_tile = None;
                self.strip_drop = None;
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        if let Some(i) = run {
            let tile = self.cfg.group().unwrap().tiles[i].clone();
            if let Err(e) = crate::actions::run_tile(&tile) {
                let t = ui.ctx().input(|i| i.time);
                self.msg = Some((e, t));
            }
        }
        if let Some(m) = menu {
            self.tile_menu = Some(m);
            self.group_menu = None;
            self.menu_at = ui.ctx().input(|i| i.time);
        }
        if add {
            self.start_add_tile();
        }
    }

    /// 自绘网格滚动条：竖条贴在网格右侧、横条贴在网格下方（都在面板为它预留的窄通道里）。
    /// 平时 4px 细条、色相缓慢循环；鼠标靠近变 7px、按住拖动变 8px，拖动/滚动都能改`self.grid_scroll`。
    fn draw_grid_bars(
        &mut self,
        ui: &mut Ui,
        origin: Pos2,
        view: Vec2,
        content: Vec2,
        max_scroll: Vec2,
        pad: f32,
    ) {
        let need_v = max_scroll.y > 0.5;
        let need_h = max_scroll.x > 0.5;
        if !need_v && !need_h {
            return;
        }
        // 滚动条不贴边：放在"磁块外沿 → 面板边框"之间的正中间
        let lane = GRID_BAR + pad.max(0.0);
        let t = ui.input(|i| i.time) as f32;
        let hue = (t * 0.08) % 1.0;
        let idle = Color32::from(egui::ecolor::Hsva::new(hue, 0.50, 0.95, 0.55));
        let hot = Color32::from(egui::ecolor::Hsva::new(hue, 0.62, 1.0, 0.95));
        let track_c = Color32::from_white_alpha(26);

        if need_v {
            let hit = Rect::from_min_size(
                Pos2::new(origin.x + view.x, origin.y),
                Vec2::new(lane, view.y),
            );
            let resp = ui.interact(hit, ui.id().with("grid_vbar"), Sense::click_and_drag());
            let w = if resp.dragged() {
                8.0
            } else if resp.hovered() {
                7.0
            } else {
                4.0
            };
            let cx = hit.center().x;
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(cx - 2.0, origin.y),
                    Pos2::new(cx + 2.0, origin.y + view.y),
                ),
                2.0,
                track_c,
            );
            let span = (view.y - 0.0).max(1.0);
            let (off, maxs) = (
                self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                max_scroll.y,
            );
            let len = ((span / content.y) * span).clamp(24.0, span);
            let y = origin.y + (off / maxs) * (span - len);
            let hr =
                Rect::from_min_max(Pos2::new(cx - w * 0.5, y), Pos2::new(cx + w * 0.5, y + len));
            p.rect_filled(
                hr,
                w * 0.5,
                if resp.hovered() || resp.dragged() {
                    hot
                } else {
                    idle
                },
            );
            if resp.dragged() {
                let d = resp.drag_delta().y;
                let travel = (span - len).max(1.0);
                self.grid_seek = Some(Vec2::new(
                    self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                    (off + d / travel * maxs).clamp(0.0, maxs),
                ));
                ui.ctx().request_repaint();
            } else if resp.clicked() {
                if let Some(q) = resp.interact_pointer_pos() {
                    let frac =
                        ((q.y - origin.y - len * 0.5) / (span - len).max(1.0)).clamp(0.0, 1.0);
                    self.grid_seek = Some(Vec2::new(
                        self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                        frac * maxs,
                    ));
                }
            }
        }

        if need_h {
            let hit = Rect::from_min_size(
                Pos2::new(origin.x, origin.y + view.y),
                Vec2::new(view.x, lane),
            );
            let resp = ui.interact(hit, ui.id().with("grid_hbar"), Sense::click_and_drag());
            let w = if resp.dragged() {
                8.0
            } else if resp.hovered() {
                7.0
            } else {
                4.0
            };
            let cy = hit.center().y;
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(origin.x, cy - 2.0),
                    Pos2::new(origin.x + view.x, cy + 2.0),
                ),
                2.0,
                track_c,
            );
            let span = view.x.max(1.0);
            let (off, maxs) = (
                self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                max_scroll.x,
            );
            let len = ((span / content.x) * span).clamp(24.0, span);
            let x = origin.x + (off / maxs) * (span - len);
            let hr =
                Rect::from_min_max(Pos2::new(x, cy - w * 0.5), Pos2::new(x + len, cy + w * 0.5));
            p.rect_filled(
                hr,
                w * 0.5,
                if resp.hovered() || resp.dragged() {
                    hot
                } else {
                    idle
                },
            );
            if resp.dragged() {
                let d = resp.drag_delta().x;
                let travel = (span - len).max(1.0);
                self.grid_seek = Some(Vec2::new(
                    (off + d / travel * maxs).clamp(0.0, maxs),
                    self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                ));
                ui.ctx().request_repaint();
            } else if resp.clicked() {
                if let Some(q) = resp.interact_pointer_pos() {
                    let frac =
                        ((q.x - origin.x - len * 0.5) / (span - len).max(1.0)).clamp(0.0, 1.0);
                    self.grid_seek = Some(Vec2::new(
                        frac * maxs,
                        self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                    ));
                }
            }
        }

        // 滚动条可见时让色相继续走
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(120));
    }

    // ---------------- 弹窗 ----------------

    /// 磁块 / 分组的"编辑·删除"浮层菜单，直接画在面板窗口内，避免被窗口边界裁剪。
    fn draw_menu(&mut self, ui: &mut Ui) {
        let tile = self.tile_menu;
        let group = self.group_menu;
        let (anchor, labels, is_tile) = if let Some((_, a)) = tile {
            (a, ["编辑磁块", "删除磁块"], true)
        } else if let Some((_, a)) = group {
            (a, ["编辑分组", "删除分组"], false)
        } else {
            return;
        };

        let ctx = ui.ctx().clone();
        // 各种"关不掉"的兜底：Esc / 点到菜单外 / 菜单活了太久
        let pass_guard = ctx.input(|i| i.time) - self.menu_at > 0.12;
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let clicking = ctx.input(|i| i.pointer.any_pressed());
        let ptr = ctx.pointer_interact_pos();

        let panel = ui.max_rect();
        let w = 104.0;
        let row_h = 29.0;
        let pad = 5.0;
        let h = row_h * 2.0 + pad * 2.0;

        let mut x = anchor.min.x;
        let mut y = anchor.max.y + 2.0;
        if y + h > panel.max.y - 2.0 {
            y = anchor.min.y - 2.0 - h;
        }
        x = x.clamp(
            panel.min.x + 2.0,
            (panel.max.x - w - 2.0).max(panel.min.x + 2.0),
        );
        y = y.clamp(
            panel.min.y + 2.0,
            (panel.max.y - h - 2.0).max(panel.min.y + 2.0),
        );
        let box_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));

        let p = ui.painter();
        let pal = crate::theme::pal_of(ui);
        p.rect_filled(
            box_rect.translate(Vec2::new(0.0, 2.0)),
            8.0,
            Color32::from_black_alpha(if pal.dark { 90 } else { 26 }),
        );
        p.rect_filled(box_rect, 8.0, pal.card);
        p.rect_stroke(
            box_rect,
            8.0,
            Stroke::new(1.0, pal.line),
            StrokeKind::Inside,
        );

        let mut act: Option<u8> = None;
        for (k, label) in labels.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(x + pad, y + pad + row_h * k as f32),
                Vec2::new(w - pad * 2.0, row_h),
            );
            let rr = ui.interact(r, ui.id().with(("md_menu_row", k)), Sense::click());
            if rr.hovered() {
                ui.painter().rect_filled(r, 5.0, pal.hover);
            }
            let color = if k == 1 { pal.danger } else { pal.text };
            ui.painter().text(
                Pos2::new(r.min.x + 9.0, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(13.0),
                color,
            );
            if rr.clicked() && pass_guard {
                act = Some(k as u8);
            }
        }

        let clicked_out =
            clicking && pass_guard && !ptr.map(|pt| box_rect.contains(pt)).unwrap_or(false);
        if act.is_none() && (clicked_out || esc) {
            self.tile_menu = None;
            self.group_menu = None;
            return;
        }

        let Some(k) = act else { return };
        if is_tile {
            let Some((idx, _)) = tile else { return };
            match k {
                0 => {
                    if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(idx)).cloned() {
                        let gi = self.cfg.active_group;
                        self.tile_draft = Some(TileDraft::new(idx, &t, false, gi));
                    }
                }
                _ => {
                    if let Some(g) = self.cfg.group_mut() {
                        if idx < g.tiles.len() {
                            g.tiles.remove(idx);
                        }
                    }
                    self.cfg.save();
                }
            }
            self.tile_menu = None;
            self.last_hover = ctx.input(|i| i.time);
        } else {
            let Some((gi, _)) = group else { return };
            match k {
                0 => {
                    if let Some(g) = self.cfg.groups.get(gi) {
                        self.group_draft = Some(GroupDraft::new(gi, g));
                    }
                }
                _ => {
                    if self.cfg.groups.len() > 1 {
                        self.cfg.groups.remove(gi);
                        self.cfg.active_group =
                            self.cfg.active_group.min(self.cfg.groups.len() - 1);
                        self.cfg.save();
                    }
                }
            }
            self.group_menu = None;
            self.last_hover = ctx.input(|i| i.time);
        }
    }

    //__DIALOGS__
    /// 跟着窗口真实位置更新 cfg.pos：拖动后面板尺寸变化（切分组 / 改行列）时
    /// 不会再被看门狗按陈旧的 pos 拉回初始位置
    fn sync_pos_tick(&mut self, ctx: &egui::Context) {
        if !self.visible || self.retracted || self.stage != Stage::Idle {
            return;
        }
        let Some(h) = self.hwnd else { return };
        if self.pin_pos.is_some() {
            return;
        }
        let (wl, wt, ww, wh) = platform::window_rect(h);
        if ww <= 8 || wh <= 8 {
            return;
        }
        if self.cfg.pos != Some((wl, wt)) {
            self.cfg.pos = Some((wl, wt));
            self.pos_save_at = Some(self.now(ctx) + 0.45);
        } else if let Some(at) = self.pos_save_at {
            if self.now(ctx) >= at {
                self.pos_save_at = None;
                self.cfg.save();
            }
        }
    }

    fn busy_dialogs(&self) -> bool {
        self.settings_open
            || self.tile_draft.is_some()
            || self.group_draft.is_some()
            || self.tile_menu.is_some()
            || self.group_menu.is_some()
    }

    /// 把弹窗草稿实时写进配置：磁块设置/分组编辑的改动立刻反映到主界面
    fn apply_drafts(&mut self) {
        if let Some(d) = &self.tile_draft {
            // 新建磁块还没保存：配置里没有它，预览块每帧由 draw_grid 现画，这里不写配置；
            // 分类改成别的分组时也不写（真正的搬动留到点「保存」，取消才好整体回滚）
            if !d.is_new && d.group == d.origin {
                let t = d.apply();
                let idx = d.idx;
                let gi = d.origin;
                if let Some(g) = self.cfg.groups.get_mut(gi) {
                    if idx < g.tiles.len() {
                        g.tiles[idx] = t;
                    }
                }
            }
        }
        if let Some(d) = &self.group_draft {
            let nm: String = d.name.chars().take(GROUP_NAME_MAX).collect();
            let nm = if nm.trim().is_empty() {
                "常用".to_string()
            } else {
                nm
            };
            let (fg, tag) = (d.fg, d.tag_bg);
            if let Some(g) = self.cfg.groups.get_mut(d.idx) {
                g.name = nm;
                g.fg = fg;
                g.tag_bg = tag;
            }
        }
    }

    /// 三个独立窗口：磁块设置 / 分组编辑 / 全局设置
    /// 约定：编辑中的内容每帧实时套进 cfg（主界面即时联动），保存保留、取消回滚
    fn show_dialogs(&mut self, ctx: &egui::Context) {
        let mut closed = false;
        if let Some(mut d) = self.tile_draft.take() {
            let names: Vec<String> = self.cfg.groups.iter().map(|g| g.name.clone()).collect();
            match dialogs::tile_dialog(ctx, &mut d, &names) {
                DlgResult::None => self.tile_draft = Some(d),
                DlgResult::Save => {
                    let t = d.apply();
                    if d.is_new {
                        // 新建磁块到这一步才真正落地（落到分类下拉选中的分组）
                        if let Some(g) = self.cfg.groups.get_mut(d.group) {
                            g.tiles.push(t);
                        }
                    } else if d.group == d.origin {
                        if let Some(g) = self.cfg.groups.get_mut(d.origin) {
                            if d.idx < g.tiles.len() {
                                g.tiles[d.idx] = t;
                            }
                        }
                    } else if d.group < self.cfg.groups.len()
                        && d.origin < self.cfg.groups.len()
                        && d.idx < self.cfg.groups[d.origin].tiles.len()
                    {
                        // 分类变了：从原分组摘掉，摆到目标分组末尾
                        self.cfg.groups[d.origin].tiles.remove(d.idx);
                        self.cfg.groups[d.group].tiles.push(t);
                    }
                    self.cfg.save();
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
                DlgResult::Cancel => {
                    // 新建的磁块取消 → 配置里本来就没它，丢弃草稿即可；编辑中的 → 复原成打开时的样子
                    if !d.is_new {
                        if let Some(g) = self.cfg.groups.get_mut(d.origin) {
                            if d.idx < g.tiles.len() {
                                g.tiles[d.idx] = d.base.clone();
                            }
                        }
                    }
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
            }
        }
        if let Some(mut d) = self.group_draft.take() {
            match dialogs::group_dialog(ctx, &mut d) {
                DlgResult::None => self.group_draft = Some(d),
                DlgResult::Save => {
                    let nm: String = d.name.chars().take(GROUP_NAME_MAX).collect();
                    if let Some(g) = self.cfg.groups.get_mut(d.idx) {
                        if !nm.trim().is_empty() {
                            g.name = nm;
                        }
                        g.fg = d.fg;
                        g.tag_bg = d.tag_bg;
                    }
                    self.cfg.save();
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
                DlgResult::Cancel => {
                    if let Some(g) = self.cfg.groups.get_mut(d.idx) {
                        g.name = d.base.name.clone();
                        g.fg = d.base.fg;
                        g.tag_bg = d.base.tag_bg;
                    }
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
            }
        }
        if self.settings_open {
            match dialogs::settings(ctx, &mut self.cfg, &self.tx) {
                SettingsOut::None => {}
                SettingsOut::Save => {
                    self.settings_open = false;
                    self.settings_base = None;
                    self.cfg.save();
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
                SettingsOut::Close => {
                    // 关闭 = 放弃本次修改，回滚到打开设置窗时的快照
                    if let Some(base) = self.settings_base.take() {
                        self.cfg = base;
                        self.cfg.save();
                    }
                    self.settings_open = false;
                    self.last_hover = self.now(ctx);
                    closed = true;
                }
            }
        }
        if closed {
            // 弹窗关掉后把激活状态交回面板，避免下一次点击被"激活窗口"吃掉
            crate::platform::focus_main();
            ctx.request_repaint();
        }
    }

    /// 截图叠加层：铺满整屏的独立 viewport。
    /// 抽成方法是因为"收成抓手条"时 ui() 会提前 return，不抽出来那个状态下就永远截不了图。
    fn shot_overlay(&mut self, ctx: &egui::Context) {
        // 截图叠加层
        if self.stage == Stage::Active {
            let has_shot = self.shot.is_some();
            if has_shot {
                let sid = crate::shot_viewport_id();
                let (vx, vy, _, _) = platform::virtual_screen();
                let mut act: Option<ShotAction> = None;
                let mut want: Option<(Rect, bool)> = None;
                let mut esc = false;
                {
                    let shot = self.shot.as_mut().unwrap();
                    let scale = shot.scale;
                    let size = Vec2::new(shot.screen.width(), shot.screen.height());
                    let pos = [vx as f32 / scale, vy as f32 / scale];
                    ctx.show_viewport_immediate(
                        sid,
                        egui::ViewportBuilder::default()
                            .with_title("MiniDesktop 截图")
                            .with_decorations(false)
                            .with_always_on_top()
                            .with_transparent(false)
                            .with_position(pos)
                            .with_inner_size([size.x, size.y]),
                        |ui, _class| {
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ui, |ui| {
                                    act = Some(shot.ui(ui));
                                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        esc = true;
                                    }
                                    match &act {
                                        Some(ShotAction::Copy(sel)) if *sel != Rect::NOTHING => {
                                            want = Some((*sel, false));
                                        }
                                        Some(ShotAction::Save(sel)) if *sel != Rect::NOTHING => {
                                            want = Some((*sel, true));
                                        }
                                        _ => {}
                                    }
                                    if want.is_some() {
                                        ui.ctx().request_repaint();
                                    }
                                });
                        },
                    );
                }

                if let Some((sel, save)) = want {
                    let scale = self.shot.as_ref().map(|s| s.scale).unwrap_or(1.0);
                    let x = vx + (sel.min.x * scale).round() as i32;
                    let y = vy + (sel.min.y * scale).round() as i32;
                    let w = ((sel.width() * scale).round() as i32).max(1);
                    let h = ((sel.height() * scale).round() as i32).max(1);
                    // 叠加层此刻仍在屏幕上，直接 GDI 抓这一块（含标注）
                    let cap = platform::capture_rect(x, y, w, h);
                    self.end_shot();
                    if let Some(c) = cap {
                        let img = egui::ColorImage::from_rgba_unmultiplied([c.w, c.h], &c.rgba);
                        self.copy_clip(&img);
                        if save {
                            // 保存 = 弹系统「另存为」，由用户自己选路径（文件格式按扩展名走）
                            let dir = self.cfg.shot_save_dir.clone();
                            let name = format!("{}.png", platform::local_stamp());
                            self.dlog(&format!("shot save: 打开另存为 dir={dir} name={name}"));
                            let owner = self.hwnd.unwrap_or(std::ptr::null_mut());
                            match platform::save_file_dialog(owner, &dir, &name) {
                                Some(path) => {
                                    let ok = self.save_png_to(&img, &path);
                                    // 对话框可能开着很久，提示时间要在关闭之后重新计
                                    let t = self.now(&ctx);
                                    self.msg = Some((
                                        if ok {
                                            format!("已保存到 {path}，并复制到剪贴板")
                                        } else {
                                            "保存失败（路径不可写？），图片已复制到剪贴板"
                                                .to_string()
                                        },
                                        t,
                                    ));
                                    self.dlog(&format!("shot save: path={path} ok={ok}"));
                                }
                                None => {
                                    let t = self.now(&ctx);
                                    self.msg = Some(("已取消保存，图片已复制到剪贴板".into(), t));
                                    self.dlog("shot save: 用户取消");
                                }
                            }
                        } else {
                            let t = self.now(&ctx);
                            self.msg = Some(("已复制到剪贴板".into(), t));
                        }
                    } else {
                        self.msg = Some(("截图失败".into(), self.now(&ctx)));
                    }
                } else if esc || matches!(act, Some(ShotAction::Copy(_))) {
                    self.end_shot();
                }
            } else {
                self.end_shot();
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

// ---------------- eframe 接口 ----------------

impl eframe::App for App {
    /// 窗口清屏色一律透明：底色/壁纸由面板自己按「背景透明度」画，
    /// 否则清屏色是纯色底板，调透明度根本看不出效果。
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut Frame) {
        if !self.booted {
            self.boot(frame);
        }
        // 截图稳定性自检：exe 同目录放 shot-stress.flag（内容写次数，如 3）或设
        // MINIDESKTOP_SHOT_STRESS=3，启动即连抓 N 次并立刻丢弃，用来核对
        // "全屏抓图的大块分配/释放"之后内存能否回落。正常使用不会触发。
        if self.booted && !self.shot_stress_done {
            self.shot_stress_done = true;
            match shot_stress() {
                Some(ShotStress::Times(n)) => {
                    for _ in 0..n.clamp(1, 20) {
                        self.capture_now(ctx);
                        self.shot = None;
                    }
                    self.stage = Stage::Idle;
                    self.restore_panel_pos();
                    self.dlog(&format!("shot-stress done x{n}"));
                }
                Some(ShotStress::Show) => {
                    self.capture_now(ctx);
                    self.dlog("shot-stress show: 停在截图覆盖层");
                }
                None => {}
            }
        }
        // 截图自检（抓手条）：shot-retract.flag 存在时，等 handle-preview 把面板收成
        // 抓手条后从后台线程调 request_shot()，验证"吸附收起状态也能截图"。
        if self.booted && self.retracted && !self.tray_shot_done {
            let flag = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("shot-retract.flag")))
                .map(|p| p.exists())
                .unwrap_or(false);
            if flag {
                let t = self.now(ctx);
                if self.tray_shot_at == 0.0 {
                    self.tray_shot_at = t + 1.0;
                } else if t >= self.tray_shot_at {
                    self.tray_shot_done = true;
                    self.dlog("shot-retract: 抓手条状态下调 request_shot");
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        platform::request_shot();
                    });
                }
            }
        }
        // 截图热键自检：exe 同目录放 shot-tray.flag，启动 1.2s 后把面板收进托盘，
        // 再从后台线程调 request_shot()（等同按热键），用于验证"非前台也能截图"。
        if self.booted && !self.tray_shot_done && tray_shot_flag() {
            let t = self.now(ctx);
            if self.tray_shot_at == 0.0 {
                self.tray_shot_at = t + 1.2;
            } else if t >= self.tray_shot_at {
                self.tray_shot_done = true;
                self.visible = false;
                platform::set_main_visible(false);
                self.dlog("shot-tray: 面板已收进托盘，800ms 后后台 request_shot");
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    platform::request_shot();
                });
            }
        }
        // 托盘点击自检：exe 同目录出现 tray-poke.flag 即模拟一次"单击托盘图标"
        //（走 wake_existing -> WM_TRAY/WM_LBUTTONUP，和真点图标同一条路径），用完自动删
        if self.booted {
            let flag = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("tray-poke.flag")));
            if let Some(f) = flag {
                if f.exists() {
                    let _ = std::fs::remove_file(&f);
                    self.dlog(&format!("tray-poke: 模拟点托盘 cfg.pos={:?}", self.cfg.pos));
                    platform::wake_existing();
                }
            }
        }
        self.pump(ctx);

        // 设置窗里切了主题（草稿也是实时生效）→ 这里补下发一次
        if self.cfg.theme.is_dark() != self.applied_dark {
            self.applied_dark = self.cfg.theme.is_dark();
            crate::theme::apply(ctx, self.applied_dark);
            self.dlog(&format!("theme -> {}", self.cfg.theme.label()));
        }

        if self.boot_at == 0.0 {
            self.boot_at = self.now(ctx);
            self.last_hover = self.boot_at;
        }

        if let Stage::Hiding { at } = self.stage {
            if self.now(ctx) - at > 0.12 {
                self.capture_now(ctx);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        self.pin_tick(ctx);
        self.drag_win_tick(ctx);
        self.dock_tick(ctx);
        self.guard_tick(ctx);
        self.sync_pos_tick(ctx);

        // 面板隐藏（收进托盘）后也保持低频唤醒，否则托盘 / 热键事件没机会被处理
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut Frame) {
        let ctx = ui.ctx().clone();

        // 需要在画的字体：配置里实际用到的才加载
        let keys = needed_fonts(&self.cfg);
        let k = keys.join(",");
        if k != self.fonts_key {
            self.fonts_key = k;
            let (defs, _) = build_fonts(&keys);
            ctx.set_fonts(defs);
        }

        // 面板尺寸 = 公式基准 + 实测溢出补偿（磁块间距调大后不会被裁掉）
        let base0 = self.cfg.panel_size();
        // 高度同时看三份：公式、实际测到的"面板顶→网格顶偏移 + 网格高"、
        // 以及标签条那一列自己的高度（竖版标签多时比网格还高）。三者取大，
        // 保证最后一行磁块 / 最后一个分组标签都不会被面板底边裁掉。
        let base = if self.grid_off > 0.0 {
            let bar = if self.cfg.need_hbar() {
                crate::config::GRID_BAR
            } else {
                0.0
            };
            // 底部留白给到 2*VPAD：磁块底边和面板底边之间始终有一条看得见的缝，
            // 视觉上不会像"被面板切掉一截"
            let bottom = crate::config::VPAD * 2.0;
            let by_grid = self.grid_off + self.cfg.view_h() + bar + bottom;
            // 竖版左侧标签列可能比网格还高（分组多时），高度下限要把它算进来；
            // 横版标签条在标题行里，公式已经算过，不能再按列的堆叠高度撑高。
            let by_strip = if self.cfg.layout == crate::config::Layout::Vertical {
                self.grid_off + self.cfg.strip_need_h() + bottom
            } else {
                0.0
            };
            (base0.0, base0.1.max(by_grid).max(by_strip))
        } else {
            base0
        };
        if base != self.base_size {
            self.base_size = base;
            self.panel_extra = Vec2::ZERO;
        }
        let (pw, ph) = (base.0 + self.panel_extra.x, base.1 + self.panel_extra.y);

        if !self.placed {
            self.frames += 1;
            if self.frames >= 3 {
                let ppp = ctx.pixels_per_point();
                let (wp, hp) = ((pw * ppp).round() as i32, (ph * ppp).round() as i32);
                let (ax, ay, bx, by) = platform::work_area(0, 0);
                let (x, y) = match self.cfg.pos {
                    Some((x, y)) => (x, y),
                    None => (bx - wp - 40, ay + 60),
                };
                let y = y.clamp(ay, (by - hp).max(ay));
                let x = x.clamp(ax, (bx - wp).max(ax));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                    x as f32 / ppp,
                    y as f32 / ppp,
                )));
                self.placed = true;
            }
        }

        if self.retracted {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
                .show(ui, |ui| self.draw_handle(ui));
            // 收成抓手条时也要能截图：叠加层得在这里画，不能跟着面板一起被 return 掉
            self.shot_overlay(&ctx);
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }

        let ppp = ctx.pixels_per_point();
        let want = ((pw * ppp) as i32, (ph * ppp) as i32);
        // 关键：首帧也必须下发。以前这里用 `last_size != (0,0)` 挡了首帧，
        // 窗口就一直停在 main.rs 用旧公式算的初始尺寸（比实际需要小 9px），
        // 表现为"一打开最下面一行磁块就被面板底边截掉"。
        if want != self.last_size {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(pw, ph)));
        }
        self.last_size = want;
        self.wall.sync(&ctx, &self.cfg, Vec2::new(pw, ph));
        if let Some(e) = self.wall.err.clone() {
            if !self.msg.as_ref().map(|m| m.0 == e).unwrap_or(false) {
                self.msg = Some((e, self.now(&ctx)));
            }
        }

        let radius = if self.cfg.bg_mode == BgMode::Image {
            0
        } else {
            self.cfg.tile_radius.min(18.0) as u8
        };
        // 设置窗里的草稿每帧实时套进配置，主界面即时联动
        self.apply_drafts();
        let pad = self.cfg.panel_pad.clamp(0.0, 40.0);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(self.panel_bg())
                    .corner_radius(radius)
                    // 左右 = 可调的左右边距；上下固定，不开放调节
                    .inner_margin(egui::Margin::symmetric(pad as i8, VPAD as i8)),
            )
            .show(ui, |ui| self.draw_panel(ui));

        // 磁块间距 / 边距调大导致内容超出时，把窗口补到实测需要的大小（下一帧生效）
        if self.panel_over.x > 0.5 || self.panel_over.y > 0.5 {
            let (ax, ay, bx, by) = platform::work_area(0, 0);
            let cap = Vec2::new((bx - ax) as f32 / ppp, (by - ay) as f32 / ppp);
            let extra = self.panel_extra + self.panel_over + Vec2::splat(1.0);
            self.panel_extra = Vec2::new(
                extra.x.min((cap.x - base.0).max(0.0)),
                extra.y.min((cap.y - base.1).max(0.0)),
            );
            ctx.request_repaint();
        }

        self.show_dialogs(&ctx);

        // 截图叠加层（抓手条状态下走上面的分支，也在那里调一次）
        self.shot_overlay(&ctx);

        if let Some((m, t)) = self.msg.clone() {
            if self.now(&ctx) - t < 2.5 {
                egui::Area::new(egui::Id::new("md_msg"))
                    .order(egui::Order::Foreground)
                    .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-10.0, -10.0))
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(m);
                        });
                    });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            } else {
                self.msg = None;
            }
        }
    }
}

/// 分组标签底色：按 k 缩放透明度（未选中/悬停/拖动时略有区别）
fn group_tag_bg(c: [u8; 4], k: f32) -> Color32 {
    let a = ((c[3] as f32) * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

/// 标签底色：选中 = 满色，未选中 = 压到 35%，悬停 = 70%
fn pill_bg(tag: [u8; 4], on: bool, hover: bool, drag: bool) -> Color32 {
    if drag {
        group_tag_bg(tag, 1.25)
    } else if on {
        group_tag_bg(tag, 1.0)
    } else if hover {
        group_tag_bg(tag, 0.70)
    } else {
        group_tag_bg(tag, 0.35)
    }
}

/// 标签文字色：选中用原色（再叠画一遍当粗体），未选中压暗到 55%，悬停 75%
fn pill_fg(fg: [u8; 4], on: bool, hover: bool) -> Color32 {
    let k = if on {
        1.0
    } else if hover {
        1.0
    } else {
        0.55
    };
    let a = ((fg[3] as f32) * k).clamp(0.0, 255.0) as u8;
    if on {
        Color32::from_rgba_unmultiplied(fg[0], fg[1], fg[2], a)
    } else {
        // 未选中再往灰里压一点，跟选中态拉开差距
        let mix = |v: u8| ((v as f32 * 0.75) + 150.0 * 0.25).clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(mix(fg[0]), mix(fg[1]), mix(fg[2]), a.min(200))
    }
}

/// 竖版标签：一个字一行，选中态在左边缘加 2px 高亮指示条
fn paint_pill_v(
    p: &egui::Painter,
    rect: Rect,
    chars: &[char],
    fg: [u8; 4],
    fs: f32,
    fam: egui::FontFamily,
    on: bool,
    hover: bool,
    bg: Color32,
) {
    p.rect_filled(rect, 5.0, bg);
    let col = pill_fg(fg, on, hover);
    let start_y = rect.center().y - (chars.len() as f32 * fs) * 0.5;
    for (k, ch) in chars.iter().enumerate() {
        let at = Pos2::new(rect.center().x, start_y + k as f32 * fs);
        let id = FontId::new(fs, fam.clone());
        p.text(at, Align2::CENTER_TOP, ch.to_string(), id.clone(), col);
        if on {
            p.text(
                at + Vec2::new(0.7, 0.0),
                Align2::CENTER_TOP,
                ch.to_string(),
                id,
                col,
            );
        }
    }
    if on {
        let bar = Rect::from_min_size(
            Pos2::new(rect.min.x + 1.0, rect.min.y + 4.0),
            Vec2::new(2.5, (rect.height() - 8.0).max(4.0)),
        );
        p.rect_filled(bar, 1.0, Color32::from_rgb(126, 196, 255));
    }
}

/// 横版标签：一行居中文字，选中态在底边加 2px 高亮指示条
fn paint_pill_h(
    p: &egui::Painter,
    rect: Rect,
    name: &str,
    fg: [u8; 4],
    fs: f32,
    fam: egui::FontFamily,
    on: bool,
    hover: bool,
    bg: Color32,
) {
    p.rect_filled(rect, 5.0, bg);
    let col = pill_fg(fg, on, hover);
    let id = FontId::new(fs, fam);
    p.text(rect.center(), Align2::CENTER_CENTER, name, id.clone(), col);
    if on {
        p.text(
            rect.center() + Vec2::new(0.7, 0.0),
            Align2::CENTER_CENTER,
            name,
            id,
            col,
        );
        let bar = Rect::from_min_size(
            Pos2::new(rect.min.x + 4.0, rect.max.y - 3.0),
            Vec2::new((rect.width() - 8.0).max(4.0), 2.5),
        );
        p.rect_filled(bar, 1.0, Color32::from_rgb(126, 196, 255));
    }
}

/// 标签条两端的翻页箭头（竖版是上/下，横版是左/右）
fn paint_arrow(p: &egui::Painter, r: Rect, vertical: bool, back: bool, enabled: bool) {
    p.rect_filled(
        r,
        4.0,
        Color32::from_white_alpha(if enabled { 30 } else { 12 }),
    );
    let c = r.center();
    let col = if enabled {
        Color32::from_rgb(210, 222, 240)
    } else {
        Color32::from_white_alpha(70)
    };
    let s = 4.2;
    let (a, b, d) = if vertical && back {
        // 向上
        (
            Pos2::new(c.x - s, c.y + s * 0.5),
            Pos2::new(c.x, c.y - s * 0.5),
            Pos2::new(c.x + s, c.y + s * 0.5),
        )
    } else if vertical {
        // 向下
        (
            Pos2::new(c.x - s, c.y - s * 0.5),
            Pos2::new(c.x, c.y + s * 0.5),
            Pos2::new(c.x + s, c.y - s * 0.5),
        )
    } else if back {
        // 向左
        (
            Pos2::new(c.x + s * 0.5, c.y - s),
            Pos2::new(c.x - s * 0.5, c.y),
            Pos2::new(c.x + s * 0.5, c.y + s),
        )
    } else {
        // 向右
        (
            Pos2::new(c.x - s * 0.5, c.y - s),
            Pos2::new(c.x + s * 0.5, c.y),
            Pos2::new(c.x - s * 0.5, c.y + s),
        )
    };
    p.line_segment([a, b], Stroke::new(1.7, col));
    p.line_segment([b, d], Stroke::new(1.7, col));
}

/// 位置判定式点击：只看"松手点是否落在 rect 内"。/// 弹窗（子视口）关掉后 egui 的悬停/焦点状态可能还没跟上，用户点小按钮会被吞掉一次，
/// 这种按坐标判定的写法能把那一下补回来。
fn click_in(ui: &Ui, rect: Rect) -> bool {
    ui.input(|i| {
        i.pointer.button_released(egui::PointerButton::Primary)
            && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
    })
}

/// 磁块备注的浮层提示：贴在磁块上方（放不下就下方），并限制在面板内
fn draw_tip(ui: &Ui, anchor: Rect, text: &str) {
    let panel = ui.max_rect();
    let max_w = (panel.width() - 12.0).max(90.0).min(260.0);
    let p = ui.painter();
    let galley = p.layout(
        text.to_owned(),
        FontId::proportional(12.5),
        Color32::from_rgb(232, 238, 248),
        max_w - 14.0,
    );
    let pad = 7.0;
    let w = galley.size().x + pad * 2.0;
    let h = galley.size().y + pad * 2.0;
    let mut x = anchor.center().x - w * 0.5;
    let mut y = anchor.min.y - h - 5.0;
    if y < panel.min.y + 3.0 {
        y = anchor.max.y + 5.0;
    }
    x = x.clamp(
        panel.min.x + 3.0,
        (panel.max.x - w - 3.0).max(panel.min.x + 3.0),
    );
    y = y.clamp(
        panel.min.y + 3.0,
        (panel.max.y - h - 3.0).max(panel.min.y + 3.0),
    );
    let box_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    p.rect_filled(
        box_rect.translate(Vec2::new(0.0, 2.0)),
        7.0,
        Color32::from_black_alpha(90),
    );
    p.rect_filled(box_rect, 7.0, Color32::from_rgb(34, 42, 58));
    p.rect_stroke(
        box_rect,
        7.0,
        Stroke::new(1.0, Color32::from_white_alpha(60)),
        StrokeKind::Inside,
    );
    p.galley(
        Pos2::new(box_rect.min.x + pad, box_rect.min.y + pad),
        galley,
        Color32::from_rgb(232, 238, 248),
    );
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn auto_label(a: &Action) -> String {
    let raw = match a {
        Action::Program { path, .. } => path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path)
            .trim_end_matches(".exe")
            .trim_end_matches(".lnk")
            .to_string(),
        Action::Url { url } => url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or(url)
            .to_string(),
        Action::Command { cmd } => cmd.clone(),
        Action::Folder { path } => path
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path)
            .to_string(),
    };
    truncate(&raw, 10)
}

/// 手绘三个点（"⋯" 在系统黑体里缺字，只能自己画）
fn dots3(p: &egui::Painter, c: Pos2) {
    for k in -1..=1 {
        p.circle_filled(Pos2::new(c.x + k as f32 * 4.6, c.y), 1.7, Color32::WHITE);
    }
}

/// 磁块文字的字号自适应：`want` 装得下就用 `want`，装不下就二分找一个刚好放得下的大小
/// （换行宽度和 paint_centered 里的排版保持一致，所以这里算出来的尺寸不会再溢出方块）
fn fit_text_size(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    want: f32,
    fam: &egui::FontFamily,
) -> f32 {
    let wrap = (rect.width() - 8.0).max(20.0);
    let max_w = (rect.width() - 10.0).max(20.0);
    let max_h = (rect.height() - 10.0).max(16.0);
    let fits = |size: f32| -> bool {
        if text.is_empty() {
            return true;
        }
        let job = egui::text::LayoutJob::simple(
            text.to_owned(),
            FontId::new(size, fam.clone()),
            Color32::WHITE,
            wrap,
        );
        let g = p.layout_job(job);
        let s = g.size();
        s.x <= max_w && s.y <= max_h
    };
    if fits(want) {
        return want;
    }
    let (mut lo, mut hi) = (5.0f32, want);
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo.clamp(5.0, want)
}

/// 在磁块正中画文字：自动换行、可选粗体、可选阴影
fn paint_centered(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    size: f32,
    fam: egui::FontFamily,
    color: Color32,
    bold: bool,
    shadow: Option<Color32>,
) {
    if text.is_empty() {
        return;
    }
    let wrap = (rect.width() - 8.0).max(20.0);
    let lh = size * 1.18;
    if let Some(sc) = shadow {
        let job = egui::text::LayoutJob::simple(
            text.to_owned(),
            FontId::new(size, fam.clone()),
            sc,
            wrap,
        );
        let g = p.layout_job(job);
        let pos = Pos2::new(
            rect.center().x - g.size().x * 0.5 + (size * 0.055).max(1.0),
            rect.center().y - g.size().y * 0.5 + (size * 0.07).max(1.0),
        );
        p.galley(pos, g, sc);
    }
    let job = egui::text::LayoutJob::simple(text.to_owned(), FontId::new(size, fam), color, wrap);
    let g = p.layout_job(job);
    let pos = Pos2::new(
        rect.center().x - g.size().x * 0.5,
        rect.center().y - g.size().y * 0.5,
    );
    // 粗体：同一串再叠画一遍，横向错开半像素，视觉上变粗
    if bold {
        p.galley(pos + Vec2::new(0.7, 0.0), g.clone(), color);
    }
    let _ = lh;
    p.galley(pos, g, color);
}

/// 配置里实际用到的字体 key（只加载用得上的，省内存）
fn needed_fonts(cfg: &Config) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if !cfg.font_family.is_empty() {
        v.push(cfg.font_family.clone());
    }
    if !cfg.group_font_family.is_empty() && !v.contains(&cfg.group_font_family) {
        v.push(cfg.group_font_family.clone());
    }
    for g in cfg.groups.iter() {
        if !g.font.is_empty() && !v.contains(&g.font) {
            v.push(g.font.clone());
        }
        for t in g.tiles.iter() {
            if !t.font.is_empty() && !v.contains(&t.font) {
                v.push(t.font.clone());
            }
        }
    }
    if std::env::var("MINIDESKTOP_LOAD_ALL_FONTS").is_ok() {
        for (k, _, _) in crate::config::FONT_LIST.iter() {
            if !k.is_empty() && !v.contains(&(*k).to_string()) {
                v.push((*k).to_string());
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

fn font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(format!(
        "{}\\Fonts",
        std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())
    ))
}

/// 把一个字体文件 mmap 进来（不读进堆）：字体页变成 file-backed，用完可以还给系统，
/// 私有提交不再随字体文件大小膨胀。字体在 %SystemRoot%\Fonts 下，运行期不会被改写。
fn map_font_file(path: &std::path::Path) -> Option<std::sync::Arc<egui::FontData>> {
    let f = std::fs::File::open(path).ok()?;
    // SAFETY: 只读映射；映射对象本身被 Box::leak 成 'static，生命周期覆盖进程剩余时间
    let mm = unsafe { memmap2::Mmap::map(&f) }.ok()?;
    let leaked: &'static memmap2::Mmap = Box::leak(Box::new(mm));
    Some(std::sync::Arc::new(egui::FontData::from_static(
        &leaked[..],
    )))
}

/// 同一字体文件只映射一次（"默认（黑体）"和"黑体"都指向 simhei.ttf，原先会各读一份进堆）
fn font_from_cache(
    cache: &mut Vec<(std::path::PathBuf, std::sync::Arc<egui::FontData>)>,
    dir: &std::path::Path,
    name: &str,
) -> Option<std::sync::Arc<egui::FontData>> {
    let p = dir.join(name);
    if let Some((_, d)) = cache.iter().find(|(q, _)| *q == p) {
        return Some(d.clone());
    }
    let d = map_font_file(&p)?;
    cache.push((p, d.clone()));
    Some(d)
}

/// 返回字体定义与"确实加载成功"的 key 列表
fn build_fonts(keys: &[String]) -> (egui::FontDefinitions, Vec<String>) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded: Vec<String> = Vec::new();
    let dir = font_dir();
    let mut cache: Vec<(std::path::PathBuf, std::sync::Arc<egui::FontData>)> = Vec::new();

    // 兜底中文字体（界面文字用，视觉与旧版一致：仍是黑体）
    let mut cjk_ok = false;
    for name in ["simhei.ttf", "Deng.ttf", "simkai.ttf", "simsun.ttc"] {
        if let Some(d) = font_from_cache(&mut cache, &dir, name) {
            fonts.font_data.insert("cjk".to_owned(), d);
            cjk_ok = true;
            break;
        }
    }
    if cjk_ok {
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(fam)
                .or_default()
                .push("cjk".to_owned());
        }
    }
    for k in keys {
        if let Some(d) = font_from_cache(&mut cache, &dir, font_file(k)) {
            fonts.font_data.insert(k.clone(), d);
            let mut list = vec![k.clone()];
            if cjk_ok {
                list.push("cjk".to_owned());
            }
            fonts
                .families
                .insert(egui::FontFamily::Name(k.clone().into()), list);
            loaded.push(k.clone());
        }
    }
    (fonts, loaded)
}

/// 磁块用的字体族
fn family_of(key: &str) -> egui::FontFamily {
    if key.is_empty() {
        egui::FontFamily::Proportional
    } else {
        egui::FontFamily::Name(key.to_owned().into())
    }
}
