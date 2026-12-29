use crate::config::{Action, Tile};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// CreateProcess 错误码：目标 exe 的清单要求管理员（requireAdministrator），
/// 普通权限进程直接 CreateProcess 会被系统拒绝（ERROR_ELEVATION_REQUIRED）。
const ERROR_ELEVATION_REQUIRED: i32 = 740;

pub fn run_tile(tile: &Tile) -> Result<(), String> {
    run_action(&tile.action)
}

pub fn run_action(action: &Action) -> Result<(), String> {
    match action {
        Action::Program { path, args } => {
            let p = path.trim();
            if p.is_empty() {
                return Err("程序路径为空".into());
            }
            // .lnk 走 shell 解析（cmd start），目标的提权清单会由系统自动弹 UAC
            if p.to_lowercase().ends_with(".lnk") {
                return open_with_shell(p);
            }

            let tokens: Vec<&str> = args.split_whitespace().collect();
            let mut cmd = Command::new(p);
            for a in &tokens {
                cmd.arg(a);
            }
            cmd.creation_flags(CREATE_NO_WINDOW);
            match cmd.spawn() {
                Ok(_) => Ok(()),
                Err(e) => {
                    // 要求管理员的程序（如 Geek Uninstaller 的 requireAdministrator 清单）
                    // 普通 CreateProcess 报 740；回退 ShellExecute "runas" 弹 UAC 提权启动，
                    // 与资源管理器双击该 exe 的行为一致。
                    if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) {
                        let params = quote_args(&tokens);
                        let workdir = std::path::Path::new(p)
                            .parent()
                            .map(|d| d.to_string_lossy().into_owned());
                        return run_elevated(p, &params, workdir.as_deref());
                    }
                    Err(format!("启动失败：{e}"))
                }
            }
        }
        Action::Url { url } => {
            let u = url.trim();
            if u.is_empty() {
                return Err("网址为空".into());
            }
            open_with_shell(u)
        }
        Action::Command { cmd } => {
            let c = cmd.trim();
            if c.is_empty() {
                return Err("命令为空".into());
            }
            Command::new("cmd")
                .args(["/c", c])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("执行失败：{e}"))
        }
        Action::Folder { path } => {
            let p = path.trim();
            if p.is_empty() {
                return Err("目录为空".into());
            }
            Command::new("explorer")
                .arg(p)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("打开目录失败：{e}"))
        }
    }
}

/// 把空白拆分后的参数重新拼成 ShellExecute 用的命令行：
/// 含空白或双引号的 token 用双引号包住，内部双引号按 C 规则转义。
fn quote_args(tokens: &[&str]) -> String {
    let mut out = String::new();
    for (i, t) in tokens.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        if t.chars().any(|c| c.is_whitespace() || c == '"') {
            out.push('"');
            out.push_str(&t.replace('"', "\\\""));
            out.push('"');
        } else {
            out.push_str(t);
        }
    }
    out
}

/// 经 ShellExecuteW("runas") 提权启动（系统弹 UAC）。
/// ShellExecute 返回 HINSTANCE：大于 32 为成功，小于等于 32 是 SE_ERR_* 错误码。
fn run_elevated(exe: &str, params: &str, workdir: Option<&str>) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let op = wide("runas");
    let file = wide(exe);
    let par = wide(params);
    let dir = workdir.map(wide);

    // windows-sys 0.59 中 PCWSTR 是 *const u16 的别名、HINSTANCE 是 *mut c_void。
    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            if params.is_empty() {
                std::ptr::null::<u16>()
            } else {
                par.as_ptr()
            },
            dir.as_ref().map_or(std::ptr::null::<u16>(), |v| v.as_ptr()),
            SW_SHOWNORMAL,
        )
    } as isize;

    // ShellExecute 返回值大于 32 为成功，否则是 SE_ERR_* 错误码（低 16 位）。
    if ret > 32 {
        Ok(())
    } else {
        Err(format!("提权启动失败：{}", shell_error(ret)))
    }
}

/// ShellExecute 矮小错误码（SE_ERR_*，以及 UAC 取消的 1223）转人话。
fn shell_error(code: isize) -> String {
    let msg = match code {
        0 => "系统资源不足",
        2 => "找不到指定的文件",
        3 => "找不到指定的路径",
        5 | 1223 => "提权被取消，或当前账号不是管理员",
        8 => "内存不足",
        26 => "发生共享冲突",
        27 => "文件名无效",
        28 => "操作超时",
        29 => "DDE 事务失败",
        30 => "DDE 忙，无法完成",
        31 => "没有关联的程序",
        32 => "所需的 DLL 未找到",
        _ => "未知错误",
    };
    format!("{msg}（ShellExecute 错误码 {code}）")
}

fn open_with_shell(target: &str) -> Result<(), String> {
    Command::new("cmd")
        .args(["/c", "start", "", target])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_args_plain_and_quoted() {
        assert_eq!(quote_args(&["a", "b"]), "a b");
        assert_eq!(
            quote_args(&["C:\\Program Files\\x.exe", "/x"]),
            "\"C:\\Program Files\\x.exe\" /x"
        );
        assert_eq!(quote_args(&["he\"llo"]), "\"he\\\"llo\"");
        assert_eq!(quote_args(&[]), "");
    }

    #[test]
    fn shell_error_humanizes_common_codes() {
        assert!(shell_error(2).contains("文件"));
        assert!(shell_error(5).contains("取消"));
        assert!(shell_error(1223).contains("取消"));
        assert!(shell_error(99).contains("未知"));
    }

    #[test]
    fn elevation_code_is_740() {
        assert_eq!(ERROR_ELEVATION_REQUIRED, 740);
    }
}
