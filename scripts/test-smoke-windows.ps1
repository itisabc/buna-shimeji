#Requires -Version 5.1
$ErrorActionPreference = 'Stop'

$smoke = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'smoke-windows.ps1')
$native = [regex]::Match($smoke, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@").Groups[1].Value
Add-Type -TypeDefinition ($native + @'

public static class OpaqueSmokeFixture {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr CreateWindowExW(int ex, string cls, string title, uint style,
        int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr module, IntPtr param);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(ShimejiSmoke.Point point);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    public static IntPtr Show(int offset, int width) {
        const int WS_EX_NOACTIVATE_TOPMOST_TOOLWINDOW = 0x08000088;
        const uint WS_POPUP_STATIC_RECT = 0x80000106, SWP_NOACTIVATE_SHOWWINDOW = 0x50;
        var hwnd = CreateWindowExW(WS_EX_NOACTIVATE_TOPMOST_TOOLWINDOW,
            "STATIC", "", WS_POPUP_STATIC_RECT, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        if (hwnd == IntPtr.Zero) throw new InvalidOperationException("Could not create fixture window");
        if (SetWindowPos(hwnd, new IntPtr(-1), GetSystemMetrics(0) / 2 + offset, GetSystemMetrics(1) / 2,
                width, 120, SWP_NOACTIVATE_SHOWWINDOW)) return hwnd;
        DestroyWindow(hwnd);
        throw new InvalidOperationException("Could not show opaque fixture window");
    }
}
'@)

$target = [IntPtr]::Zero
$cover = [IntPtr]::Zero
$dpi = [OpaqueSmokeFixture]::SetThreadDpiAwarenessContext([IntPtr](-3))
if ($dpi -eq [IntPtr]::Zero) { throw 'Could not set per-monitor DPI awareness for fixture' }
try {
    $target = [OpaqueSmokeFixture]::Show(0, 160)
    $cover = [OpaqueSmokeFixture]::Show(80, 80)
    $rect = New-Object ShimejiSmoke+Rect
    if (![ShimejiSmoke]::GetWindowRect($target, [ref]$rect)) { throw 'Could not read fixture rectangle' }
    $point = New-Object ShimejiSmoke+Point
    $point.Y = $rect.Top + 10
    $point.X = $rect.Left + 10
    $exposed = [OpaqueSmokeFixture]::WindowFromPoint($point)
    $point.X = $rect.Right - 10
    $covered = [OpaqueSmokeFixture]::WindowFromPoint($point)
    if ($exposed -ne $target -or $covered -ne $cover) {
        throw "Fixture did not expose both target ($exposed / $target) and cover ($covered / $cover) at $($rect.Left),$($rect.Top)"
    }

    $observations = @(1..3 | ForEach-Object { [ShimejiSmoke]::HasMixedHitTest($target) })
    Write-Output "Opaque target with third-window cover: $($observations -join ', ')"
    Write-Output "Last probe: $([ShimejiSmoke]::LastSample)"
    if ($observations -contains $true) { throw 'Fully opaque target was accepted as click-through' }
} finally {
    if ([ShimejiSmoke].GetMethod('DestroyBackground')) { [ShimejiSmoke]::DestroyBackground() }
    if ($cover -ne [IntPtr]::Zero) { $null = [OpaqueSmokeFixture]::DestroyWindow($cover) }
    if ($target -ne [IntPtr]::Zero) { $null = [OpaqueSmokeFixture]::DestroyWindow($target) }
    $null = [OpaqueSmokeFixture]::SetThreadDpiAwarenessContext($dpi)
}
