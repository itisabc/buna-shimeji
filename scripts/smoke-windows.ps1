#Requires -Version 5.1
param([Parameter(Mandatory)][string]$ExePath)
$ErrorActionPreference = 'Stop'

# Observe only windows owned by the test process. No global mouse or keyboard input.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ShimejiSmoke {
    public struct Rect { public int Left, Top, Right, Bottom; }
    public struct Point { public int X, Y; }
    delegate bool Callback(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr hwnd, int index);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromPoint(Point pt, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint relation);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr CreateWindowExW(int ex, string cls, string title, uint style,
        int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr module, IntPtr param);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(
        IntPtr hwnd, System.Text.StringBuilder name, int max);

    public static IntPtr Find(uint pid, bool menu) {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr h, IntPtr unused) {
            uint owner;
            GetWindowThreadProcessId(h, out owner);
            if (owner != pid || !IsWindowVisible(h)) return true;
            if (menu) {
                var name = new System.Text.StringBuilder(64);
                GetClassNameW(h, name, name.Capacity);
                if (name.ToString() != "#32768") return true;
            } else {
                const int LayeredToolWindow = 0x80000 | 0x80;
                if ((GetWindowLongW(h, -20) & LayeredToolWindow) != LayeredToolWindow) return true;
            }
            found = h;
            return false;
        }, IntPtr.Zero);
        return found;
    }
    public static string LastSample { get; private set; }
    static IntPtr background;
    public static void DestroyBackground() {
        if (background == IntPtr.Zero) return;
        if (!DestroyWindow(background)) throw new InvalidOperationException("Could not destroy smoke-test background");
        background = IntPtr.Zero;
    }
    static bool Aligned(IntPtr hwnd, Rect expected) {
        Rect mascotRect, backgroundRect;
        return GetWindowRect(hwnd, out mascotRect) && expected.Equals(mascotRect) &&
            GetWindowRect(background, out backgroundRect) && expected.Equals(backgroundRect) &&
            NextVisibleWindow(hwnd) == background;
    }
    static IntPtr NextVisibleWindow(IntPtr hwnd) {
        const uint GW_HWNDNEXT = 2;
        do { hwnd = GetWindow(hwnd, GW_HWNDNEXT); }
        while (hwnd != IntPtr.Zero && !IsWindowVisible(hwnd));
        return hwnd;
    }
    public static bool HasMixedHitTest(IntPtr hwnd) {
        const int DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE = -3;
        var previous = SetThreadDpiAwarenessContext(new IntPtr(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE));
        if (previous == IntPtr.Zero) {
            LastSample = "could not set per-monitor DPI awareness";
            return false;
        }
        try { return Sample(hwnd); }
        finally { SetThreadDpiAwarenessContext(previous); }
    }
    static bool Sample(IntPtr hwnd) {
        Rect r;
        if (!GetWindowRect(hwnd, out r) || r.Right <= r.Left || r.Bottom <= r.Top) {
            LastSample = "no nonempty mascot rectangle";
            return false;
        }
        if (background == IntPtr.Zero) {
            const int WS_EX_NOACTIVATE_TOPMOST_TOOLWINDOW = 0x08000088;
            const uint WS_POPUP_STATIC_RECT = 0x80000106;
            background = CreateWindowExW(WS_EX_NOACTIVATE_TOPMOST_TOOLWINDOW, "STATIC", "", WS_POPUP_STATIC_RECT,
                0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        }
        const uint SWP_NOACTIVATE_SHOWWINDOW = 0x50;
        if (background == IntPtr.Zero ||
            !SetWindowPos(background, hwnd, r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top, SWP_NOACTIVATE_SHOWWINDOW) ||
            !Aligned(hwnd, r)) {
            LastSample = "could not align background with the mascot rectangle directly behind it";
            return false;
        }
        bool hit = false, pass = false;
        Point hitPoint = new Point(), passPoint = new Point();
        int sampled = 0;
        for (int y = r.Top + 1; y < r.Bottom && !(hit && pass); y += 4) {
            for (int x = r.Left + 1; x < r.Right; x += 4) {
                var pt = new Point { X=x, Y=y };
                if (MonitorFromPoint(pt, 0) == IntPtr.Zero) continue;
                sampled++;
                var target = WindowFromPoint(pt);
                if (target == hwnd) { hit = true; hitPoint = pt; }
                if (target == background) { pass = true; passPoint = pt; }
                if (hit && pass) break;
            }
        }
        bool confirmed = hit && pass && WindowFromPoint(hitPoint) == hwnd && WindowFromPoint(passPoint) == background;
        bool stable = Aligned(hwnd, r);
        LastSample = String.Format("rect={0},{1},{2},{3}; onScreen={4}; hitMascot={5}; hitBackground={6}; confirmed={7}; stable={8}",
            r.Left, r.Top, r.Right, r.Bottom, sampled, hit, pass, confirmed, stable);
        return confirmed && stable;
    }
}
'@

$exe = Get-Item -LiteralPath $ExePath
$app = Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -PassThru
try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $previous = $null
    $moved = $false
    while ($clock.Elapsed.TotalSeconds -lt 30) {
        if ($app.HasExited) { throw "Application exited during startup: $($app.ExitCode)" }
        $hwnd = [ShimejiSmoke]::Find($app.Id, $false)
        $r = New-Object ShimejiSmoke+Rect
        if ($hwnd -ne [IntPtr]::Zero -and [ShimejiSmoke]::GetWindowRect($hwnd, [ref]$r) -and
            ($r.Right - $r.Left) -gt 1 -and ($r.Bottom - $r.Top) -gt 1) {
            if ($previous -and $previous.Handle -eq $hwnd -and
                ($previous.X -ne $r.Left -or $previous.Y -ne $r.Top)) {
                $moved = $true
                Write-Output "Layered mascot moved: ($($previous.X),$($previous.Y)) -> ($($r.Left),$($r.Top))"
                break
            }
            $previous = @{ Handle=$hwnd; X=$r.Left; Y=$r.Top }
        }
        Start-Sleep -Milliseconds 30
    }
    if (!$moved) { throw 'No moving, sprite-sized layered mascot window observed' }

    $clock.Restart()
    $hitFailure = $null
    try {
        while (![ShimejiSmoke]::HasMixedHitTest($hwnd)) {
            if ($app.HasExited -or $clock.Elapsed.TotalSeconds -gt 20) {
                $hitFailure = "No mixed sprite/background hit test observed: $([ShimejiSmoke]::LastSample)"
                Write-Warning $hitFailure
                break
            }
            Start-Sleep -Milliseconds 30
        }
    } finally {
        [ShimejiSmoke]::DestroyBackground()
    }
    if (!$hitFailure) { Write-Output "Hit test: mascot and click-through points inside one sprite rectangle; $([ShimejiSmoke]::LastSample)" }

    # Right-button release opens the mascot menu. Do not move the real cursor.
    foreach ($msg in @(0x0204, 0x0205)) {
        if (![ShimejiSmoke]::PostMessageW($hwnd, $msg, [IntPtr]::Zero, [IntPtr]::Zero)) {
            throw 'Could not deliver the right-button event'
        }
    }
    $clock.Restart()
    while ([ShimejiSmoke]::Find($app.Id, $true) -eq [IntPtr]::Zero) {
        if ($app.HasExited -or $clock.Elapsed.TotalSeconds -gt 10) { throw 'No mascot popup observed' }
        Start-Sleep -Milliseconds 30
    }
    Write-Output 'Right-click: native popup visible'
    if ($hitFailure) { throw $hitFailure }
} finally {
    if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    $app.Dispose()
}
