# Capture the MiniDesktop panel window as PNG (ASCII only: Windows PowerShell 5.1 reads ANSI).
param(
    [Parameter(Mandatory = $true)][string]$Out,
    [string]$ProcessName = 'minidesktop'
)

Add-Type -AssemblyName System.Drawing

$sig = @'
using System;
using System.Runtime.InteropServices;
public class W32 {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern IntPtr GetWindowDC(IntPtr h);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("gdi32.dll")] public static extern bool BitBlt(IntPtr dst, int x, int y, int w, int h, IntPtr src, int sx, int sy, int rop);
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
'@
if (-not ('W32' -as [type])) { Add-Type -TypeDefinition $sig }

$procIds = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
if (-not $procIds) { throw "process not found: $ProcessName" }

$script:found = [IntPtr]::Zero
$cb = [W32+EnumProc] {
    param($h, $p)
    $winPid = 0
    [void][W32]::GetWindowThreadProcessId($h, [ref]$winPid)
    if ($procIds -contains [int]$winPid -and [W32]::IsWindowVisible($h)) {
        $sb = New-Object System.Text.StringBuilder 256
        [void][W32]::GetWindowTextW($h, $sb, 256)
        if ($sb.ToString() -eq 'MiniDesktop') { $script:found = $h; return $false }
    }
    return $true
}
[void][W32]::EnumWindows($cb, [IntPtr]::Zero)
$found = $script:found
if ($found -eq [IntPtr]::Zero) { throw 'window "MiniDesktop" not found' }

$r = New-Object W32+RECT
[void][W32]::GetWindowRect($found, [ref]$r)
$w = $r.Right - $r.Left
$h2 = $r.Bottom - $r.Top
if ($w -le 0 -or $h2 -le 0) { throw "bad window size $w x $h2" }

$bmp = New-Object System.Drawing.Bitmap $w, $h2
$g = [System.Drawing.Graphics]::FromImage($bmp)
$dst = $g.GetHdc()
$src = [W32]::GetWindowDC([IntPtr]::Zero)
[void][W32]::BitBlt($dst, 0, 0, $w, $h2, $src, $r.Left, $r.Top, 0x00CC0020)
[void][W32]::ReleaseDC([IntPtr]::Zero, $src)
$g.ReleaseHdc($dst)
$g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
"captured {0}x{1} at {2},{3} -> {4}" -f $w, $h2, $r.Left, $r.Top, $Out
