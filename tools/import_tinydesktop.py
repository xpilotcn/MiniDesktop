"""把旧版 TinyDesktop 的配置（dist/config.json）里的磁块导入 MiniDesktop 配置。

用法：python import_tinydesktop.py [旧配置] [新配置] [分组名]
- 只新增一个分组，原有分组/设置一律不动；
- 改之前先把新配置备份成 config.json.bak-时间戳；
- 颜色 #rrggbb -> [r,g,b,255]；website 自动补 https://，application 的 / 换成 \。
"""
import json
import shutil
import sys
import time

OLD = sys.argv[1] if len(sys.argv) > 1 else r"D:\MY_Code\TinyDesktop\dist\config.json"
NEW = sys.argv[2] if len(sys.argv) > 2 else r"D:\MY_Code\MiniDesktop\config.json"
GROUP = sys.argv[3] if len(sys.argv) > 3 else "旧版导入"
MAX_LABEL = 8


def rgba(h, default=(120, 120, 120, 255)):
    if not isinstance(h, str) or not h.startswith("#") or len(h) < 7:
        return list(default)
    try:
        return [int(h[1:3], 16), int(h[3:5], 16), int(h[5:7], 16), 255]
    except ValueError:
        return list(default)


def label_of(icon):
    for key in ("text", "name", "title"):
        v = (icon.get(key) or "").strip()
        if v:
            return v[:MAX_LABEL]
    return ""


def action_of(icon):
    kind = (icon.get("type") or "").lower()
    target = (icon.get("target") or "").strip()
    if kind == "website":
        if not target.lower().startswith(("http://", "https://")):
            target = "https://" + target
        return {"Url": {"url": target}}
    return {"Program": {"path": target.replace("/", "\\"), "args": ""}}


def main():
    with open(OLD, encoding="utf-8-sig") as f:
        old = json.load(f)
    with open(NEW, encoding="utf-8-sig") as f:
        cfg = json.load(f)

    bak = NEW + ".bak-" + time.strftime("%Y%m%d-%H%M%S")
    shutil.copy2(NEW, bak)

    tiles = []
    for icon in old.get("icons", []):
        tiles.append(
            {
                "label": label_of(icon),
                "bg": rgba(icon.get("color")),
                "fg": [255, 255, 255, 255],
                "font_size": 0.0,
                "bold": True,
                "font": "",
                "remark": (icon.get("title") or "").strip(),
                "show_remark": True,
                "action": action_of(icon),
            }
        )

    cfg["groups"].append(
        {
            "name": GROUP[:6],
            "fg": [240, 240, 240, 255],
            "tag_bg": [212, 148, 74, 255],
            "font_size": 0.0,
            "font": "",
            "tiles": tiles,
        }
    )
    cfg["active_group"] = len(cfg["groups"]) - 1

    # 网格容得下：列 x 行 的格子数要 >= 磁块数 + 1（还要留一个「＋」）
    need = len(tiles) + 1
    if cfg["cols"] * cfg["rows"] < need:
        cfg["rows"] = -(-need // cfg["cols"])

    with open(NEW, "w", encoding="utf-8") as f:
        json.dump(cfg, f, ensure_ascii=False, indent=2)

    print(f"备份 -> {bak}")
    print(f"新增分组「{cfg['groups'][-1]['name']}」：{len(tiles)} 块，网格 {cfg['cols']}x{cfg['rows']}")
    for t in tiles:
        act = t["action"]
        detail = act.get("Url", {}).get("url") or act.get("Program", {}).get("path")
        print(f"  {t['label'] or '(无字)':<8} {detail}")


if __name__ == "__main__":
    main()
