use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const CONFIG_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layout {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dock {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BgMode {
    #[default]
    Color,
    Image,
}

/// 磁块悬停动效强度
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HoverFx {
    /// 不动效
    #[default]
    None,
    /// 轻量：上浮 + 微放大 + 投影 + 提亮
    Light,
    /// 立体加深：在上浮基础上加侧壁、描边发光、影子视差
    Deep,
}

/// 界面主题：深色 / 浅色（弹窗、菜单、控件跟着整体换肤）
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AppTheme {
    #[default]
    Dark,
    Light,
}

impl AppTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, AppTheme::Dark)
    }
    pub fn toggle(&mut self) {
        *self = if self.is_dark() {
            AppTheme::Light
        } else {
            AppTheme::Dark
        };
    }
    pub fn label(self) -> &'static str {
        if self.is_dark() {
            "深色"
        } else {
            "浅色"
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Action {
    Program {
        #[serde(default)]
        path: String,
        #[serde(default)]
        args: String,
    },
    Url {
        #[serde(default)]
        url: String,
    },
    Command {
        #[serde(default)]
        cmd: String,
    },
    Folder {
        #[serde(default)]
        path: String,
    },
}

impl Default for Action {
    fn default() -> Self {
        Action::Program {
            path: String::new(),
            args: String::new(),
        }
    }
}

impl Action {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Action::Program { .. } => "启动程序",
            Action::Url { .. } => "打开网址",
            Action::Command { .. } => "执行命令",
            Action::Folder { .. } => "打开目录",
        }
    }
    pub fn summary(&self) -> String {
        match self {
            Action::Program { path, args } => {
                if args.trim().is_empty() {
                    path.clone()
                } else {
                    format!("{} {}", path, args)
                }
            }
            Action::Url { url } => url.clone(),
            Action::Command { cmd } => cmd.clone(),
            Action::Folder { path } => path.clone(),
        }
    }
}

/// 磁贴：纯色块 + 自定义文字，不带图标
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tile {
    /// 显示文字（最多 8 个汉字），留空则按动作自动截取
    #[serde(default)]
    pub label: String,
    /// 背景色 RGBA（alpha 可透明）
    #[serde(default = "default_bg")]
    pub bg: [u8; 4],
    /// 文字色 RGBA
    #[serde(default = "default_fg")]
    pub fg: [u8; 4],
    /// 已废弃：字号/粗体/字体统一到全局设置，这里只为兼容旧配置保留
    #[serde(default)]
    pub font_size: f32,
    #[serde(default = "d_true")]
    pub bold: bool,
    #[serde(default)]
    pub font: String,
    /// 鼠标悬停备注
    #[serde(default)]
    pub remark: String,
    /// 是否显示备注（默认显示）
    #[serde(default = "d_true")]
    pub show_remark: bool,
    /// 旧版单色字段，仅用于迁移
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub action: Action,
}

fn default_bg() -> [u8; 4] {
    [70, 120, 200, 255]
}
fn default_fg() -> [u8; 4] {
    [255, 255, 255, 255]
}

impl Default for Tile {
    fn default() -> Self {
        Tile {
            label: String::new(),
            bg: default_bg(),
            fg: default_fg(),
            font_size: 0.0,
            bold: true,
            font: String::new(),
            remark: String::new(),
            show_remark: true,
            color: None,
            action: Action::default(),
        }
    }
}

impl Tile {
    /// 「空白磁块」：既没名字、动作里也没任何内容（0.9.25）。
    /// 这种块点开是空的、跑不了任何东西，主界面要画成半透明并给个「−」一键删掉。
    pub fn is_blank(&self) -> bool {
        if !self.label.trim().is_empty() {
            return false;
        }
        match &self.action {
            Action::Program { path, args } => path.trim().is_empty() && args.trim().is_empty(),
            Action::Url { url } => url.trim().is_empty(),
            Action::Command { cmd } => cmd.trim().is_empty(),
            Action::Folder { path } => path.trim().is_empty(),
        }
    }

    /// 底板透明度按比例压淡（只动背景 alpha，文字色不动）
    pub fn faded(&self, ratio: f32) -> Tile {
        let mut c = self.clone();
        c.bg[3] = (c.bg[3] as f32 * ratio.clamp(0.0, 1.0))
            .round()
            .clamp(0.0, 255.0) as u8;
        c
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Group {
    #[serde(default = "default_group_name")]
    pub name: String,
    /// 旧版标签单色字段，仅用于迁移
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// 分组标签文字颜色（带透明度）
    #[serde(default = "d_group_fg")]
    pub fg: [u8; 4],
    /// 分组标签底色（带透明度）
    #[serde(default = "d_group_tag_bg")]
    pub tag_bg: [u8; 4],
    /// 旧版分组字号 / 字体：已统一到全局设置里调，这里只为兼容旧配置保留
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font: String,
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

fn default_group_name() -> String {
    "常用".to_string()
}
fn default_group_color() -> [u8; 3] {
    [225, 230, 240]
}
fn d_group_fg() -> [u8; 4] {
    [255, 255, 255, 255]
}
/// 分组标签默认底色：半透明白，和竖条背景能分辨但不抢磁块
fn d_group_tag_bg() -> [u8; 4] {
    [235, 240, 250, 62]
}
/// 分组标签默认字号
fn d_group_fs() -> f32 {
    15.0
}

impl Default for Group {
    fn default() -> Self {
        Group {
            name: default_group_name(),
            color: None,
            fg: d_group_fg(),
            tag_bg: d_group_tag_bg(),
            font_size: 0.0,
            font: String::new(),
            tiles: Vec::new(),
        }
    }
}

fn d_u32() -> u32 {
    CONFIG_VERSION
}
fn d_layout() -> Layout {
    Layout::Vertical
}
fn d_cols() -> usize {
    2
}
fn d_rows() -> usize {
    10
}
fn d_tile() -> f32 {
    92.0
}
fn d_radius() -> f32 {
    10.0
}
/// 磁块间距 / 面板边距的默认值
fn d_gap() -> f32 {
    5.0
}
fn d_alpha() -> u8 {
    210
}
fn d_bg() -> [u8; 3] {
    [22, 30, 44]
}
fn d_font() -> f32 {
    20.0
}
fn d_font_color() -> [u8; 3] {
    [255, 255, 255]
}
fn d_tile_color() -> [u8; 3] {
    [70, 120, 200]
}
fn d_hotkey_toggle() -> String {
    "Ctrl+Alt+D".into()
}
fn d_hotkey_shot() -> String {
    "Ctrl+Alt+X".into()
}
fn d_save_dir() -> String {
    let mut p = dirs_pictures();
    p.push("MiniDesktop");
    p.to_string_lossy().to_string()
}

fn dirs_pictures() -> PathBuf {
    if let Ok(p) = std::env::var("USERPROFILE") {
        let mut d = PathBuf::from(p);
        d.push("Pictures");
        d
    } else {
        PathBuf::from(".")
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Config {
    #[serde(default = "d_u32")]
    pub version: u32,
    #[serde(default = "d_layout")]
    pub layout: Layout,
    #[serde(default = "d_cols")]
    pub cols: usize,
    #[serde(default = "d_rows")]
    pub rows: usize,
    #[serde(default = "d_tile")]
    pub tile_size: f32,
    /// 磁块宽（新版，支持矩形磁块）；<=0 时回落到 tile_size
    #[serde(default)]
    pub tile_w: f32,
    /// 磁块高
    #[serde(default)]
    pub tile_h: f32,
    #[serde(default = "d_radius")]
    pub tile_radius: f32,
    /// 每块磁贴是否处于"自定义尺寸"模式（false = 走三个预设之一）
    #[serde(default)]
    pub tile_custom: bool,
    /// 磁块与磁块之间的间距
    #[serde(default = "d_gap")]
    pub tile_gap: f32,
    /// 磁块与面板边缘的留白
    #[serde(default = "d_gap")]
    pub panel_pad: f32,
    /// 磁块悬停动效：无 / 轻量 / 立体加深
    #[serde(default)]
    pub hover_fx: HoverFx,
    /// 界面主题：深色（默认）/ 浅色
    #[serde(default)]
    pub theme: AppTheme,

    // ---- 背景 ----
    #[serde(default)]
    pub bg_mode: BgMode,
    #[serde(default)]
    pub bg_image: String,
    /// 壁纸遮罩浓度 0-255（越大越暗）
    #[serde(default = "d_mask")]
    pub bg_mask: u8,
    /// 壁纸模糊半径（像素）
    #[serde(default)]
    pub bg_blur: f32,
    /// 纯色背景
    #[serde(default = "d_bg")]
    pub bg_color: [u8; 3],
    /// 壁纸背景透明度 0-100：0 = 全透明，100 = 不透明（默认 100）
    #[serde(default = "d_bg_trans")]
    pub bg_transparency: u8,
    /// 旧版「背景不透明度」0-255，只用于迁移，不再写盘
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "bg_alpha")]
    pub bg_alpha_legacy: Option<u8>,

    // ---- 字体 / 磁贴默认样式 ----
    #[serde(default = "d_font")]
    pub font_size: f32,
    #[serde(default = "d_font_color")]
    pub font_color: [u8; 3],
    #[serde(default = "d_true")]
    pub font_shadow: bool,
    /// 磁块字体粗体（全局）
    #[serde(default = "d_true")]
    pub font_bold: bool,
    #[serde(default)]
    pub font_family: String,
    /// 分组标签字号（全局统一）
    #[serde(default = "d_group_fs")]
    pub group_font_size: f32,
    /// 分组标签字体 key（全局统一），空 = 默认（黑体）
    #[serde(default)]
    pub group_font_family: String,
    /// 新磁贴的默认背景色
    #[serde(default = "d_tile_color")]
    pub tile_color: [u8; 3],
    /// 磁贴整体不透明度 0-255
    #[serde(default = "d_alpha_full")]
    pub tile_alpha: u8,

    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub active_group: usize,
    #[serde(default = "d_hotkey_toggle")]
    pub hotkey_toggle: String,
    #[serde(default = "d_hotkey_shot")]
    pub hotkey_shot: String,
    #[serde(default = "d_save_dir")]
    pub shot_save_dir: String,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub pos: Option<(i32, i32)>,
    #[serde(default)]
    pub dock: Option<Dock>,
    /// 是否启用贴边自动隐藏
    #[serde(default = "d_true")]
    pub edge_hide: bool,
    /// 是否把面板锁定在最顶层（标题行图钉开关）。默认锁定，与旧版行为一致；
    /// 关掉后窗口回到普通 Z 序，其它程序可以盖住它。
    #[serde(default = "d_true")]
    pub always_on_top: bool,

    /// 竖版分组标签的统一高度（0.9.27）：App 每帧按字号与最长组名刷新，
    /// 让所有标签等长、短名上下留白。运行期缓存，不落盘。
    #[serde(skip)]
    pub pill_len_v: f32,
    /// 横版分组标签的统一宽度（0.9.27）：按真实字体实测刷新（不猜字宽），
    /// 8 个字母实测比 4 个汉字宽时自动按字母那一边统一。运行期缓存，不落盘。
    #[serde(skip)]
    pub pill_len_h: f32,
}

fn d_mask() -> u8 {
    70
}
fn d_alpha_full() -> u8 {
    255
}
/// 背景透明度默认 100 = 完全不透明
fn d_bg_trans() -> u8 {
    100
}
fn d_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Config {
            version: CONFIG_VERSION,
            layout: Layout::Vertical,
            cols: 2,
            rows: 10,
            tile_size: 92.0,
            tile_w: 92.0,
            tile_h: 92.0,
            tile_radius: 10.0,
            tile_custom: false,
            tile_gap: 5.0,
            panel_pad: 5.0,
            hover_fx: HoverFx::None,
            theme: AppTheme::Dark,
            bg_mode: BgMode::Color,
            bg_image: String::new(),
            bg_mask: 70,
            bg_blur: 0.0,
            bg_color: [22, 30, 44],
            bg_transparency: 100,
            bg_alpha_legacy: None,
            font_size: 20.0,
            font_color: [255, 255, 255],
            font_shadow: true,
            font_bold: true,
            font_family: String::new(),
            group_font_size: 15.0,
            group_font_family: String::new(),
            tile_color: [70, 120, 200],
            tile_alpha: 255,
            groups: vec![Group {
                name: "常用".into(),
                tiles: vec![
                    Tile {
                        label: "记事本".into(),
                        bg: [70, 120, 200, 255],
                        action: Action::Program {
                            path: "notepad.exe".into(),
                            args: String::new(),
                        },
                        ..Tile::default()
                    },
                    Tile {
                        label: "哔哩".into(),
                        bg: [251, 114, 153, 255],
                        action: Action::Url {
                            url: "https://www.bilibili.com".into(),
                        },
                        ..Tile::default()
                    },
                ],
                ..Group::default()
            }],
            active_group: 0,
            hotkey_toggle: d_hotkey_toggle(),
            hotkey_shot: d_hotkey_shot(),
            shot_save_dir: d_save_dir(),
            autostart: false,
            pos: None,
            dock: None,
            edge_hide: true,
            always_on_top: true,
            pill_len_v: 0.0,
            pill_len_h: 0.0,
        };
        c.fixup();
        c
    }
}

impl Config {
    pub fn config_path() -> PathBuf {
        let mut p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        p.pop();
        p.push("config.json");
        p
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<Config>(&s) {
                Ok(mut c) => {
                    c.fixup();
                    c
                }
                Err(e) => {
                    eprintln!("config.json 解析失败（{}），改用默认配置", e);
                    let c = Config::default();
                    c.save();
                    c
                }
            },
            Err(_) => {
                let c = Config::default();
                c.save();
                c
            }
        }
    }

    /// 兼容旧配置：旧版只有 color 一个单色字段
    pub fn fixup(&mut self) {
        self.version = CONFIG_VERSION;
        self.cols = self.cols.clamp(1, 30);
        self.rows = self.rows.clamp(1, 30);
        // 磁块宽高：老配置只有 tile_size（正方形），新配置分开存
        if self.tile_size <= 0.0 {
            self.tile_size = 92.0;
        }
        if self.tile_w <= 0.0 {
            self.tile_w = self.tile_size;
        }
        if self.tile_h <= 0.0 {
            self.tile_h = self.tile_size;
        }
        self.tile_w = self.tile_w.clamp(48.0, 220.0);
        self.tile_h = self.tile_h.clamp(36.0, 220.0);
        self.tile_size = self.tile_w;
        self.tile_radius = self.tile_radius.clamp(0.0, 60.0);
        self.tile_gap = self.tile_gap.clamp(0.0, 40.0);
        self.panel_pad = self.panel_pad.clamp(0.0, 40.0);
        // 旧版 bg_alpha（0-255 不透明度）迁移成新版 bg_transparency（0-100 透明度）
        if let Some(a) = self.bg_alpha_legacy.take() {
            self.bg_transparency = (a as i32 * 100 / 255).clamp(0, 100) as u8;
        }
        self.bg_transparency = self.bg_transparency.min(100);
        // 宽高只要不是三个预设之一，就当"自定义"模式，界面上直接显示宽高输入
        if !self.tile_custom {
            let on_preset = PRESET_SIZES
                .iter()
                .any(|(w, h)| (self.tile_w - *w).abs() < 1.0 && (self.tile_h - *h).abs() < 1.0);
            if !on_preset {
                self.tile_custom = true;
            }
        }
        self.font_size = self.font_size.clamp(8.0, 50.0);
        if self.group_font_size < 8.0 {
            self.group_font_size = d_group_fs();
        }
        self.group_font_size = self.group_font_size.clamp(8.0, 50.0);
        for g in self.groups.iter_mut() {
            let nm = fit_group_name(&g.name);
            g.name = nm;
            if g.name.trim().is_empty() {
                g.name = "常用".into();
            }
            if let Some(c) = g.color.take() {
                g.fg = [c[0], c[1], c[2], 255];
            }
            // 分组字号 / 字体已统一到全局设置，旧的分组级字段清掉
            g.font_size = 0.0;
            g.font.clear();
            if g.tag_bg == [0, 0, 0, 0] {
                g.tag_bg = d_group_tag_bg();
            }
            for t in g.tiles.iter_mut() {
                if let Some(c) = t.color.take() {
                    t.bg = [c[0], c[1], c[2], 255];
                }
                let lb: String = t.label.chars().take(TILE_NAME_MAX).collect();
                t.label = lb;
            }
        }
        if self.groups.is_empty() {
            self.groups.push(Group::default());
        }
        if self.active_group >= self.groups.len() {
            self.active_group = 0;
        }
    }

    /// 透明度（0 = 全透明，100 = 不透明）换算成 0-255 的 alpha
    pub fn bg_alpha_val(&self) -> u8 {
        let t = self.bg_transparency.min(100) as f32 / 100.0;
        ((t * 255.0).round() as i32).clamp(0, 255) as u8
    }

    pub fn save(&self) {
        let path = Self::config_path();
        match serde_json::to_string_pretty(self) {
            Ok(s) => {
                if let Err(e) = std::fs::write(&path, s) {
                    eprintln!("保存配置失败：{e}");
                }
            }
            Err(e) => eprintln!("序列化配置失败：{e}"),
        }
    }

    pub fn group(&self) -> Option<&Group> {
        self.groups
            .get(self.active_group.min(self.groups.len().saturating_sub(1)))
    }

    pub fn group_mut(&mut self) -> Option<&mut Group> {
        if self.groups.is_empty() {
            return None;
        }
        let i = self.active_group.min(self.groups.len() - 1);
        self.groups.get_mut(i)
    }

    /// 按当前全局默认值造一个新的空磁贴
    pub fn new_tile(&self) -> Tile {
        Tile {
            bg: [
                self.tile_color[0],
                self.tile_color[1],
                self.tile_color[2],
                255,
            ],
            fg: [
                self.font_color[0],
                self.font_color[1],
                self.font_color[2],
                255,
            ],
            font: self.font_family.clone(),
            ..Tile::default()
        }
    }

    /// 新建分组：标签底色随机、文字白色，域名按序号起
    pub fn new_group(&self, n: usize) -> Group {
        Group {
            name: format!("组{n}"),
            fg: [255, 255, 255, 255],
            tag_bg: rand_tag_bg(),
            ..Group::default()
        }
    }

    /// 当前分组已用的行数（含一个"+新增"空位），不超过设定行数
    pub fn used_rows(&self) -> f32 {
        let cols = self.cols.max(1) as usize;
        let rows = self.rows.max(1) as usize;
        let n = self.group().map(|g| g.tiles.len()).unwrap_or(0) + 1;
        let n = n.min(cols * rows);
        n.div_ceil(cols).max(1) as f32
    }

    /// 分组标签字号（全局统一，默认 15）
    pub fn group_fs(&self) -> f32 {
        if self.group_font_size >= 8.0 {
            self.group_font_size.clamp(8.0, 50.0)
        } else {
            d_group_fs()
        }
    }

    /// 竖版分组条宽度（随标签字号变宽，保证字不被裁）
    pub fn strip_w(&self) -> f32 {
        (self.group_fs() + 11.0).max(24.0)
    }

    /// 横版分组条高度（0.9.17：再压一档，15 号字配 24 高）
    pub fn strip_h(&self) -> f32 {
        (self.group_fs() + 9.0).max(22.0)
    }

    /// 网格内容行数：放下所有磁块（含末尾 + 槽）实际需要的行数。
    /// 只按内容算，不再按「行数」设置撑高，所以面板高度/宽度总是贴着磁块自适应；
    /// 磁块再多也不会被面板边界截掉，超出可视范围的部分靠滚动条滚动查看。
    pub fn grid_rows(&self) -> usize {
        let cols = self.cols.max(1);
        let n = self.group().map(|g| g.tiles.len()).unwrap_or(0) + 1;
        n.div_ceil(cols).max(1)
    }

    /// 网格实际要画的列数
    pub fn grid_cols(&self) -> usize {
        self.cols.max(1)
    }

    /// 一屏最多显示的行数：内容行数、设定行数、10 行上限三者取小（超出就出滚动条）
    pub fn view_rows(&self) -> usize {
        self.grid_rows().min(self.rows.max(1)).min(GRID_MAX_ROWS)
    }

    /// 一屏最多显示的列数
    pub fn view_cols(&self) -> usize {
        self.grid_cols().min(GRID_MAX_COLS)
    }

    /// 行数超出可视范围 → 需要竖向滚动条
    pub fn need_vbar(&self) -> bool {
        self.grid_rows() > self.view_rows()
    }

    /// 列数超出可视范围 → 需要横向滚动条
    pub fn need_hbar(&self) -> bool {
        self.grid_cols() > self.view_cols()
    }

    /// 面板尺寸。
    /// 左右边距（panel_pad）的基准：左侧量到分组标签条外沿、右侧量到最右一列磁块外沿，
    /// 所以两边留白恒等；标签条与磁块之间是固定留白（MID_GAP），不跟着边距一起变，
    /// 这样调左右边距只会让两侧边框同步增减。
    /// 上下内边距固定（VPAD），不开放调节。
    /// 宽高都把 tile_gap 算进去了，间距调大时面板跟着长，磁块不会被面板裁掉。
    /// 可视区（一屏最多 10 行 / 10 列那一块）的宽高
    pub fn view_w(&self) -> f32 {
        let gap = self.tile_gap.clamp(0.0, 40.0);
        let cols = self.view_cols() as f32;
        cols * self.tile_w.max(1.0) + (cols - 1.0) * gap
    }

    pub fn view_h(&self) -> f32 {
        let gap = self.tile_gap.clamp(0.0, 40.0);
        let rows = self.view_rows() as f32;
        rows * self.tile_h.max(1.0) + (rows - 1.0) * gap
    }

    pub fn panel_size(&self) -> (f32, f32) {
        let gap = self.tile_gap.clamp(0.0, 40.0);
        let pad = self.panel_pad.clamp(0.0, 40.0);
        let strip_h = self.strip_h();
        let rows = self.view_rows() as f32;
        let th = self.tile_h.max(1.0);
        let grid_h = rows * th + (rows - 1.0) * gap;
        match self.layout {
            // 竖版：pad | 标签条 | MID | 磁块 | 滚动条通道；竖向：标题 24 + pad + 内容
            // 高度以磁块为基准（0.9.22）：标签再多也不撑高面板，放不下的标签在条内滚动；
            // 只有磁块比第一个标签还矮时，才按第一个标签的高度兜底。
            Layout::Vertical => (
                self.panel_w(),
                self.strip_avail_h()
                    + pad
                    + TITLE_H
                    + VPAD * 3.0
                    + if self.need_hbar() { GRID_BAR } else { 0.0 },
            ),
            // 横版：标签条已经和设置/关闭按钮同处标题行，不再单独占一行高度
            // 宽度同理：内容宽与最小宽（第一个标签 + 留白 + 右侧按钮区）取大，
            // 标签再多也不会把面板撑宽，超出的部分在标签条内滚动。
            Layout::Horizontal => (
                self.panel_w(),
                grid_h
                    + pad
                    + TITLE_H.max(strip_h)
                    + VPAD * 3.0
                    + if self.need_vbar() { GRID_BAR } else { 0.0 },
            ),
        }
    }

    /// 面板宽：磁块内容宽与最小宽取大，另外还要保证标题行放得下
    /// 「按钮（按折叠态兜底）+ 拖动区」——否则单列磁块时按钮排会占满整行，
    /// 窗口连一处能按住的空白都没有（0.9.24）。
    fn panel_w(&self) -> f32 {
        let gap = self.tile_gap.clamp(0.0, 40.0);
        let pad = self.panel_pad.clamp(0.0, 40.0);
        let cols = self.view_cols() as f32;
        let grid_w = cols * self.tile_w.max(1.0) + (cols - 1.0) * gap;
        let bar = if self.need_vbar() || self.need_hbar() {
            GRID_BAR
        } else {
            0.0
        };
        match self.layout {
            Layout::Vertical => (pad * 2.0 + self.strip_w() + MID_GAP + grid_w + bar)
                .max(pad + TITLE_BTNS_MINI_W + TITLE_DRAG_MIN),
            Layout::Horizontal => (grid_w + pad * 2.0 + bar).max(self.panel_min_w()),
        }
    }

    /// 标题行按钮的排布：按「面板宽 - 边距 - 标签条至少要占的那段 - 按钮区」还剩多少，
    /// 决定能不能摆全排（0.9.24）。不能只看「边距外有多宽」——横版标签条也占标题行，
    /// 只看总宽会在边界上把拖动区挤到 48 以下，所以直接按"假设用某档按钮还剩多少拖动区"判。
    pub fn title_mode(&self) -> TitleMode {
        let pad = self.panel_pad.clamp(0.0, 40.0);
        let need = if self.layout == Layout::Horizontal {
            STRIP_ADD_H
        } else {
            self.strip_w()
        };
        let room = |bw: f32| (self.panel_w() - pad * 2.0 - need - bw).max(0.0);
        if room(TITLE_BTNS_W) + 0.01 >= TITLE_DRAG_MIN {
            TitleMode::Full
        } else if room(TITLE_BTNS_MINI_W) + 0.01 >= TITLE_DRAG_MIN {
            TitleMode::Mini
        } else {
            TitleMode::Tiny
        }
    }

    /// 当前排布下按钮区占的宽度
    pub fn title_btns_w(&self) -> f32 {
        match self.title_mode() {
            TitleMode::Full => TITLE_BTNS_W,
            TitleMode::Mini => TITLE_BTNS_MINI_W,
            TitleMode::Tiny => TITLE_BTNS_TINY_W,
        }
    }

    /// 标题行里留给拖窗口的净宽（竖版：整行扣掉按钮；横版还要扣掉标签条能占的那段）
    pub fn title_drag_room(&self) -> f32 {
        let pad = self.panel_pad.clamp(0.0, 40.0);
        (self.panel_w() - pad * 2.0 - self.strip_avail_w() - self.title_btns_w()).max(0.0)
    }

    /// 横版面板最小宽度：第一个标签 + 拖动区留白 + 右侧一排按钮，两边再各自留边距。
    /// 另外还要多留两个翻页箭头的宽度：标签多到要分页时，只剩一个标签也得分得下箭头，
    /// 否则箭头会被面板右边裁掉。按钮按折叠态（56）兜底，窄面板不会被按钮排撑胖。
    pub fn panel_min_w(&self) -> f32 {
        let pad = self.panel_pad.clamp(0.0, 40.0);
        pad * 2.0
            + self.first_pill_w()
            + 2.0 * STRIP_ARROW
            + 2.0 * STRIP_GAP
            + TITLE_DRAG_MIN
            + TITLE_BTNS_MINI_W
    }

    /// 第一个分组标签的高度（竖版面板高度的兜底基准）
    pub fn first_pill_h(&self) -> f32 {
        self.groups
            .first()
            .map(|g| self.pill_h(g))
            .unwrap_or(STRIP_ADD_V)
    }

    /// 第一个分组标签的宽度（横版面板最小宽度的基准）
    pub fn first_pill_w(&self) -> f32 {
        self.groups
            .first()
            .map(|g| self.pill_w(g))
            .unwrap_or(STRIP_ADD_H)
    }

    /// 竖版标签条能用的净内容高：磁块高为基准，磁块比第一个标签还矮时按标签兜底
    pub fn strip_avail_h(&self) -> f32 {
        self.view_h().max(self.first_pill_h())
    }

    /// 横版标签条能用的宽度：最多铺到「按钮区 + 拖动区」左侧
    pub fn strip_avail_w(&self) -> f32 {
        let pad = self.panel_pad.clamp(0.0, 40.0);
        (self.panel_w() - pad * 2.0 - self.title_btns_w() - TITLE_DRAG_MIN).max(STRIP_ADD_H)
    }

    /// 竖版分组标签的统一高度（0.9.27）。所有分组标签等长，短名上下留白。
    /// 下限是「4 个汉字」的行数；组名里的字符更多（比如 7 个字母的 Windows）时按更长的走，
    /// 由 `App::refresh_pill_lens` 每帧算好写进 `pill_len_v`。
    pub fn pill_h(&self, _g: &Group) -> f32 {
        let base = self.pill_units().max(4.0) * self.group_fs() + 10.0;
        if self.pill_len_v > 0.0 {
            self.pill_len_v.max(base)
        } else {
            base
        }
    }

    /// 横版分组标签的统一宽度（0.9.27）。下限是「4 个汉字」的实测宽，组名实测更宽时按更宽的走。
    pub fn pill_w(&self, _g: &Group) -> f32 {
        let base = self.pill_units().max(4.0) * self.group_fs() + 16.0;
        if self.pill_len_h > 0.0 {
            self.pill_len_h.max(base)
        } else {
            base
        }
    }

    /// 当前最长分组名占几行（竖版一个字符一行，按字符数算）
    pub fn pill_units(&self) -> f32 {
        self.groups
            .iter()
            .map(|g| fit_group_name(&g.name).chars().count())
            .max()
            .unwrap_or(1) as f32
    }

    /// 标签条一次能放下几个标签（含"+"）：按可用空间动态算，超出就在条内滚动。
    /// 0.9.22 起不再用固定上限（旧版竖版 10 / 横版 3，横版 4 个分组就要翻页），
    /// 而是剪掉两个翻页箭头的位置后，取「任意连续 k 个标签都放得下」的最大 k，
    /// 这样翻到任何一页都把条撑不出面板。
    pub fn strip_cap(&self, vertical: bool) -> usize {
        let mut sizes: Vec<f32> = self
            .groups
            .iter()
            .map(|g| {
                if vertical {
                    self.pill_h(g)
                } else {
                    self.pill_w(g)
                }
            })
            .collect();
        sizes.push(if vertical { STRIP_ADD_V } else { STRIP_ADD_H });
        let avail = if vertical {
            self.strip_avail_h()
        } else {
            self.strip_avail_w()
        };
        let n = sizes.len();
        if n <= 1 {
            return 1;
        }
        if max_window_sum(&sizes, n, STRIP_GAP) <= avail {
            return n;
        }
        // 放不下就要出上下/左右两个翻页箭头，先把它们占的位置扣掉
        let inner = (avail - 2.0 * STRIP_ARROW - 2.0 * STRIP_GAP).max(1.0);
        for k in (1..n).rev() {
            if max_window_sum(&sizes, k, STRIP_GAP) <= inner {
                return k;
            }
        }
        1
    }

    /// 标签条在"高度方向"实际占多少：竖版是左侧标签列的总高，
    /// 横版标签条已经并进标题行，只按单个标签高度算（别拿竖版那套堆叠高度）。
    pub fn strip_need_h(&self) -> f32 {
        match self.layout {
            Layout::Vertical => self.strip_stack_h(),
            Layout::Horizontal => self.strip_h(),
        }
    }

    /// 竖版标签条需要的总高度：取所有"窗口"里最高的那个，滚动时面板不再变高
    fn strip_stack_h(&self) -> f32 {
        let mut sizes: Vec<f32> = self.groups.iter().map(|g| self.pill_h(g)).collect();
        sizes.push(STRIP_ADD_V);
        let win = self.strip_cap(true);
        let mut h = max_window_sum(&sizes, win, STRIP_GAP);
        if sizes.len() > win {
            h += 2.0 * STRIP_ARROW + 2.0 * STRIP_GAP;
        }
        h
    }
}

/// 面板上下内边距（固定，界面上不开放调节）
pub const VPAD: f32 = 8.0;
/// 一屏最多显示的行 / 列（超出就出滚动条）
pub const GRID_MAX_ROWS: usize = 10;
pub const GRID_MAX_COLS: usize = 10;
/// 滚动条占用的窄通道宽度（自绘滚动条画在这里）
pub const GRID_BAR: f32 = 10.0;
/// 面板标题行（齿轮/关闭那一行）占的高度
/// 0.9.17：标题行按行内 interact_size=18 压缩后，实际占位 = 标签条 24 + 间距 9，
/// 公式里按 24 算下限，真实高度由 ui_grid 实测的 grid_off 兜底（不会再裁磁块）。
pub const TITLE_H: f32 = 24.0;
/// 分组标签条与磁块之间的固定留白（不随左右边距变化）
pub const MID_GAP: f32 = 6.0;

pub const TILE_NAME_MAX: usize = 8;
/// 分组名的显示宽度上限，按「半角单位」算（0.9.27）：汉字/全角算 2，半角字母算 1。
/// 8 单位 = 4 个汉字 = 8 个英文字母，两种写法在标签里占一样宽。
pub const GROUP_UNITS_MAX: usize = 8;
/// 分组名的字符数硬上限：纯半角时能放进 8 个字母；汉字由 `fit_group_name` 按单位裁到 4 个
pub const GROUP_NAME_MAX: usize = 8;

/// 一个字符占几个半角单位：CJK、全角标点、常见 emoji 算 2，其余算 1
pub fn char_units(c: char) -> usize {
    let u = c as u32;
    let wide = matches!(u,
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD);
    if wide {
        2
    } else {
        1
    }
}

/// 按显示宽度裁分组名：累计单位超过 `GROUP_UNITS_MAX` 就停（不切半个字）。
/// 结果就是「最多 4 个汉字 或 8 个字母 或 中英混排共 8 单位」。
pub fn fit_group_name(s: &str) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for c in s.chars() {
        let u = char_units(c);
        if used + u > GROUP_UNITS_MAX {
            break;
        }
        used += u;
        out.push(c);
    }
    out
}

/// 分组名当前的显示宽度（单位数），给输入框的 n/8 计数用
pub fn group_name_units(s: &str) -> usize {
    s.chars().map(char_units).sum()
}

// ---- 分组标签条 ----
/// 标签条一次露几个不再写死（0.9.22）：按 `strip_cap` 用可用宽/高动态算，放不下就出翻页箭头。
/// 标签之间的间隙
pub const STRIP_GAP: f32 = 4.0;
/// 滚动箭头按钮的边长（0.9.17 随标题行压缩）
pub const STRIP_ARROW: f32 = 16.0;
/// 竖版"+"占位的大小
pub const STRIP_ADD_V: f32 = 26.0;
/// 横版"+"占位的宽度（0.9.17 随标签条压窄）
pub const STRIP_ADD_H: f32 = 22.0;
/// 标题行右侧按钮区总宽：＋ / 主题 / 设置 / 图钉 / 关闭 五个 24×16 按钮，
/// 之间是 add_space 8，即 5×24 + 4×8 = 152。
/// 收到 152 是为了竖版单列能回到「左边距 + 按钮排 = 左边距 + 标签条 + MID + 磁块 + 滚动条通道」
/// 的 162 宽，右边不用再多出 8px 的空档。
pub const TITLE_BTNS_W: f32 = 152.0;
/// 窄面板折叠态按钮区宽：「⋯」+ 8 + 「×」= 56（0.9.24）
pub const TITLE_BTNS_MINI_W: f32 = 56.0;
/// 极窄面板只剩「×」
pub const TITLE_BTNS_TINY_W: f32 = 24.0;
/// 标题行必须留出的拖动区宽度：面板再窄也不能把这条吃掉
pub const TITLE_DRAG_MIN: f32 = 48.0;
/// 横版标签条与按钮区之间的空档：标签最多铺到「+」号再往左这么多
pub const STRIP_RIGHT_GAP: f32 = 30.0;

/// 标题行右侧按钮的三种排布（按面板可用宽自适应折叠）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleMode {
    /// 五个按钮全排
    Full,
    /// 折叠成「⋯ + ×」，其余进 ⋯ 菜单
    Mini,
    /// 只剩「×」
    Tiny,
}

/// 磁块尺寸预设：大 / 小 / 卡片
pub const PRESET_SIZES: [(f32, f32); 3] = [(120.0, 120.0), (80.0, 80.0), (120.0, 60.0)];

/// 长度为 win 的滑动窗口里最大的元素和（用于给标签条预留稳定的空间）
fn max_window_sum(sizes: &[f32], win: usize, gap: f32) -> f32 {
    if sizes.is_empty() {
        return 0.0;
    }
    let win = win.clamp(1, sizes.len());
    let mut best: f32 = 0.0;
    for s in 0..=(sizes.len() - win) {
        let sum: f32 = sizes[s..s + win].iter().sum::<f32>() + gap * (win as f32 - 1.0);
        best = best.max(sum);
    }
    best
}

/// 随机标签底色：中等饱和、偏暗一点，白字压上去看得清
pub fn rand_tag_bg() -> [u8; 4] {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
        ^ (std::process::id() as u64).wrapping_mul(0x1000_0001);
    let mut x = seed | 1;
    // xorshift64
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    let h = (x % 360) as f32 / 360.0;
    let [r, g, b] = hsv_to_rgb(h, 0.55, 0.62);
    [r, g, b, 205]
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h6 = (h.fract() * 6.0).clamp(0.0, 6.0);
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// 可选字体族（key, 显示名, 字体文件名）。key 为空表示默认字体。
pub const FONT_LIST: &[(&str, &str, &str)] = &[
    ("", "默认（黑体）", "simhei.ttf"),
    ("heiti", "黑体", "simhei.ttf"),
    ("yahei", "微软雅黑", "msyh.ttc"),
    ("deng", "等线", "Deng.ttf"),
    ("song", "宋体", "simsun.ttc"),
    ("kai", "楷体", "simkai.ttf"),
    ("fang", "仿宋", "simfang.ttf"),
    ("consolas", "Consolas", "consola.ttf"),
];

pub fn font_file(key: &str) -> &'static str {
    FONT_LIST
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, _, f)| *f)
        .unwrap_or("simhei.ttf")
}

pub fn font_label(key: &str) -> &'static str {
    FONT_LIST
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, l, _)| *l)
        .unwrap_or("默认（黑体）")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Config {
        Config::default()
    }

    fn group_with(n: usize) -> Group {
        let mut g = Group::default();
        g.tiles = (0..n).map(|_| Tile::default()).collect();
        g
    }

    // ---------- fixup：旧配置兼容 ----------

    #[test]
    fn fixup_fills_tile_w_h_from_tile_size() {
        let mut c = base();
        c.tile_size = 100.0;
        c.tile_w = 0.0;
        c.tile_h = 0.0;
        c.fixup();
        assert_eq!(c.tile_w, 100.0);
        assert_eq!(c.tile_h, 100.0);
        assert_eq!(c.tile_size, 100.0, "tile_size 应该回写成 tile_w");
    }

    #[test]
    fn fixup_clamps_out_of_range_values() {
        let mut c = base();
        c.cols = 0;
        c.rows = 99;
        c.tile_w = 9999.0;
        c.tile_h = 1.0;
        c.tile_radius = 999.0;
        c.tile_gap = 999.0;
        c.panel_pad = -5.0;
        c.font_size = 999.0;
        c.group_font_size = 1.0;
        c.fixup();
        assert_eq!(c.cols, 1);
        assert_eq!(c.rows, 30);
        assert_eq!(c.tile_w, 220.0);
        assert_eq!(c.tile_h, 36.0);
        assert_eq!(c.tile_radius, 60.0);
        assert_eq!(c.tile_gap, 40.0);
        assert_eq!(c.panel_pad, 0.0);
        assert_eq!(c.font_size, 50.0);
        assert_eq!(c.group_font_size, 15.0, "低于 8 时回落到默认 15");
    }

    #[test]
    fn fixup_migrates_legacy_bg_alpha() {
        // 口径（用户 2026-12 定的）：bg_transparency 0 = 全透明，100 = 不透明，
        // 方向与旧版 bg_alpha（0-255 不透明度）一致，所以是线性同比缩放。
        let mut c = base();
        c.bg_alpha_legacy = Some(255);
        c.fixup();
        assert_eq!(c.bg_transparency, 100, "255 = 完全不透明 → 100");
        assert!(c.bg_alpha_legacy.is_none(), "迁移完要 take 掉");

        let mut c2 = base();
        c2.bg_alpha_legacy = Some(0);
        c2.fixup();
        assert_eq!(c2.bg_transparency, 0, "0 = 全透明 → 0");

        let mut c3 = base();
        c3.bg_alpha_legacy = Some(128);
        c3.fixup();
        assert_eq!(c3.bg_transparency, 50, "128/255 ≈ 一半 → 50");
    }

    #[test]
    fn fixup_keeps_transparency_in_range() {
        let mut c = base();
        c.bg_transparency = 200;
        c.fixup();
        assert_eq!(c.bg_transparency, 100);
    }

    #[test]
    fn fixup_detects_custom_tile_size() {
        let mut c = base();
        c.tile_custom = false;
        c.tile_w = 100.0;
        c.tile_h = 100.0;
        c.fixup();
        assert!(c.tile_custom, "非三个预设之一 → 自动当自定义");

        let mut c2 = base();
        c2.tile_custom = false;
        c2.tile_w = 120.0;
        c2.tile_h = 60.0;
        c2.fixup();
        assert!(!c2.tile_custom, "正好是卡片预设 → 不标自定义");
    }

    #[test]
    fn fixup_repairs_groups() {
        // 空分组 → 补一个
        let mut c = base();
        c.groups.clear();
        c.fixup();
        assert_eq!(c.groups.len(), 1);

        // 名字超长截断、纯空格兜底、active_group 越界归零
        let mut g = Group::default();
        g.name = "一二三四五六七".into();
        let mut c2 = base();
        c2.groups = vec![g];
        c2.active_group = 9;
        c2.fixup();
        assert_eq!(c2.active_group, 0);
        assert_eq!(c2.groups[0].name.chars().count(), 4);

        let mut blank = Group::default();
        blank.name = "   ".into();
        let mut c3 = base();
        c3.groups = vec![blank];
        c3.fixup();
        assert_eq!(c3.groups[0].name, "常用");
    }

    #[test]
    fn fixup_trims_tile_label() {
        let mut t = Tile::default();
        t.label = "0123456789ABC".into();
        let mut g = Group::default();
        g.tiles = vec![t];
        let mut c = base();
        c.groups = vec![g];
        c.fixup();
        assert_eq!(c.groups[0].tiles[0].label.chars().count(), TILE_NAME_MAX);
    }

    // ---------- panel_size：面板必须装得下内容 ----------

    #[test]
    fn vertical_width_is_pad_plus_strip_plus_grid() {
        let mut c = base();
        c.layout = Layout::Vertical;
        let (w, _) = c.panel_size();
        let expect = c.panel_pad * 2.0 + c.strip_w() + MID_GAP + c.view_w();
        assert!((w - expect).abs() < 0.01, "w={w} expect={expect}");
    }

    #[test]
    fn vertical_height_always_fits_grid() {
        // 这是 0.9.10 修过的坑：面板高度必须 >= 网格高度 + 标题行 + 上下留白
        let mut c = base();
        c.layout = Layout::Vertical;
        for n in [1usize, 3, 7, 15] {
            c.groups = vec![group_with(n)];
            let (_, h) = c.panel_size();
            let need = c.view_h() + TITLE_H + VPAD;
            assert!(h >= need, "n={n} h={h} need={need}");
        }
    }

    #[test]
    fn pad_only_shifts_both_sides() {
        let mut c = base();
        c.layout = Layout::Vertical;
        c.panel_pad = 5.0;
        let (w1, _) = c.panel_size();
        c.panel_pad = 15.0;
        let (w2, _) = c.panel_size();
        assert!((w2 - w1 - 20.0).abs() < 0.01, "边距 +10 应该让宽度 +20");
    }

    #[test]
    fn one_more_row_adds_one_tile_plus_gap() {
        let mut c = base();
        c.layout = Layout::Vertical;
        c.cols = 2;
        c.rows = 10;
        c.groups = vec![group_with(2)]; // + 号槽 → 2 行
        let (_, h2) = c.panel_size();
        c.groups = vec![group_with(4)]; // 3 行... 4+1=5 → 3 行
        let (_, h3) = c.panel_size();
        let step = c.tile_h + c.tile_gap;
        assert!((h3 - h2).abs() < 0.01 || (h3 - h2 - step).abs() < 0.01);
    }

    #[test]
    fn vertical_caps_at_ten_rows_with_bar() {
        let mut c = base();
        c.layout = Layout::Vertical;
        c.cols = 1;
        c.rows = 10;
        c.groups = vec![group_with(20)];
        assert_eq!(c.view_rows(), GRID_MAX_ROWS, "一屏最多 10 行");
        assert!(c.need_vbar(), "超出 10 行必须出竖向滚动条");
        // 竖向滚动条占的是宽度那条窄通道，高度不额外加
        let (w, h) = c.panel_size();
        let expect_h = c.view_h() + c.panel_pad + TITLE_H + VPAD * 3.0;
        assert!((h - expect_h).abs() < 0.01, "h={h} expect={expect_h}");
        // 宽度 = 内容列宽与「左边距 + 折叠按钮区 + 拖动区」取大（0.9.24：按钮按折叠态算）
        let expect_w = (c.panel_pad * 2.0 + c.strip_w() + MID_GAP + c.view_w() + GRID_BAR)
            .max(c.panel_pad + c.title_btns_w() + TITLE_DRAG_MIN);
        assert!((w - expect_w).abs() < 0.01, "w={w} expect={expect_w}");
    }

    #[test]
    fn horizontal_caps_at_ten_cols_with_bar() {
        let mut c = base();
        c.layout = Layout::Horizontal;
        c.cols = 12;
        c.rows = 10;
        c.groups = vec![group_with(11)];
        assert_eq!(c.view_cols(), GRID_MAX_COLS);
        assert!(c.need_hbar());
        let (w, _) = c.panel_size();
        let expect = c.view_w() + c.panel_pad * 2.0 + GRID_BAR;
        assert!((w - expect).abs() < 0.01, "w={w} expect={expect}");
    }

    #[test]
    fn horizontal_height_ignores_vertical_strip_stack() {
        // 0.9.10 修的另一个坑：横版面板高度不能被竖版"标签列堆叠高度"撑高
        let mut c = base();
        c.layout = Layout::Horizontal;
        c.cols = 12;
        c.groups = vec![group_with(11)];
        let (_, h) = c.panel_size();
        let expect = c.tile_h + c.panel_pad + TITLE_H.max(c.strip_h()) + VPAD * 3.0;
        assert!((h - expect).abs() < 0.01, "h={h} expect={expect}");
        assert!(h < 200.0, "横版单行不该有几百像素的空白，h={h}");
    }

    #[test]
    fn view_size_matches_grid_for_one_screen() {
        let mut c = base();
        c.cols = 2;
        c.groups = vec![group_with(3)];
        // 4 个槽 / 2 列 = 2 行
        assert_eq!(c.grid_rows(), 2);
        let expect_h = 2.0 * c.tile_h + c.tile_gap;
        assert!((c.view_h() - expect_h).abs() < 0.01);
    }

    // ---------- 0.9.22：极限布局（标签多不撑面板 / 最小宽高口径） ----------

    fn groups_named(names: &[&str]) -> Vec<Group> {
        names
            .iter()
            .map(|n| {
                let mut g = Group::default();
                g.name = (*n).into();
                g
            })
            .collect()
    }

    const MANY_NAMES: [&str; 12] = [
        "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "甲", "乙",
    ];

    #[test]
    fn vertical_height_ignores_pill_stack() {
        // 分组 12 个也不会把面板撑高，高度只按磁块算（放不下的标签在条内滚动）
        let mut few = base();
        few.layout = Layout::Vertical;
        few.cols = 4;
        few.rows = 5;
        few.groups = groups_named(&["一"]);
        let (_, h_few) = few.panel_size();

        let mut many = base();
        many.layout = Layout::Vertical;
        many.cols = 4;
        many.rows = 5;
        many.groups = groups_named(&MANY_NAMES);
        let (_, h_many) = many.panel_size();

        assert!(
            (h_few - h_many).abs() < 0.01,
            "标签数不该影响面板高度 h_few={h_few} h_many={h_many}"
        );
        let expect = many.strip_avail_h() + many.panel_pad + TITLE_H + VPAD * 3.0;
        assert!((h_many - expect).abs() < 0.01, "h={h_many} expect={expect}");
        assert!(
            many.strip_cap(true) < 13,
            "12 个标签塞不进磁块高度，必须分页 cap={}",
            many.strip_cap(true)
        );
    }

    #[test]
    fn vertical_height_falls_back_to_first_pill() {
        // 磁块只有一行且很矮时，按第一个标签的高度兜底
        let mut c = base();
        c.layout = Layout::Vertical;
        c.cols = 4;
        c.rows = 5;
        c.tile_h = 10.0;
        c.groups = groups_named(&["一二三四"]); // 4 字 → 4×15+10 = 70
        let (_, h) = c.panel_size();
        let first = c.first_pill_h();
        assert!((first - 70.0).abs() < 0.01, "first={first}");
        assert!(
            (c.strip_avail_h() - first).abs() < 0.01,
            "磁块比标签矮，取标签高"
        );
        let expect = first + c.panel_pad + TITLE_H + VPAD * 3.0;
        assert!((h - expect).abs() < 0.01, "h={h} expect={expect}");
    }

    #[test]
    fn vertical_single_column_keeps_title_buttons_fitting() {
        // 竖版单列：磁块比标题行那排按钮还窄时，面板宽要按按钮排撑开，
        // 否则标题行会溢出、窗口被 over 逻辑追加宽度，右侧又空出一条
        let mut c = base();
        c.layout = Layout::Vertical;
        c.cols = 1;
        c.rows = 8;
        c.tile_w = 60.0;
        c.panel_pad = 10.0;
        c.tile_gap = 10.0;
        c.groups = groups_named(&["常用软件"]);
        let (w, _) = c.panel_size();
        // 0.9.24：窄面板把 ＋/主题/设置/图钉 收进 ⋯ 菜单，标题行不再要求整排按钮宽，
        // 只要「边距 + 折叠按钮区 + 一段拖窗口的空白」放得下即可 —— 这 48px 就是可拖区。
        let title_row = c.panel_pad + c.title_btns_w() + TITLE_DRAG_MIN;
        assert!(
            w + 0.01 >= title_row,
            "竖版单列宽 {w} 小于标题行宽 {title_row}"
        );
        assert!(
            c.title_drag_room() + 0.01 >= TITLE_DRAG_MIN,
            "竖版单列拖动区只有 {}，至少要有 {TITLE_DRAG_MIN}",
            c.title_drag_room()
        );
        // 左边距 + 标签条 + MID_GAP + 磁块 不能超过面板宽，否则标签条会被窗口左边缘切掉
        let content = c.panel_pad + c.strip_w() + MID_GAP + c.view_w();
        assert!(content + 0.01 < w, "content={content} 溢出面板宽 {w}");
    }

    #[test]
    fn horizontal_width_has_first_pill_floor() {
        // 横版最小宽度 = 边距×2 + 第一个标签宽 + 30 空档 + 右侧按钮区
        let mut c = base();
        c.layout = Layout::Horizontal;
        c.cols = 1;
        c.rows = 1;
        c.tile_w = 40.0;
        c.panel_pad = 6.0;
        c.groups = groups_named(&["网站"]);
        let (w, _) = c.panel_size();
        let expect = 6.0 * 2.0
            + c.first_pill_w()
            + 2.0 * STRIP_ARROW
            + 2.0 * STRIP_GAP
            + TITLE_DRAG_MIN
            + TITLE_BTNS_MINI_W;
        assert!((w - expect).abs() < 0.01, "w={w} expect={expect}");
        assert!(
            c.first_pill_w() >= 4.0 * c.group_fs() + 16.0,
            "第一个标签宽要有下限（4 个汉字宽）"
        );
    }

    #[test]
    fn all_group_pills_share_one_size() {
        // 0.9.27：不论名字几个字，竖版高度 / 横版宽度都统一成「4 个汉字」那一条线
        let mut c = base();
        c.groups = groups_named(&["一", "常用软件", "Windows"]);
        let h0 = c.pill_h(&c.groups[0]);
        let w0 = c.pill_w(&c.groups[0]);
        for g in &c.groups {
            assert!((c.pill_h(g) - h0).abs() < 0.01, "标签高不齐: {}", g.name);
            assert!((c.pill_w(g) - w0).abs() < 0.01, "标签宽不齐: {}", g.name);
        }
        // 一字的短名也要撑到 4 字基准，不许比 4 字窄
        assert!(h0 + 0.01 >= 4.0 * c.group_fs() + 10.0, "h={h0}");
        assert!(w0 + 0.01 >= 4.0 * c.group_fs() + 16.0, "w={w0}");
    }

    #[test]
    fn group_name_limits_by_display_units() {
        // 汉字算 2 单位、字母算 1 单位，上限 8 单位 = 4 汉字 = 8 字母
        assert_eq!(fit_group_name("一二三四五六"), "一二三四");
        assert_eq!(fit_group_name("常用软件"), "常用软件");
        assert_eq!(fit_group_name("Windows"), "Windows");
        assert_eq!(fit_group_name("Windows10"), "Windows1");
        assert_eq!(fit_group_name("软件AB"), "软件AB");
        assert_eq!(fit_group_name("软件ABCD"), "软件ABCD");
        assert_eq!(fit_group_name("软件ABCDE"), "软件ABCD");
        assert_eq!(group_name_units("常用软件"), 8);
        assert_eq!(group_name_units("Windows"), 7);
    }

    #[test]
    fn title_mode_folds_on_narrow_panels() {
        // 窄面板（竖版单列 162 这种）放不下整排按钮 → 折叠成 ⋯，但拖动区仍然足够
        let mut c = base();
        c.layout = Layout::Vertical;
        c.cols = 1;
        c.rows = 8;
        c.tile_w = 100.0;
        c.tile_h = 50.0;
        c.tile_gap = 10.0;
        c.panel_pad = 10.0;
        c.groups = vec![group_with(20)];
        let (w, _) = c.panel_size();
        assert_eq!(c.title_mode(), TitleMode::Mini, "竖版单列 w={w} 应折叠");
        assert!(
            c.title_drag_room() + 0.01 >= TITLE_DRAG_MIN,
            "竖版单列拖动区 {} 太小",
            c.title_drag_room()
        );

        // 宽面板（横版 7 列 12 组）摆得下整排按钮 → 不折叠
        let mut h = base();
        h.layout = Layout::Horizontal;
        h.cols = 7;
        h.rows = 1;
        h.groups = groups_named(&MANY_NAMES);
        let (hw, _) = h.panel_size();
        assert_eq!(
            h.title_mode(),
            TitleMode::Full,
            "横版宽面板 w={hw} 不该折叠"
        );
        assert!(
            h.title_drag_room() + 0.01 >= TITLE_DRAG_MIN,
            "横版拖动区 {} 太小",
            h.title_drag_room()
        );

        // 按钮区宽度随档位变化，折叠态必须比全排窄，否则等于没折
        assert!(c.title_btns_w() < TITLE_BTNS_W);
    }

    #[test]
    fn blank_tile_needs_no_label_and_no_action() {
        // 0.9.25：名字空 + 动作空 = 空白磁块（主界面画半透明 + 中心 − 一键删）
        assert!(Tile::default().is_blank(), "全新默认磁块应判为空");

        let mut with_label = Tile::default();
        with_label.label = "优化".into();
        assert!(!with_label.is_blank(), "有名字就不算空");

        let mut with_path = Tile::default();
        with_path.action = Action::Program {
            path: "D:\\a.exe".into(),
            args: String::new(),
        };
        assert!(!with_path.is_blank(), "有程序路径就不算空");

        let mut url = Tile::default();
        url.action = Action::Url {
            url: "https://a.com".into(),
        };
        assert!(!url.is_blank());

        let mut cmd = Tile::default();
        cmd.action = Action::Command {
            cmd: "notepad".into(),
        };
        assert!(!cmd.is_blank());

        let mut folder = Tile::default();
        folder.action = Action::Folder {
            path: "D:\\x".into(),
        };
        assert!(!folder.is_blank());

        // 纯空白字符也按空处理，免得存一个空格就"看不见但删不掉"
        let mut ws = Tile::default();
        ws.label = "   ".into();
        ws.action = Action::Program {
            path: "  ".into(),
            args: " ".into(),
        };
        assert!(ws.is_blank());
    }

    #[test]
    fn faded_scales_only_bg_alpha() {
        let mut t = Tile::default();
        t.bg = [70, 120, 200, 255];
        t.fg = [255, 255, 255, 200];
        let f = t.faded(0.25);
        assert_eq!(f.bg[3], 64, "255 × 0.25 应落在 64");
        assert_eq!(&f.bg[..3], &[70, 120, 200], "颜色分量不动");
        assert_eq!(f.fg, [255, 255, 255, 200], "文字色不动");
        // 比例超过 1 要夹住，不能把 alpha 乘成 300 再截断出奇怪结果
        assert_eq!(f.faded(2.0).bg[3], 64);
    }

    #[test]
    fn horizontal_width_ignores_pill_stack_and_pages_in_strip() {
        // 分组多也不会把面板撑宽；标签条按可用宽分页，露出部分不得越过可用宽
        let mut c = base();
        c.layout = Layout::Horizontal;
        c.cols = 2;
        c.rows = 2;
        c.groups = groups_named(&MANY_NAMES);
        let (w, _) = c.panel_size();
        let content = c.view_w() + c.panel_pad * 2.0;
        let expect = content.max(c.panel_min_w());
        assert!((w - expect).abs() < 0.01, "w={w} expect={expect}");

        let cap = c.strip_cap(false);
        assert!(cap < 13, "12 个分组放不下就要分页 cap={cap}");
        let mut sizes: Vec<f32> = c.groups.iter().map(|g| c.pill_w(g)).collect();
        sizes.push(STRIP_ADD_H);
        let shown = sizes.len().min(cap);
        let worst = max_window_sum(&sizes, shown, STRIP_GAP) + 2.0 * STRIP_ARROW + 2.0 * STRIP_GAP;
        let avail = c.strip_avail_w();
        assert!(worst <= avail + 0.01, "worst={worst} avail={avail}");
        assert!(
            avail >= c.first_pill_w(),
            "可用宽至少要放得下第一个标签 avail={avail}"
        );
    }
}
