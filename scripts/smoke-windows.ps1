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
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint relation);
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
    static string WindowClass(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return "(none)";
        var name = new System.Text.StringBuilder(128);
        GetClassNameW(hwnd, name, name.Capacity);
        return name.ToString();
    }
    public static string LastSample { get; private set; }
    static IntPtr lastOther;
    public static bool SampledWindowAbove(IntPtr hwnd) {
        var root = GetAncestor(lastOther, 2); // GA_ROOT
        for (int i = 0; i < 256; i++) {
            hwnd = GetWindow(hwnd, 3); // GW_HWNDPREV
            if (hwnd == IntPtr.Zero) break;
            if (hwnd == root) return true;
        }
        return false;
    }
    public static bool HasMixedHitTest(IntPtr hwnd) {
        Rect r, after;
        if (!GetWindowRect(hwnd, out r)) {
            LastSample = "mascot window no longer exists";
            return false;
        }
        bool hit = false, pass = false;
        int sampled = 0;
        IntPtr other = IntPtr.Zero;
        for (int y = r.Top + 1; y < r.Bottom && !(hit && pass); y += 4) {
            for (int x = r.Left + 1; x < r.Right; x += 4) {
                var pt = new Point { X=x, Y=y };
                if (MonitorFromPoint(pt, 0) == IntPtr.Zero) continue;
                sampled++;
                var target = WindowFromPoint(pt);
                if (target == hwnd) hit = true; else { pass = true; other = target; }
                if (hit && pass) break;
            }
        }
        bool stable = GetWindowRect(hwnd, out after) && r.Equals(after);
        lastOther = other;
        LastSample = String.Format("rect={0},{1},{2},{3}; onScreen={4}; hit={5}; pass={6}; stable={7}; other={8}; foreground={9}",
            r.Left, r.Top, r.Right, r.Bottom, sampled, hit, pass, stable, WindowClass(other), WindowClass(GetForegroundWindow()));
        return hit && pass && stable;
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
    while (![ShimejiSmoke]::HasMixedHitTest($hwnd)) {
        if ($app.HasExited -or $clock.Elapsed.TotalSeconds -gt 20) {
            $hitFailure = "No mixed sprite/background hit test observed: $([ShimejiSmoke]::LastSample); otherAboveMascot=$([ShimejiSmoke]::SampledWindowAbove($hwnd))"
            Write-Warning $hitFailure
            break
        }
        Start-Sleep -Milliseconds 30
    }
    if (!$hitFailure) { Write-Output 'Hit test: mascot and click-through points inside one sprite rectangle' }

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
