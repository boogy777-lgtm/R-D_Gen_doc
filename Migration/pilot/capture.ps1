# CI-only, captures the client area of this test's editor HWND. Never copy the desktop.
param([long]$Hwnd, [uint32]$OwnerPid, [string]$Destination)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class EditorCapture {
    [StructLayout(LayoutKind.Sequential)]
    public struct Bounds { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Bounds r);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] public static extern bool BitBlt(IntPtr dest, int x, int y, int w, int height, IntPtr src, int sx, int sy, int op);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dst, uint flags);
}
'@
[uint32]$editor = 0
$rect = New-Object EditorCapture+Bounds
$handle = [IntPtr]::new($Hwnd)
[void][EditorCapture]::GetWindowThreadProcessId($handle, [ref]$editor)
if ($editor -ne $OwnerPid -or ![EditorCapture]::GetClientRect($handle, [ref]$rect)) {
    throw 'Wrong process or no editor client rectangle'
}
$bitmap = [Drawing.Bitmap]::new($rect.Right, $rect.Bottom, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
try {
    foreach ($method in @("PrintWindow", "WindowDC")) {
        $canvas = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $dc = $canvas.GetHdc()
            try {
                if ($method -eq "PrintWindow") {
                    if (![EditorCapture]::PrintWindow($handle, $dc, 3)) { continue }
                } else {
                    [void][EditorCapture]::GetWindowThreadProcessId($handle, [ref]$editor)
                    if ($editor -ne $OwnerPid) { throw 'Window owner changed' }
                    $source = [EditorCapture]::GetDC($handle)
                    if ($source -eq [IntPtr]::Zero) { throw 'Missing window device context' }
                    try {
                        if (![EditorCapture]::BitBlt($dc,0,0,$bitmap.Width,$bitmap.Height,$source,0,0,0xCC0020)) {
                            throw 'Cannot copy window pixels'
                        }
                    } finally { [void][EditorCapture]::ReleaseDC($handle, $source) }
                }
            } finally { $canvas.ReleaseHdc($dc) }
        } finally { $canvas.Dispose() }
        $colors = @{}
        for ($y=0; $y -lt $bitmap.Height; $y+=4) {
            for ($x=0; $x -lt $bitmap.Width; $x+=4) {
                $colors[$bitmap.GetPixel($x,$y).ToArgb()] = 1
            }
            if ($colors.Count -ge 16) { break }
        }
        if ($colors.Count -ge 16) {
            $bitmap.Save($Destination, [Drawing.Imaging.ImageFormat]::Png)
            Write-Output "Captured client area with $method"
            return
        }
    }
    throw 'The Windows session returned a blank frame'
} finally { $bitmap.Dispose() }
