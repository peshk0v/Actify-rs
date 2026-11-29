param(
    [string]$Exe = "target\release\actify-rs.exe",
    [string]$OutDir = "target\ui-screenshots",
    [int]$WaitMs = 1500
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Shot {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc proc, IntPtr lParam);
    [DllImport("user32.dll")] public static extern int GetClassName(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT point);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }

    public static IntPtr FindMain(uint processId) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid != processId) return true;
            var cls = new StringBuilder(128);
            GetClassName(h, cls, 128);
            RECT r;
            if (cls.ToString() == "Window Class" && GetWindowRect(h, out r) && r.Right - r.Left > 400) {
                found = h; return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@
[Shot]::SetProcessDPIAware() | Out-Null

$null = New-Item -ItemType Directory -Force -Path $OutDir

function Click-At([int]$screenX, [int]$screenY) {
    $saved = New-Object Shot+POINT
    [Shot]::GetCursorPos([ref]$saved) | Out-Null
    [Shot]::SetCursorPos($screenX, $screenY) | Out-Null
    Start-Sleep -Milliseconds 90
    [Shot]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 50
    [Shot]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 150
    [Shot]::SetCursorPos($saved.X, $saved.Y) | Out-Null
}

function Capture([IntPtr]$handle, [string]$name) {
    $rect = New-Object Shot+RECT
    [Shot]::GetWindowRect($handle, [ref]$rect) | Out-Null
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    $bitmap = New-Object System.Drawing.Bitmap $width, $height
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    [Shot]::PrintWindow($handle, $hdc, 2) | Out-Null
    $graphics.ReleaseHdc($hdc)
    $graphics.Dispose()
    $file = Join-Path $OutDir ("{0}.png" -f $name)
    $bitmap.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    Write-Output ("{0} ({1}x{2})" -f $file, $width, $height)
}

$process = Start-Process -FilePath (Resolve-Path $Exe).Path -PassThru
try {
    $deadline = (Get-Date).AddSeconds(25)
    $handle = [IntPtr]::Zero
    while ((Get-Date) -lt $deadline -and $handle -eq [IntPtr]::Zero) {
        Start-Sleep -Milliseconds 300
        $process.Refresh()
        if ($process.HasExited) { throw "Actify-rs exited during startup." }
        $handle = [Shot]::FindMain([uint32]$process.Id)
    }
    if ($handle -eq [IntPtr]::Zero) { throw "Main window was not found." }

    [Shot]::ShowWindow($handle, 5) | Out-Null
    [Shot]::SetForegroundWindow($handle) | Out-Null
    Start-Sleep -Milliseconds $WaitMs

    $rect = New-Object Shot+RECT
    [Shot]::GetWindowRect($handle, [ref]$rect) | Out-Null
    $scale = ($rect.Right - $rect.Left) / 780.0
    Write-Output ("window rect {0},{1} {2}x{3} scale {4:0.##}" -f $rect.Left, $rect.Top, ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top), $scale)

    Capture $handle "now-playing"

    foreach ($nav in @(
        @{ name = "platforms"; y = 124 },
        @{ name = "settings"; y = 167 },
        @{ name = "about"; y = 210 }
    )) {
        Click-At ([int]($rect.Left + 88 * $scale)) ([int]($rect.Top + $nav.y * $scale))
        Start-Sleep -Milliseconds 600
        Capture $handle $nav.name
    }
}
finally {
    if (-not $process.HasExited) {
        $process.CloseMainWindow() | Out-Null
        if (-not $process.WaitForExit(3000)) {
            $process.Kill()
            $process.WaitForExit(3000) | Out-Null
        }
    }
}
