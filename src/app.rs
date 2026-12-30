use std::sync::mpsc::{Receiver, Sender};

use eframe::Frame;
use egui::{Align2, Color32, Pos2, Rect, Ui, Vec2};

use crate::bg::Wallpaper;
use crate::config::{fit_group_name, font_file, BgMode, Config, Dock};
use crate::dialogs::{self, DlgResult, GroupDraft, SettingsOut, TileDraft};
use crate::platform::{self, AppEvent, TrayCmd};
use crate::shot::{Shot, ShotAction};
use raw_window_handle::HasRawWindowHandle;

pub(crate) const STRIP_W: f32 = 22.0;
pub(crate) const STRIP_H: f32 = 26.0;
/// 拖窗口时，指针进入屏幕边缘这么多像素以内就算"想吸附"（显示提示，松手即贴边）
pub(crate) const SNAP_ZONE: i32 = 14;

/// 验收用开关：exe 同目录存在 `fx-preview.flag` 时，所有磁块按"完全悬浮"画出，
/// 方便在没有真实鼠标的环境（PiP 截图验收）里看动效参数。只读一次，不影响正常运行。
pub(crate) fn fx_preview() -> bool {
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
pub(crate) fn log_flag() -> bool {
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
pub(crate) fn tray_shot_flag() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("shot-tray.flag")))
        .map(|p| p.exists())
        .unwrap_or(false)
}

pub(crate) fn shot_stress() -> Option<ShotStress> {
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

pub(crate) fn drag_preview() -> bool {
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
pub(crate) fn handle_preview() -> bool {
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
pub(crate) fn snap_zone(wl: i32, wt: i32, ww: i32, wh: i32) -> Option<Dock> {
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
pub(crate) enum Stage {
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
    pub(crate) cfg: Config,
    pub(crate) rx: Receiver<AppEvent>,
    pub(crate) tx: Sender<TrayCmd>,
    pub(crate) hwnd: Option<platform::Handle>,
    pub(crate) stage: Stage,
    pub(crate) shot: Option<Shot>,
    pub(crate) visible: bool,
    pub(crate) retracted: bool,
    pub(crate) panel_rect: Option<Box4>,
    pub(crate) saved_pos: Option<(i32, i32)>,
    pub(crate) hide_rect: Option<(i32, i32)>,
    pub(crate) pin_pos: Option<(i32, i32)>,
    pub(crate) pin_until: f64,
    pub(crate) last_hover: f64,
    pub(crate) tile_draft: Option<TileDraft>,
    pub(crate) group_draft: Option<GroupDraft>,
    pub(crate) tile_menu: Option<(usize, Rect)>,
    pub(crate) group_menu: Option<(usize, Rect)>,
    /// 标题行「⋯」折叠菜单（窄面板时 ＋/主题/设置/图钉 收在这里），值是锚点矩形
    pub(crate) title_menu: Option<Rect>,
    pub(crate) menu_at: f64,
    pub(crate) settings_open: bool,
    /// 打开设置窗时的配置快照，点「关闭」就回滚到这里
    pub(crate) settings_base: Option<Config>,
    /// 标签条滚动窗口的起始下标
    pub(crate) strip_start: usize,
    /// 上一帧画出来的分组标签矩形（磁块拖到标签上松手 → 改归属，落点按这里判）
    pub(crate) strip_pills: Vec<(usize, Rect)>,
    /// 正被拖着的磁块压住的标签（重叠最多且够明显的那条），松手就归到这个分组
    pub(crate) strip_drop: Option<usize>,
    /// 截图稳定性自检只跑一次
    pub(crate) shot_stress_done: bool,
    /// 上一帧选中的分组（只在切换分组时把标签条自动滚到它那里）
    pub(crate) strip_active: usize,
    /// 位置变了之后延后落盘的时刻
    pub(crate) pos_save_at: Option<f64>,
    pub(crate) drag_tile: Option<usize>,
    pub(crate) drag_group: Option<usize>,
    /// 拖起来时指针相对被拖块左上角的偏移，幽灵块靠它跟手（不跳位）
    pub(crate) drag_grab: Vec2,
    /// 自己拖窗口：起点光标 (cx, cy) + 起点窗口 (wx, wy)
    pub(crate) win_drag: Option<(i32, i32, i32, i32)>,
    /// 拖动中靠近屏幕哪条边（松手就吸附到这条边）
    pub(crate) snap_hint: Option<Dock>,
    /// 面板尺寸：公式算出的基准 + 实测溢出的补偿（磁块间距调大时保证磁块不被裁掉）
    pub(crate) base_size: (f32, f32),
    pub(crate) panel_extra: Vec2,
    /// 本帧内容超出面板可绘区域的量
    pub(crate) panel_over: Vec2,
    /// 实测：面板顶到网格顶的偏移（用来精确算面板高度，别让最后一行被裁）
    pub(crate) grid_off: f32,
    /// 磁块网格的滚动位置（超出行/列上限时生效，不写进配置）
    pub(crate) grid_scroll: Vec2,
    /// 拖滚动条时要跳到的位置：只在拖动/点击期间喂给 ScrollArea，避免每帧回喂把滚轮吃掉
    pub(crate) grid_seek: Option<Vec2>,
    /// 收起后多久才允许再展开（吸附收起时指针就在旁边，立刻展开会"弹回去"）
    pub(crate) expand_at: f64,
    pub(crate) wall: Wallpaper,
    pub(crate) fonts_key: String,
    pub(crate) booted: bool,
    pub(crate) last_size: (i32, i32),
    /// 上一帧窗口真实矩形 + 阶段：变化后强制整窗重绘，防止旧帧残留在屏幕上
    /// （表现为关闭按钮背后若隐若现的红色按钮这类"往帧内容"）
    pub(crate) last_rect: Option<(i32, i32, i32, i32)>,
    pub(crate) last_stage: Option<Stage>,
    pub(crate) placed: bool,
    pub(crate) frames: u32,
    pub(crate) boot_at: f64,
    pub(crate) msg: Option<(String, f64)>,
    /// 已经应用到 egui 的主题（深色 true / 浅色 false），用于每帧比对设置里的改动
    pub(crate) applied_dark: bool,
    /// 本次截图是不是从"面板藏在托盘"的背景下发起的（截完要收回托盘）
    pub(crate) shot_from_tray: bool,
    /// 截图热键自检：收进托盘的时刻、是否已做（shot-tray.flag）
    pub(crate) tray_shot_at: f64,
    pub(crate) tray_shot_done: bool,
}

impl App {
    /// 0.9.27：刷新分组标签的统一沿条尺寸（竖版高度 / 横版宽度）。
    /// 竖版一个字一行，按字符数算行数（下限 4 行）；横版按真实字体实测宽度算（下限 4 个汉字宽）。
    /// 8 个字母实测比 4 个汉字还宽时自动按字母那一边统一；所有标签对齐到同一条线，
    /// 短名留白、长名不被裁。
    /// 用 `painter().layout_no_wrap` 量字（Fonts 那边的入口要 &mut，拿不到），量的是同一套字体。
    pub(crate) fn refresh_pill_lens(&mut self, ui: &egui::Ui) {
        let fs = self.cfg.group_fs();
        let fam = family_of(&self.cfg.group_font_family);
        let rows = self.cfg.pill_units().max(4.0);
        self.cfg.pill_len_v = rows * fs + 10.0;
        // 4 个汉字的基准宽：用真字体量，不按「字号×字数」估
        let cjk = ui
            .painter()
            .layout_no_wrap(
                "中文名号".to_owned(),
                egui::FontId::new(fs, fam.clone()),
                Color32::WHITE,
            )
            .size()
            .x;
        let mut w = cjk;
        for g in &self.cfg.groups {
            let nm = fit_group_name(&g.name);
            let x = ui
                .painter()
                .layout_no_wrap(nm, egui::FontId::new(fs, fam.clone()), Color32::WHITE)
                .size()
                .x;
            if x > w {
                w = x;
            }
        }
        self.cfg.pill_len_h = w + 16.0;
    }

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
            title_menu: None,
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
            last_rect: None,
            last_stage: None,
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

    pub(crate) fn boot(&mut self, frame: &mut Frame) {
        if let Ok(h) = frame.raw_window_handle() {
            if let raw_window_handle::RawWindowHandle::Win32(w) = h {
                self.hwnd = Some(w.hwnd.get() as platform::Handle);
            }
        }
        if let Some(h) = self.hwnd {
            platform::set_main_hwnd(h);
            // 关键字据：别让 DWM 画非客户区（标题栏 / 系统最小化·最大化·关闭按钮）。
            // 半透明面板透出来的"红底白叉"就是 DWM 画的关闭按钮，见 platform::disable_nc_rendering。
            platform::disable_nc_rendering(h);
            // 再把 winit 为投影故意留出的 1px 非客户区补回来：客户区铺满整个窗口，
            // 顶部那条"黑线"和拖动时闪现的标题栏都一起没了，见 platform::fix_top_1px。
            platform::fix_top_1px(h);
            // 启动时把「置顶锁定」状态应用到窗口：老配置没有 this 字段时默认锁定，
            // 行为与旧版一致；用户在图钉上关掉后，这里就不会再把它拉成 TOPMOST
            platform::set_topmost_lock(h, self.cfg.always_on_top);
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

    pub(crate) fn set_visible(&mut self, ctx: &egui::Context, v: bool) {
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
                // 展开完还贴着屏幕边，dock_tick 下一帧就会按「鼠标不在面板内」再收回去
                // （点托盘时鼠标明明在托盘上），所以顺手把它推离边缘。
                self.push_off_edge(ctx);
            }
            if let Some(h) = self.hwnd {
                platform::bring_topmost(h);
                // 未锁定时没有 TOPMOST 可依附：面板可能一直被别的窗口压着，
                // 用户点托盘却"看不见它出来"。这里把它抬到非置顶组最前（仍不抢焦点）。
                if !self.cfg.always_on_top {
                    platform::raise_window(h);
                }
                // 刚被隐藏过整段的话屏幕上是旧像素，显示后整窗重绘一次
                platform::force_redraw(h);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn pump(&mut self, ctx: &egui::Context) {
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
    pub(crate) fn end_shot(&mut self) {
        self.stage = Stage::Idle;
        self.shot = None;
        if self.shot_from_tray {
            self.shot_from_tray = false;
            self.visible = false;
            platform::set_main_visible(false);
            self.dlog("shot done: 面板收回到托盘");
        }
    }

    pub(crate) fn restore_panel_pos(&mut self) {
        if let (Some(h), Some(r)) = (self.hwnd, self.panel_rect) {
            platform::move_window(h, r.x, r.y);
        }
        self.panel_rect = None;
    }

    pub(crate) fn capture_now(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn now(&self, ctx: &egui::Context) -> f64 {
        ctx.input(|i| i.time)
    }

    pub(crate) fn store_png(&self, img: &egui::ColorImage) {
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
    pub(crate) fn save_png_to(&self, img: &egui::ColorImage, path: &str) -> bool {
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

    pub(crate) fn copy_clip(&self, img: &egui::ColorImage) {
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

    pub(crate) fn dlog(&self, msg: &str) {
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

    pub(crate) fn busy(&self) -> bool {
        self.tile_draft.is_some()
            || self.group_draft.is_some()
            || self.settings_open
            || self.drag_tile.is_some()
            || self.drag_group.is_some()
    }

    /// 拖动窗口（自己实现）+ 靠近边缘的吸附感应。每帧按光标绝对位移挪窗口，
    /// 指针进入屏幕边缘 SNAP_ZONE 内就点亮对应边并显示「松手吸附」，
    /// 松手时命中感应区就贴边、落盘 dock，并（若开了贴边隐藏）立刻收起成抓手。
    pub(crate) fn drag_win_tick(&mut self, ctx: &egui::Context) {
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
            // 用户自己拖到边缘松手 = 明确的收起意图，未锁定置顶时也照做：
            // 抓手条在 retract() 里会强制进 TOPMOST 组，15×40 的小条不会被盖住、
            // 也不挡别的窗口，摸得到就一定能唤回面板（0.9.14 的消失 bug 不会复现）。
            // 而 dock_tick 里"鼠标一离开就自动收"那条仍只在锁定置顶时生效，
            // 免得面板没置顶时鼠标一移开就被收成小条。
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

    pub(crate) fn dock_tick(&mut self, ctx: &egui::Context) {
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
            // 只要面板此刻真的贴在屏幕边上，鼠标离开就收起 —— 不管有没有锁定置顶。
            // 用"是否贴边"代替以前的"是否锁定置顶"：抓手条在 retract() 里强制置顶，
            // 摸得到就一定唤得回，所以未锁定时也没必要留着不收了（那样会表现为
            // "从抓手弹出后，鼠标移出去再也不隐藏"）。没贴边（dock=None）的面板照样不收。
            self.retract(ctx);
        }
    }

    /// 看门狗：面板本该显示，却被压成细条或跑到屏幕外时强行拉回来（对付"窗口莫名其妙没了"）
    pub(crate) fn guard_tick(&mut self, ctx: &egui::Context) {
        let Some(h) = self.hwnd else { return };
        // ① 每帧巡检任务栏样式（只纠正 EX 样式，不做隐藏/显示刷新，不会闪）
        platform::sync_taskbar_style(h);
        // ①' 窗口矩形或阶段一变，就整窗强制重绘一次：
        // Windows 有时把旧帧留在屏上，表现为关闭按钮背后若隐若现的"红色按钮"。
        // 只在变化那一帧重绘，不会持续重画。
        let (rwl, rwt, rww, rwh) = platform::window_rect(h);
        let now_rect = (rwl, rwt, rww, rwh);
        // 拖动窗口时矩形每帧都在变，这一路不必跟：窗口本来就在跟着鼠标重绘，
        // 每帧再强刷一次只会让 GL 画面抖一下（表现为拖动中背景/边框闪）。
        if self.placed && self.win_drag.is_none() && self.last_rect != Some(now_rect) {
            self.last_rect = Some(now_rect);
            self.dlog(&format!("guard: rect -> {:?}, 强制重绘", now_rect));
            platform::force_redraw(h);
        }
        if self.last_stage != Some(self.stage) {
            self.last_stage = Some(self.stage);
            platform::force_redraw(h);
        }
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

    pub(crate) fn retract(&mut self, ctx: &egui::Context) {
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
        // 抓手条是唯一的手动唤回入口，必须始终摸得到：强制进 TOPMOST 组，
        // 不受「锁定置顶」开关约束（15×40 的小条不挡任何操作）。
        platform::force_topmost(h);
        // 抓手条要矩形 + 3px 微圆角：先关掉 Win11 的窗口圆角
        platform::set_window_round_corners(h, false);
        ctx.request_repaint();
        // 立刻展开：只留一点点冷却，避免刚收起就把旁边指针又弹回来
        self.expand_at = self.now(ctx) + 0.25;
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }

    pub(crate) fn expand(&mut self, ctx: &egui::Context) {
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
        // 抓手条阶段是强制置顶的，展开回到面板时要按锁定状态重新落地：
        // 锁定 → 继续留在 TOPMOST 组；未锁定 → 退出 TOPMOST，只临时抬到最前，
        // 免得「取消锁定」被抓手条的置顶状态带歪。
        platform::set_topmost_lock(h, self.cfg.always_on_top);
        if !self.cfg.always_on_top {
            platform::raise_window(h);
        }
    }

    /// 唤回面板后，若还紧贴屏幕边就把它往屏内推 24px：
    /// 否则 dock_tick 下一帧会按「鼠标不在面板内」立刻再收起，表现为点托盘只闪一下。
    /// 四条边都要看：面板贴在左上角时左、上同时命中，只挪一条边会被另一条边重新判成贴边。
    pub(crate) fn push_off_edge(&mut self, ctx: &egui::Context) {
        let Some(h) = self.hwnd else { return };
        let (wl, wt, ww, wh) = platform::window_rect(h);
        let (ax, ay, bx, by) = platform::work_area(wl + ww / 2, wt + wh / 2);
        let m = 24;
        let mut x = wl;
        let mut y = wt;
        if (x - ax).abs() < m {
            x = ax + m;
        }
        if (bx - (x + ww)).abs() < m {
            x = (bx - ww - m).max(ax);
        }
        if (y - ay).abs() < m {
            y = ay + m;
        }
        if (by - (y + wh)).abs() < m {
            y = (by - wh - m).max(ay);
        }
        if (x, y) == (wl, wt) {
            self.cfg.dock = None;
            return;
        }
        platform::move_window(h, x, y);
        self.dlog(&format!(
            "push off edge {:?}: {},{} -> {},{}",
            self.cfg.dock, wl, wt, x, y
        ));
        self.cfg.dock = None;
        self.cfg.pos = Some((x, y));
        self.cfg.save();
        self.saved_pos = Some((x, y));
        self.pin_pos = Some((x, y));
        self.pin_until = self.now(ctx) + 0.6;
    }

    /// 图钉翻转后的收尾：解锁时若正收成抓手条，立刻展开回面板，
    /// 别让用户以为界面消失了（解锁期间不再自动收起）。
    pub(crate) fn after_topmost_change(&mut self, ctx: &egui::Context) {
        if !self.cfg.always_on_top && self.retracted {
            self.expand(ctx);
        }
    }

    /// 展开后 eframe 会按旧的 viewport 尺寸重新落位，这里把位置再钉几帧
    pub(crate) fn pin_tick(&mut self, ctx: &egui::Context) {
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

    //__DIALOGS__
    /// 跟着窗口真实位置更新 cfg.pos：拖动后面板尺寸变化（切分组 / 改行列）时
    /// 不会再被看门狗按陈旧的 pos 拉回初始位置
    pub(crate) fn sync_pos_tick(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn busy_dialogs(&self) -> bool {
        self.settings_open
            || self.tile_draft.is_some()
            || self.group_draft.is_some()
            || self.tile_menu.is_some()
            || self.group_menu.is_some()
    }

    /// 把弹窗草稿实时写进配置：磁块设置/分组编辑的改动立刻反映到主界面
    pub(crate) fn apply_drafts(&mut self) {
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
            let nm = fit_group_name(&d.name);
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
    pub(crate) fn show_dialogs(&mut self, ctx: &egui::Context) {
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
                    let nm = fit_group_name(&d.name);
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
    pub(crate) fn shot_overlay(&mut self, ctx: &egui::Context) {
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

        // 字体装好之后再量标签尺寸，否则量到的是上一套字体
        self.refresh_pill_lens(ui);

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
                // 首帧之后窗口尺寸/位置都改过一轮，强制整窗重绘一次：
                // 否则屏幕上可能留着按旧尺寸画出来的旧帧内容。
                if let Some(h) = self.hwnd {
                    platform::force_redraw(h);
                }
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
        egui::CentralPanel::default()
            .frame(
                // 不用 Frame 的 inner_margin：egui 里它只缩可用区、不挪内容起点，
                // 留白会全堆到右下角，标签条照样贴左边。四周留白改由 draw_panel 自己给。
                egui::Frame::NONE
                    .fill(self.panel_bg())
                    .corner_radius(radius),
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

/// 配置里实际用到的字体 key（只加载用得上的，省内存）
pub(crate) fn needed_fonts(cfg: &Config) -> Vec<String> {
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

pub(crate) fn font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(format!(
        "{}\\Fonts",
        std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())
    ))
}

/// 把一个字体文件 mmap 进来（不读进堆）：字体页变成 file-backed，用完可以还给系统，
/// 私有提交不再随字体文件大小膨胀。字体在 %SystemRoot%\Fonts 下，运行期不会被改写。
pub(crate) fn map_font_file(path: &std::path::Path) -> Option<std::sync::Arc<egui::FontData>> {
    let f = std::fs::File::open(path).ok()?;
    // SAFETY: 只读映射；映射对象本身被 Box::leak 成 'static，生命周期覆盖进程剩余时间
    let mm = unsafe { memmap2::Mmap::map(&f) }.ok()?;
    let leaked: &'static memmap2::Mmap = Box::leak(Box::new(mm));
    Some(std::sync::Arc::new(egui::FontData::from_static(
        &leaked[..],
    )))
}

/// 同一字体文件只映射一次（"默认（黑体）"和"黑体"都指向 simhei.ttf，原先会各读一份进堆）
pub(crate) fn font_from_cache(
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
pub(crate) fn build_fonts(keys: &[String]) -> (egui::FontDefinitions, Vec<String>) {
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
pub(crate) fn family_of(key: &str) -> egui::FontFamily {
    if key.is_empty() {
        egui::FontFamily::Proportional
    } else {
        egui::FontFamily::Name(key.to_owned().into())
    }
}
