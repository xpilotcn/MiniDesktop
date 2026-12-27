use crate::config::{Action, Tile};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
            if p.to_lowercase().ends_with(".lnk") {
                return open_with_shell(p);
            }
            let mut cmd = Command::new(p);
            for a in args.split_whitespace() {
                cmd.arg(a);
            }
            cmd.creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("启动失败：{e}"))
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

fn open_with_shell(target: &str) -> Result<(), String> {
    Command::new("cmd")
        .args(["/c", "start", "", target])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开失败：{e}"))
}
