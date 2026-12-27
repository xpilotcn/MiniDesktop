# QA 截图脚本：在当前桌面会话里按「主题 × 弹窗」组合启动 MiniDesktop 并截窗口图
# 用法： & D:\MY_Code\MiniDesktop\tools\qa-shots.ps1
# 输出： D:\MY_Code\MiniDesktop\tools\qa\*.png

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe  = Join-Path $root 'minidesktop.exe'
$out  = Join-Path $PSScriptRoot 'qa'
$cfgP = Join-Path $root 'config.json'
$flagP = Join-Path $root 'qa.flag'
if (!(Test-Path $out)) { New-Item -ItemType Directory -Path $out | Out-Null }

Add-Type -AssemblyName System.Drawing
if (-not ('QaWin' -as [type])) {
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class QaWin {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern int GetWindowTextLength(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
}
'@
}

function Shot-One([IntPtr]$hwnd, [string]$path) {
  $r = New-Object QaWin+RECT
  [void][QaWin]::GetWindowRect($hwnd, [ref]$r)
  $w = $r.Right - $r.Left; $h = $r.Bottom - $r.Top
  if ($w -lt 40 -or $h -lt 20) { return }
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $dc = $g.GetHdc()
  [void][QaWin]::PrintWindow($hwnd, $dc, 2)   # PW_RENDERFULLCONTENT
  $g.ReleaseHdc($dc)
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
}

function Shot-App([int]$procId, [string]$prefix) {
  $cb = [QaWin+EnumProc]{
    param($h, $p)
    $pid2 = 0
    [void][QaWin]::GetWindowThreadProcessId($h, [ref]$pid2)
    if ($pid2 -eq $script:targetPid -and [QaWin]::IsWindowVisible($h)) {
      $sb = New-Object System.Text.StringBuilder 256
      [void][QaWin]::GetWindowText($h, $sb, 256)
      $t = $sb.ToString()
      if ($t) { $script:shots += ,@($h, $t) }
    }
    return $true
  }
  $script:targetPid = $procId
  $script:shots = @()
  [void][QaWin]::EnumWindows($cb, [IntPtr]::Zero)
  foreach ($s in $script:shots) {
    $name = ($s[1] -replace '[\\/:*?"<>|]', '_')
    Shot-One $s[0] (Join-Path $out ("{0}-{1}.png" -f $prefix, $name))
  }
}

function Set-Theme([string]$t) {
  $j = Get-Content $cfgP -Raw | ConvertFrom-Json
  $j.theme = $t
  $j.edge_hide = $false
  $j.dock = 'Top'
  $j.pos = @(0, 0)
  ($j | ConvertTo-Json -Depth 12) | Set-Content $cfgP -Encoding utf8
}

$orig = Get-Content $cfgP -Raw | ConvertFrom-Json
$origTheme = $orig.theme

foreach ($theme in @('Light', 'Dark')) {
  foreach ($qa in @('', 'tile', 'group', 'settings')) {
    Get-Process minidesktop -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    if ($qa) { Set-Content $flagP $qa -Encoding ascii -NoNewline } elseif (Test-Path $flagP) { Remove-Item $flagP -Force }
    Set-Theme $theme
    $p = Start-Process -FilePath $exe -PassThru
    Start-Sleep -Milliseconds 2600
    $tag = if ($qa) { "$theme-$qa" } else { "$theme-main" }
    Shot-App $p.Id $tag
    $p | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
  }
}

if (Test-Path $flagP) { Remove-Item $flagP -Force }
$j = Get-Content $cfgP -Raw | ConvertFrom-Json
$j.theme = $origTheme
$j.edge_hide = $true
($j | ConvertTo-Json -Depth 12) | Set-Content $cfgP -Encoding utf8
Get-ChildItem $out -Filter *.png | ForEach-Object { "$($_.Name)`t$([int]($_.Length/1024))KB" }
