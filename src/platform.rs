#![allow(clippy::upper_case_acronyms)]

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::GetDeviceCaps;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetDC, GetDIBits, InvalidateRect, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, LOGPIXELSX, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows_sys::Win32::Graphics::Gdi::{
    RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_EXPLORER, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_SHIFT,
    MOD_WIN,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, EnumWindows, GetAncestor,
    GetClassNameW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TrackPopupMenu, TranslateMessage, WindowFromPoint, CS_HREDRAW, CS_VREDRAW,
    CW_USEDEFAULT, GA_ROOT, GWLP_HWNDPARENT, GWLP_WNDPROC, GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOP,
    HWND_TOPMOST, ICONINFO, IDC_ARROW, MF_SEPARATOR, MF_STRING, MSG, NCCALCSIZE_PARAMS,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONUP, WM_NCCALCSIZE, WM_RBUTTONUP, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

pub type Handle = HWND;

const NULL_HWND: Handle = std::ptr::null_mut();

// ---------- 事件 ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppEvent {
    Toggle,
    Show,
    Hide,
    Screenshot,
    Settings,
    Quit,
}

#[derive(Clone, Debug)]
pub enum TrayCmd {
    SetHotkeys(String, String),
    Quit,
}

static EV_TX: OnceLock<Sender<AppEvent>> = OnceLock::new();
static HWND_MAIN: OnceLock<usize> = OnceLock::new();
static MENU_TEXT: Mutex<Option<(String, String)>> = Mutex::new(None);
/// egui 上下文：后台（失焦 / 藏在托盘）时收到热键必须主动叫一帧，否则事件一直压着没人处理
static EGUI_CTX: OnceLock<egui::Context> = OnceLock::new();
/// 截图前主面板"藏在托盘"时的原位置：为了出帧把它临时挪到屏幕外，截完再按这个位置收回去
static PRE_SHOT_POS: Mutex<Option<(i32, i32)>> = Mutex::new(None);

pub fn set_ctx(ctx: egui::Context) {
    let _ = EGUI_CTX.set(ctx);
}

/// 叫醒 eframe 出一帧（可从托盘线程调用）
pub fn wake_ui() {
    if let Some(c) = EGUI_CTX.get() {
        c.request_repaint();
    }
}

/// 取走截图前记下的面板原位（只有"面板藏在托盘"这一路才会有）
pub fn take_pre_shot_pos() -> Option<(i32, i32)> {
    PRE_SHOT_POS.lock().ok().and_then(|mut g| g.take())
}

/// 请求截图（全局热键 / 托盘菜单 / 自检都走这里）：
/// 面板藏在托盘时 egui 不再出帧，就地无法抓屏 —— 先把它挪到屏幕外、用不激活的方式显示，
/// 让它恢复出帧；再发事件并叫醒，update 里走 Hiding → 抓屏 → 出叠加层。
pub fn request_shot() {
    if let Some(h) = main_hwnd() {
        // 判"要不要先把它显示出来"只看两个事实：意图（MAIN_VISIBLE）和 Win32 真实可见性。
        // 抓手条/面板还露着时会走下面正常流程；收进托盘或被系统藏起来时才需要先恢复出帧。
        let really_hidden = unsafe { IsWindowVisible(h) == 0 };
        if !main_visible() || really_hidden {
            let (x, y, _, _) = window_rect(h);
            if let Ok(mut g) = PRE_SHOT_POS.lock() {
                *g = Some((x, y));
            }
            unsafe {
                move_window(h, -20000, -20000);
                MAIN_VISIBLE.store(true, Ordering::SeqCst);
                ShowWindow(h, SW_SHOWNOACTIVATE);
                InvalidateRect(h, std::ptr::null(), 1);
            }
            plog("request_shot: 面板在托盘 -> 挪到屏幕外显示以便出帧");
        }
    }
    send(AppEvent::Screenshot);
    wake_ui();
}

fn send(ev: AppEvent) {
    if let Some(tx) = EV_TX.get() {
        let _ = tx.send(ev);
    }
}

pub fn set_main_hwnd(h: Handle) {
    let _ = HWND_MAIN.set(h as usize);
}

pub fn main_hwnd() -> Option<Handle> {
    HWND_MAIN.get().map(|v| *v as Handle)
}

/// 只驻留托盘、不在任务栏出现：加 WS_EX_TOOLWINDOW 去掉 APPWINDOW，
/// 再隐藏/显示一次让任务栏重新登记（只改样式不刷新，按钮会残留）。
pub fn hide_from_taskbar(h: Handle) {
    taskbar_apply(h, true);
}

/// 不强制刷新的版本：样式没变就什么都不做（显示/唤回时用，避免每次露面闪一下）。
pub fn hide_from_taskbar_quiet(h: Handle) {
    taskbar_apply(h, false);
}

fn taskbar_apply(h: Handle, force_refresh: bool) {
    unsafe {
        let cur = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let want = (cur & !(WS_EX_APPWINDOW as isize)) | (WS_EX_TOOLWINDOW as isize);
        let changed = cur != want;
        if changed {
            SetWindowLongPtrW(h, GWL_EXSTYLE, want);
            plog(&format!(
                "hide_from_taskbar hwnd={h:?} ex {cur:#x} -> {want:#x}"
            ));
        }
        // 样式刚被纠正过、或是启动首刷时，必须走一遍"隐藏→再显示"，
        // 否则窗口创建时已经登记进任务栏的那个按钮会残留
        // （"明明设了 TOOLWINDOW 还在任务栏"的根因）。
        if IsWindowVisible(h) != 0 && (changed || force_refresh) {
            ShowWindow(h, SW_HIDE);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            SetWindowPos(
                h,
                NULL_HWND,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// 轻量版：只把 EX 样式纠正回来（去掉 APPWINDOW、加 TOOLWINDOW），不做隐藏/显示刷新。
/// 给"每帧巡检"用，避免带刷新的版本在每帧闪一下。
pub fn sync_taskbar_style(h: Handle) {
    unsafe {
        let cur = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let want = (cur & !(WS_EX_APPWINDOW as isize)) | (WS_EX_TOOLWINDOW as isize);
        if cur != want {
            SetWindowLongPtrW(h, GWL_EXSTYLE, want);
            plog(&format!(
                "sync_taskbar_style hwnd={h:?} ex {cur:#x} -> {want:#x}"
            ));
            // 光改样式不会把已经登记好的任务栏按钮带走，得清洗一次。
            // 预算 3 次：防 eframe 反复重设样式把这里变成每帧隐藏/显示（那是闪屏）。
            if TASKBAR_REFRESH_BUDGET.fetch_sub(1, Ordering::SeqCst) > 0 && IsWindowVisible(h) != 0
            {
                ShowWindow(h, SW_HIDE);
                ShowWindow(h, SW_SHOWNOACTIVATE);
                plog("sync_taskbar_style -> refresh");
            }
        }
    }
}

static TASKBAR_REFRESH_BUDGET: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(3);

static MAIN_VISIBLE: AtomicBool = AtomicBool::new(true);
/// 托盘窗口句柄（主面板把自己"认"给它做 owner，任务栏就绝不会再出现按钮）
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn tray_hwnd() -> Option<Handle> {
    let v = TRAY_HWND.load(Ordering::SeqCst);
    if v == 0 {
        None
    } else {
        Some(v as Handle)
    }
}

/// 把主窗口设成托盘窗口的"被拥有窗口"：拥有者是不可见的工具窗口时，
/// Windows 按规则不再给被拥有窗口建任务栏按钮 —— 比只改 EX 样式更硬。
pub fn set_owner(h: Handle, owner: Handle) {
    unsafe {
        SetWindowLongPtrW(h, GWLP_HWNDPARENT, owner as isize);
        plog("set_owner ok");
    }
}

pub fn is_minimized(h: Handle) -> bool {
    unsafe { IsIconic(h) != 0 }
}

pub fn is_visible_win(h: Handle) -> bool {
    unsafe { IsWindowVisible(h) != 0 }
}

/// 当前 owner（被拥有窗口的拥有者）句柄；0 表示没有
pub fn owner_of(h: Handle) -> Handle {
    unsafe { GetWindowLongPtrW(h, GWLP_HWNDPARENT) as Handle }
}

fn plog(msg: &str) {
    // 与 app::dlog 一致：release 版默认不写；exe 同目录放 log.flag 就打开
    let on = cfg!(debug_assertions) || {
        static V: OnceLock<bool> = OnceLock::new();
        *V.get_or_init(|| {
            std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(|d| d.join("log.flag")))
                .map(|p| p.exists())
                .unwrap_or(false)
        })
    };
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
            let _ = writeln!(f, "{} [plat] {}", local_stamp(), msg);
        }
    }
}

pub fn main_visible() -> bool {
    MAIN_VISIBLE.load(Ordering::SeqCst)
}

/// 直接显示 / 隐藏主窗口。
/// 面板隐藏后 egui 不再出帧，托盘和全局热键只能靠这里的 Win32 调用把窗口唤回来。
pub fn set_main_visible(v: bool) {
    MAIN_VISIBLE.store(v, Ordering::SeqCst);
    let Some(h) = main_hwnd() else { return };
    unsafe {
        // 显示时用 SW_RESTORE：被任务栏最小化过 / 被 Hide 过的窗口，SW_SHOW 不会把它还原，
        // 表现就是"点了托盘、按了热键，程序还是不出来"。
        // 但窗口本来就可见时不能再 SW_RESTORE：它会把窗口还原到创建时的落位（0,0），
        // 表现就是点一下托盘图标，面板瞬移回左上角（或开机位置）并被误判成贴边吸附。
        if v {
            // 只有"被最小化"才需要 SW_RESTORE（SW_SHOW 唤不回最小化窗口）。
            // 单纯被 SW_HIDE 隐藏的窗口用 SW_SHOWNOACTIVATE：它就停在原位置，
            // 不会像 SW_RESTORE 那样把窗口还原到创建时的落位 (0,0)，
            // 也就不会出现"点一下托盘图标，面板瞬移回左上角/开机位置"。
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else if IsWindowVisible(h) == 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        } else {
            ShowWindow(h, SW_HIDE);
        }
        if v {
            // 每次重新露面都补一遍"别进任务栏"，防止窗口还原时被系统重新登记；
            // 样式本来就对时不清洗（不清洗=不闪），异常情况交给每帧 sync_taskbar_style 兜住。
            hide_from_taskbar_quiet(h);
        }
        plog(&format!("show({v}) hwnd={h:?} vis={}", IsWindowVisible(h)));
        if v {
            SetForegroundWindow(h);
            bring_topmost(h);
            InvalidateRect(h, std::ptr::null(), 1);
        }
    }
}

/// 切换主窗口显隐（用底层记录的状态算，不依赖 egui 是否在出帧）
pub fn toggle_main_visible() {
    set_main_visible(!main_visible());
}

/// 把前台焦点交回主面板。
/// 弹窗（子视口窗口）关闭后 Windows 会把激活状态挂在已销毁的窗口上，
/// 下一次点击面板会被"激活窗口"这一下吃掉，表现为点齿轮/磁块没反应。
pub fn focus_main() {
    let Some(h) = main_hwnd() else { return };
    unsafe {
        SetForegroundWindow(h);
        plog(&format!("focus_main hwnd={h:?}"));
    }
}

// ---------- 单例 ----------

/// 命名互斥体名字（Local\ 前缀：同一登录会话内唯一）
const SINGLETON_NAME: &str = "Local\\MiniDesktop-SingleInstance-9F2A71C4";
/// debug 版另用一个名字，方便本机同时开着 release 版做对比测试
const SINGLETON_NAME_DEBUG: &str = "Local\\MiniDesktop-SingleInstance-9F2A71C4-debug";

/// 取单例锁。true = 本进程是第一个实例；false = 已经有一个在跑。
/// 拿到的手柄故意不关，随进程退出释放。
pub fn acquire_single_instance() -> bool {
    unsafe {
        let name = wide(if cfg!(debug_assertions) {
            SINGLETON_NAME_DEBUG
        } else {
            SINGLETON_NAME
        });
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            // 连互斥体都建不出来就别拦着用户用
            return true;
        }
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// 已有实例时，把它的面板叫出来（走它自己的托盘消息，隐藏/收起状态都能唤回）
pub fn wake_existing() -> bool {
    let h = unsafe { find_tray_window() };
    plog(&format!("wake: tray hwnd={h:?}"));
    if h.is_null() {
        return false;
    }
    // 注意：托盘回调把鼠标消息放在 lParam，wParam 无用
    let ok = unsafe { PostMessageW(h, WM_TRAY, 0, WM_LBUTTONUP as LPARAM) != 0 };
    plog(&format!("wake: post ok={ok}"));
    ok
}

/// 按类名找托盘窗口。注意：本机实测 FindWindowW 对自注册类名一律返回 0（跨进程调不到），
/// 所以老老实实 EnumWindows 逐个数。
unsafe fn find_tray_window() -> Handle {
    // 注意不要用 wide()：带结尾 0，跟 GetClassNameW 返回的长度对不上
    let want: Vec<u16> = "MiniDesktopTrayWnd".encode_utf16().collect();
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> i32 {
        let st = &mut *(l as *mut (Vec<u16>, Handle));
        let mut buf = [0u16; 128];
        let n = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 && &buf[..n as usize] == st.0.as_slice() {
            st.1 = h;
            return 0;
        }
        1
    }
    let mut st: (Vec<u16>, Handle) = (want, NULL_HWND);
    EnumWindows(Some(cb), &mut st as *mut (Vec<u16>, Handle) as LPARAM);
    st.1
}

// ---------- 启动托盘线程 ----------

pub fn start(cfg_toggle: String, cfg_shot: String) -> (Receiver<AppEvent>, Sender<TrayCmd>) {
    let (ev_tx, ev_rx) = channel::<AppEvent>();
    let _ = EV_TX.set(ev_tx);
    let (cmd_tx, cmd_rx) = channel::<TrayCmd>();

    std::thread::spawn(move || unsafe {
        tray_thread(cfg_toggle, cfg_shot, cmd_rx);
    });

    (ev_rx, cmd_tx)
}

const WM_TRAY: u32 = WM_APP + 1;
const ID_SHOW: usize = 1001;
const ID_HIDE: usize = 1002;
const ID_SHOT: usize = 1003;
const ID_SETTINGS: usize = 1004;
const ID_QUIT: usize = 1005;
const HK_TOGGLE: i32 = 1;
const HK_SHOT: i32 = 2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wndproc(hwnd: Handle, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            match wp as i32 {
                HK_TOGGLE => {
                    plog("wndproc HK_TOGGLE");
                    toggle_main_visible();
                    send(AppEvent::Toggle);
                    wake_ui();
                }
                HK_SHOT => {
                    plog("wndproc HK_SHOT");
                    request_shot();
                }
                _ => {}
            }
            0
        }
        m if m == WM_TRAY => {
            let mouse = (lp as u32) & 0xFFFF;
            plog(&format!("wndproc WM_TRAY mouse=0x{mouse:X}"));
            if mouse == WM_LBUTTONUP {
                send(AppEvent::Show);
            } else if mouse == WM_RBUTTONUP {
                show_menu(hwnd);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn show_menu(hwnd: Handle) {
    let (tk, sk) = MENU_TEXT
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_default();
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }

    // 每一项都带上快捷键说明
    let s_show = wide(&format!("显示面板\t{tk}"));
    let s_hide = wide(&format!("隐藏面板\t{tk}"));
    let s_shot = wide(&format!("截图\t{sk}"));
    // 「设置」后面挂右对齐的版本号（菜单第二列，和上面快捷键的排版一致）
    let s_settings = wide(&format!("设置\tv{}", env!("CARGO_PKG_VERSION")));
    let s_quit = wide("退出");
    let s_sep = wide("");

    AppendMenuW(menu, MF_STRING, ID_SHOW, s_show.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_HIDE, s_hide.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, s_sep.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_SHOT, s_shot.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, s_sep.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_SETTINGS, s_settings.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_QUIT, s_quit.as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
    match cmd as usize {
        ID_SHOW => {
            set_main_visible(true);
            send(AppEvent::Show);
            wake_ui();
        }
        ID_HIDE => {
            set_main_visible(false);
            send(AppEvent::Hide);
        }
        ID_SHOT => request_shot(),
        ID_SETTINGS => {
            set_main_visible(true);
            send(AppEvent::Show);
            send(AppEvent::Settings);
            wake_ui();
        }
        ID_QUIT => send(AppEvent::Quit),
        _ => {}
    }
}

unsafe fn tray_thread(toggle: String, shot: String, cmd_rx: Receiver<TrayCmd>) {
    let hinst = GetModuleHandleW(std::ptr::null());
    let class_name = wide("MiniDesktopTrayWnd");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    RegisterClassW(&wc);

    let title = wide("MiniDesktop");
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class_name.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        CW_USEDEFAULT,
        0,
        CW_USEDEFAULT,
        0,
        NULL_HWND,
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }
    TRAY_HWND.store(hwnd as isize, Ordering::SeqCst);

    if let Ok(mut g) = MENU_TEXT.lock() {
        *g = Some((toggle.clone(), shot.clone()));
    }
    let mut cur_toggle = toggle;
    let mut cur_shot = shot;

    register_hotkeys(hwnd, &cur_toggle, &cur_shot);

    // 托盘图标
    let icon = make_icon();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    let tip: Vec<u16> = "MiniDesktop 磁贴启动器".encode_utf16().collect();
    let tl = tip.len().min(nid.szTip.len());
    nid.szTip[..tl].copy_from_slice(&tip[..tl]);
    Shell_NotifyIconW(NIM_ADD, &nid);

    let mut msg: MSG = std::mem::zeroed();
    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                TrayCmd::SetHotkeys(a, b) => {
                    register_hotkeys(hwnd, &a, &b);
                    cur_toggle = a;
                    cur_shot = b;
                    if let Ok(mut g) = MENU_TEXT.lock() {
                        *g = Some((cur_toggle.clone(), cur_shot.clone()));
                    }
                }
                TrayCmd::Quit => {
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                    PostQuitMessage(0);
                }
            }
        }

        let r = GetMessageW(&mut msg, NULL_HWND, 0, 0);
        if r == 0 || r == -1 {
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    Shell_NotifyIconW(NIM_DELETE, &nid);
    DestroyWindow(hwnd);
}

unsafe fn register_hotkeys(hwnd: Handle, toggle: &str, shot: &str) {
    UnregisterHotKey(hwnd, HK_TOGGLE);
    UnregisterHotKey(hwnd, HK_SHOT);
    if let Some((m, vk)) = parse_hotkey(toggle) {
        let ok = RegisterHotKey(hwnd, HK_TOGGLE, m, vk);
        plog(&format!("reg toggle {toggle} m={m} vk={vk} ok={ok}"));
    } else {
        plog(&format!("parse toggle failed: {toggle}"));
    }
    if let Some((m, vk)) = parse_hotkey(shot) {
        let ok = RegisterHotKey(hwnd, HK_SHOT, m, vk);
        plog(&format!("reg shot {shot} m={m} vk={vk} ok={ok}"));
    }
}

pub fn parse_hotkey(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut vk: Option<u32> = None;
    for part in s.split('+') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            other => {
                let ch = other.chars().next()?;
                if ch.is_ascii_alphanumeric() {
                    vk = Some(ch.to_ascii_uppercase() as u32);
                }
            }
        }
    }
    vk.map(|v| (mods, v))
}

/// 托盘图标：编译期嵌入 assets/icon-32.png（logo 原图），不再用程序化画的旧图形
const TRAY_PNG: &[u8] = include_bytes!("../assets/icon-32.png");

unsafe fn make_icon() -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    let size = 32i32;

    // 先把 PNG 解成 32×32 RGBA；解不出来就退化成一块橙色方块，保证托盘里总有个东西
    let rgba: Vec<u8> = match image::load_from_memory(TRAY_PNG) {
        Ok(d) => {
            let img = d.to_rgba8();
            if img.width() == size as u32 && img.height() == size as u32 {
                img.into_raw()
            } else {
                image::imageops::resize(
                    &img,
                    size as u32,
                    size as u32,
                    image::imageops::FilterType::Lanczos3,
                )
                .into_raw()
            }
        }
        Err(e) => {
            eprintln!("托盘图标解码失败：{e}");
            let mut v = vec![0u8; (size * size * 4) as usize];
            for i in 0..(size * size) as usize {
                v[i * 4] = 30; // B
                v[i * 4 + 1] = 138; // G
                v[i * 4 + 2] = 255; // R
                v[i * 4 + 3] = 255; // A
            }
            v
        }
    };

    let memdc = CreateCompatibleDC(std::ptr::null_mut());
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let dib: HBITMAP = CreateDIBSection(
        memdc,
        &bmi,
        DIB_RGB_COLORS,
        &mut bits,
        std::ptr::null_mut(),
        0,
    );
    if dib.is_null() || bits.is_null() {
        DeleteDC(memdc);
        return std::ptr::null_mut();
    }
    let px = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
    // PNG 是 RGBA，DIB 要 BGRA
    for i in 0..(size * size) as usize {
        px[i * 4] = rgba[i * 4 + 2];
        px[i * 4 + 1] = rgba[i * 4 + 1];
        px[i * 4 + 2] = rgba[i * 4];
        px[i * 4 + 3] = rgba[i * 4 + 3];
    }

    let mask = windows_sys::Win32::Graphics::Gdi::CreateBitmap(size, size, 1, 1, std::ptr::null());
    let ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask as HBITMAP,
        hbmColor: dib,
    };
    let icon = CreateIconIndirect(&ii);
    DeleteObject(dib as _);
    DeleteObject(mask as _);
    DeleteDC(memdc);
    icon
}

// ---------- 光标 / 显示器 / 窗口 ----------

pub fn cursor_pos() -> (i32, i32) {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        (p.x, p.y)
    }
}

/// 整个虚拟桌面（所有显示器）物理像素：left, top, right, bottom
pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        (x, y, x + w.max(1), y + h.max(1))
    }
}

fn monitor_info(x: i32, y: i32, work: bool) -> (i32, i32, i32, i32) {
    unsafe {
        let h = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoWLocal(h, &mut mi) != 0 {
            let r = if work { mi.rcWork } else { mi.rcMonitor };
            (r.left, r.top, r.right, r.bottom)
        } else {
            (0, 0, 1920, 1080)
        }
    }
}

use windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW as GetMonitorInfoWLocal;

/// 工作区（不含任务栏），物理像素
pub fn work_area(x: i32, y: i32) -> (i32, i32, i32, i32) {
    monitor_info(x, y, true)
}

/// 显示器整块（含任务栏），物理像素
pub fn monitor_rect(x: i32, y: i32) -> (i32, i32, i32, i32) {
    monitor_info(x, y, false)
}

/// 修掉窗口最上面那 1px 黑线。
///
/// winit 为了让无边框窗口有投影，在 `WM_NCCALCSIZE` 里故意把客户区往下推 1px
/// （源码注释原话："This leads to a small black 1px border on the top."，
/// 对应 `params.rgrc[0].top += 1; bottom += 1;`）。这一行不属于我们绘制的客户区，
/// 面板贴到屏幕顶时正好落在屏幕第一行，背景一深就是"最上面一条黑线"。
///
/// 修法：在主窗口的过程外面再挂一层，先让 winit 算完 `WM_NCCALCSIZE`，
/// 再把它的 1px 补偿减回去（用 `rgrc[0]` 与原始窗口矩形 `rgrc[1]` 的偏移判定，
/// 只有确实被推了 1px 才减，别的情况一律原样放过）。客户区于是铺满整个窗口，
/// 系统也没有非客户区可以画标题栏/按钮，拖动时那些东西不会闪出来。
static OLD_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static TOP_1PX_HOOKED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn nc_1px_wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let old = OLD_WNDPROC.load(Ordering::SeqCst);
    // 进来先拍快照：winit 只会把 rgrc[0] 的 top/bottom 各 +1，
    // 用快照对比能精确认出它那一步，不受"窗口正被移动/缩放"影响。
    let before = if msg == WM_NCCALCSIZE && wp != 0 && lp != 0 {
        Some(*(lp as *const NCCALCSIZE_PARAMS))
    } else {
        None
    };
    let r = if old != 0 {
        let f: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            std::mem::transmute(old);
        CallWindowProcW(Some(f), h, msg, wp, lp)
    } else {
        DefWindowProcW(h, msg, wp, lp)
    };
    if let Some(b) = before {
        let p = &mut *(lp as *mut NCCALCSIZE_PARAMS);
        if p.rgrc[0].top == b.rgrc[0].top + 1 && p.rgrc[0].bottom == b.rgrc[0].bottom + 1 {
            p.rgrc[0].top -= 1;
            p.rgrc[0].bottom -= 1;
        }
    }
    r
}

/// 给主面板挂上 1px 补偿（幂等）。失败就保持原样，不影响启动。
pub fn fix_top_1px(h: Handle) {
    if TOP_1PX_HOOKED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        let old = SetWindowLongPtrW(
            h,
            GWLP_WNDPROC,
            nc_1px_wndproc as *const () as usize as isize,
        );
        if old == 0 {
            TOP_1PX_HOOKED.store(false, Ordering::SeqCst);
            plog("fix_top_1px: SetWindowLongPtrW 失败，保持原样");
            return;
        }
        OLD_WNDPROC.store(old, Ordering::SeqCst);
        plog("fix_top_1px: 窗口过程已挂接");
        // 让 Windows 立刻重算一次非客户区，不必等下次尺寸变化
        SetWindowPos(
            h,
            NULL_HWND,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// 让 DWM 不渲染窗口的非客户区（标题栏 / 系统按钮）。
///
/// "关闭按钮背后若隐若现的红底白叉"就是这个：窗口虽然设了 `with_decorations(false)`，
/// 但 winit 为了保住 Win11 的阴影与圆角，把 `WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX |
/// WS_MAXIMIZEBOX` 留在窗口样式里，标题栏高度又被 DWM 扩展成 0，于是 DWM 按"有标题栏的窗口"
/// 在右上角画了标准「最大化 + 红色关闭」两枚按钮。它们是**非客户区**内容，不属于 egui 的绘制，
/// 所以 `RedrawWindow` 这类重画客户区的做法对它完全无效（0.9.16 就白改在这一步）。
/// 面板半透明时这两枚按钮从底下透出来（alpha 越低越明显），完全不透明时被盖住。
/// 设 `DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED` 后 DWM 不再画它们，客户区与自绘圆角照旧。
pub fn disable_nc_rendering(h: Handle) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_NCRENDERING_POLICY};
    const DWMNCRP_DISABLED: i32 = 1;
    unsafe {
        let v = DWMNCRP_DISABLED;
        DwmSetWindowAttribute(
            h,
            DWMWA_NCRENDERING_POLICY as u32,
            &v as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Win11 默认给每个窗口套一圈 ~8px 的圆角。抓手条要"矩形 + 3px 微圆角"，
/// 所以收起时关掉系统圆角、展开回面板时再恢复，圆角由我们自己画。
pub fn set_window_round_corners(h: Handle, round: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    // 1 = DONOTROUND, 2 = ROUND
    let pref: i32 = if round { 2 } else { 1 };
    unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &pref as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
    // 这里每次都被调用（展开/收起都走），顺手把"别让 DWM 画系统按钮"再压一遍：
    // winit 在尺寸/属性变化时会重设窗口样式，这个 DWM 属性不跟着走，属于便宜的兜底。
    disable_nc_rendering(h);
}

/// 弹出系统「另存为」对话框，返回用户选定的完整路径（取消返回 None）。
/// 会阻塞当前线程直到用户关掉对话框；调用方要先把界面上的临时状态收干净。
pub fn save_file_dialog(owner: Handle, dir: &str, name: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 1024];
        let full = if dir.trim().is_empty() {
            name.to_string()
        } else {
            format!("{}{}{}", dir.trim_end_matches(['\\', '/']), '\\', name)
        };
        for (i, c) in full.encode_utf16().take(buf.len() - 1).enumerate() {
            buf[i] = c;
        }
        // 过滤器字符串：double-NUL 结尾，每段都是 NUL 分隔
        let filter: Vec<u16> =
            "PNG 图片\u{0}*.png\u{0}JPEG 图片\u{0}*.jpg;*.jpeg\u{0}所有文件\u{0}*.*\u{0}\u{0}"
                .encode_utf16()
                .collect();
        let title = wide("图片另存为");
        let defext = wide("png");
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = defext.as_ptr();
        ofn.Flags = OFN_EXPLORER
            | OFN_OVERWRITEPROMPT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY;
        if GetSaveFileNameW(&mut ofn) == 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

pub fn window_rect(h: Handle) -> (i32, i32, i32, i32) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) != 0 {
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            (0, 0, 0, 0)
        }
    }
}

pub fn move_window(h: Handle, x: i32, y: i32) {
    unsafe {
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn set_rect(h: Handle, x: i32, y: i32, w: i32, hgt: i32) {
    unsafe {
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            x,
            y,
            w.max(1),
            hgt.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// 自己拖窗口时抓鼠标，指针跑出窗口也能继续收到移动（否则拖到窗口外就"掉拖"）
pub fn capture_mouse(h: Handle) {
    unsafe {
        SetCapture(h);
    }
}

pub fn release_mouse() {
    unsafe {
        ReleaseCapture();
    }
}

/// 面板是否允许置顶。默认 true（与旧版一致）；标题行图钉关掉后，所有「显示/移动/校准」
/// 路径都不会再把窗口拉成 TOPMOST，其它程序才能盖住面板。
static TOPMOST_LOCKED: AtomicBool = AtomicBool::new(true);

/// 切换置顶锁定：立刻改窗口 Z 序，并记住状态供后续 bring_topmost 判断。
pub fn set_topmost_lock(h: Handle, on: bool) {
    TOPMOST_LOCKED.store(on, Ordering::SeqCst);
    unsafe {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        // 必须带 SWP_NOMOVE：少了它，SetWindowPos 会按 x=y=0 真把窗口搬到左上角
        // （0.9.15 的"点图钉就跳左上角""启动先弹到 (0,0)"都是这个）
        SetWindowPos(
            h,
            after,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }
}

pub fn topmost_locked() -> bool {
    TOPMOST_LOCKED.load(Ordering::SeqCst)
}

pub fn bring_topmost(h: Handle) {
    if !TOPMOST_LOCKED.load(Ordering::SeqCst) {
        return;
    }
    unsafe {
        // SWP_NOMOVE 不能少：否则每次显示/校准都会把窗口搬到 (0,0)
        SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }
}

/// 抓手条专用：绕过「锁定置顶」开关，直接进 TOPMOST 组。
/// 收起来的抓手条只有 15×40，是唯一的手动唤回入口——不置顶就会被别的窗口盖住，
/// 鼠标够不着就再也展不开面板（0.9.14 解除置顶后暴露的坑）。
pub fn force_topmost(h: Handle) {
    unsafe {
        SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }
}

/// 临时把窗口升到「非置顶组」最上层：不改变常驻置顶属性。
/// 用于解锁状态下唤回面板——要让它马上出现在眼前，但不该因此变成一直置顶。
pub fn raise_window(h: Handle) {
    unsafe {
        SetWindowPos(
            h,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
    }
}

/// 强制整窗重绘（作废整块客户区并擦除）。
/// 窗口尺寸/布局变化、弹窗 viewport 关闭后，Windows 可能把旧帧留在屏上，
/// 表现为「关闭按钮背后还有一块旧按钮」这类若隐若现的残留。
pub fn force_redraw(h: Handle) {
    unsafe {
        // 不要 RDW_ERASE：GL 客户区每帧自己 clear 全屏，让 Windows 先擦一遍背景
        // 只会把窗口擦成一帧底色（拖动时矩形每帧都变、这里每帧被调用，看着就是"边框闪"）。
        RedrawWindow(
            h,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
        );
    }
}

pub fn window_under_cursor(exclude: Option<Handle>) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        let w = WindowFromPoint(p);
        if w.is_null() {
            return None;
        }
        let root = GetAncestor(w, GA_ROOT);
        if root.is_null() {
            return None;
        }
        if let Some(ex) = exclude {
            if root == ex {
                return None;
            }
        }
        let (x, y, w2, h2) = window_rect(root);
        if w2 <= 0 || h2 <= 0 {
            return None;
        }
        Some((x, y, w2, h2))
    }
}

/// 主屏 DPI 缩放（物理像素 / 点）
pub fn dpi_scale() -> f32 {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return 1.0;
        }
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(std::ptr::null_mut(), dc);
        if dpi <= 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }
}

struct FindState {
    x: i32,
    y: i32,
    pid: u32,
    found: Option<(i32, i32, i32, i32)>,
}

unsafe extern "system" fn find_cb(h: HWND, l: LPARAM) -> i32 {
    let st = &mut *(l as *mut FindState);
    if h.is_null() || IsWindowVisible(h) == 0 {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, &mut pid);
    if pid == st.pid {
        return 1;
    }
    let (x, y, w, hh) = window_rect(h);
    if w <= 0 || hh <= 0 {
        return 1;
    }
    if st.x >= x && st.x < x + w && st.y >= y && st.y < y + hh {
        st.found = Some((x, y, w, hh));
        return 0;
    }
    1
}

/// 鼠标位置下最上层的、不属于本进程的可见窗口（虚拟桌面坐标）
pub fn window_at(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    let mut st = FindState {
        x,
        y,
        pid: unsafe { GetCurrentProcessId() },
        found: None,
    };
    unsafe {
        EnumWindows(Some(find_cb), &mut st as *mut FindState as LPARAM);
    }
    st.found
}

pub struct Capture {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

pub fn capture_rect(x: i32, y: i32, w: i32, h: i32) -> Option<Capture> {
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp as _);
        let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = if ok != 0 {
            GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                buf.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(mem, old);
        DeleteObject(bmp as _);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if lines == 0 {
            return None;
        }
        let mut has_alpha = false;
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            if px[3] != 0 {
                has_alpha = true;
            }
            px[3] = 255;
        }
        let _ = has_alpha;
        Some(Capture {
            w: w as usize,
            h: h as usize,
            rgba: buf,
        })
    }
}

// ---------- 时间戳 ----------

pub fn local_stamp() -> String {
    unsafe {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}

// ---------- 开机自启 ----------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "MiniDesktop";

/// 系统"打开文件"对话框，返回选中文件的完整路径
pub fn open_file_dialog(title: &str, filter: &str) -> Option<String> {
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OPENFILENAMEW};
        const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
        const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
        const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
        const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
        const OFN_EXPLORER: u32 = 0x0008_0000;

        let mut filebuf = vec![0u16; 1024];
        let filt = wide(filter);
        let ttl = wide(title);
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = main_hwnd().unwrap_or(std::ptr::null_mut());
        ofn.lpstrFilter = filt.as_ptr();
        ofn.lpstrFile = filebuf.as_mut_ptr();
        ofn.nMaxFile = filebuf.len() as u32;
        ofn.lpstrTitle = ttl.as_ptr();
        ofn.Flags = OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_OVERWRITEPROMPT;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
        let end = filebuf.iter().position(|c| *c == 0).unwrap_or(0);
        let s = String::from_utf16_lossy(&filebuf[..end]);
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

/// 窗口有多少比例落在屏幕可见区域内（0.0 - 1.0），用于看门狗判断"窗口跑飞了"
pub fn window_visible_ratio(h: Handle) -> f32 {
    let (wx, wy, ww, wh) = window_rect(h);
    if ww <= 0 || wh <= 0 {
        return 0.0;
    }
    let (vx, vy, vx2, vy2) = virtual_screen();
    let ix1 = wx.max(vx);
    let iy1 = wy.max(vy);
    let ix2 = (wx + ww).min(vx2);
    let iy2 = (wy + wh).min(vy2);
    let iw = (ix2 - ix1).max(0) as f32;
    let ih = (iy2 - iy1).max(0) as f32;
    (iw * ih) / (ww as f32 * wh as f32)
}

pub fn set_autostart(enable: bool) -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        ) != 0
        {
            return false;
        }
        let ok = if enable {
            let exe = std::env::current_exe().unwrap_or_default();
            let val = wide(&format!("\"{}\"", exe.to_string_lossy()));
            RegSetValueExW(
                key,
                wide(RUN_VALUE).as_ptr(),
                0,
                REG_SZ,
                val.as_ptr() as *const u8,
                (val.len() * 2) as u32,
            ) == 0
        } else {
            RegDeleteValueW(key, wide(RUN_VALUE).as_ptr()) == 0
        };
        RegCloseKey(key);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::parse_hotkey;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN,
    };

    #[test]
    fn parses_default_style_combo() {
        let (m, vk) = parse_hotkey("Ctrl+Alt+D").expect("Ctrl+Alt+D 必须能解析");
        assert_eq!(m, MOD_CONTROL | MOD_ALT);
        assert_eq!(vk, 'D' as u32, "主键要转成大写 VK 码");
    }

    #[test]
    fn tolerant_to_case_and_aliases() {
        let (m, vk) = parse_hotkey("control+SHIFT+x").unwrap();
        assert_eq!(m, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(vk, 'X' as u32);

        let (m2, vk2) = parse_hotkey(" alt + win + 1 ").unwrap();
        assert_eq!(m2, MOD_ALT | MOD_WIN);
        assert_eq!(vk2, '1' as u32);
    }

    #[test]
    fn rejects_input_without_a_main_key() {
        assert!(parse_hotkey("").is_none());
        assert!(
            parse_hotkey("Ctrl+Alt+").is_none(),
            "只有修饰键不算合法热键"
        );
    }

    #[test]
    fn config_default_hotkeys_are_parseable() {
        let c = crate::config::Config::default();
        assert!(
            parse_hotkey(&c.hotkey_toggle).is_some(),
            "默认显示/隐藏热键 {} 解析失败",
            c.hotkey_toggle
        );
        assert!(
            parse_hotkey(&c.hotkey_shot).is_some(),
            "默认截图热键 {} 解析失败",
            c.hotkey_shot
        );
    }
}
