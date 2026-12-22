# Shared by the tests that use virtual desktops of their own. Needs $Bin.
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class D {
  public struct R { public int L, T, Rt, B; }
  [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32")] public static extern uint MapVirtualKey(uint c, uint t);
  [DllImport("user32")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e);
  [DllImport("user32")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("dwmapi")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  [DllImport("dwmapi")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string c, string t);
  public static IntPtr[] Visible(string c) {
    var all = new System.Collections.Generic.List<IntPtr>(); var h = IntPtr.Zero;
    while ((h = FindWindowEx(IntPtr.Zero, h, c, null)) != IntPtr.Zero) if (IsWindowVisible(h)) all.Add(h);
    return all.ToArray();
  }
  public static string Frame(IntPtr h) { R r; DwmGetWindowAttribute(h, 9, out r, 16); return r.L + "," + r.T + "," + r.Rt + "," + r.B; }
  [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IProvider { [return: MarshalAs(UnmanagedType.IUnknown)] object QueryService(ref Guid s, ref Guid i); }
  [ComImport, Guid("53F5CA0B-158F-4124-900C-057158060B27"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IManager { int Count(); void MoveView(IntPtr view, IntPtr desktop); int CanMove(IntPtr view); IntPtr GetCurrent(); IntPtr GetAll(); void GetAdjacent(IntPtr from, int side, out IntPtr to); }
  [ComImport, Guid("1841C6D7-4F9D-42C0-AF41-8747538F10E5"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IViews { void A(); void B(); void C(); void ForWindow(IntPtr h, out IntPtr view); }
  public struct P { public int X, Y; }
  [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  public static IntPtr At(int x, int y) { P p; p.X = x; p.Y = y; return GetAncestor(WindowFromPoint(p), 2); }
  public static void Mouse(bool down) { mouse_event(down ? 2u : 4u, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80); }
  public static bool Here(IntPtr h) { int c; DwmGetWindowAttribute(h, 14, out c, 4); return c == 0; }
  public static void Key(int vk, bool up) {
    uint f = (uint)(up ? 2 : 0); if ((vk >= 0x21 && vk <= 0x28) || vk == 0x5B) f |= 1;
    keybd_event((byte)vk, (byte)MapVirtualKey((uint)vk, 0), f, UIntPtr.Zero); Thread.Sleep(20);
  }
  // Moves a window to the next (4) or previous (3) desktop, as Task View does.
  public static void Send(IntPtr h, int side) {
    var shell = (IProvider)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("C2F03A33-21F5-47FA-B4BB-156362A2F239")));
    var service = new Guid("C5E0CDCA-7B6E-41B2-9FC4-D93975CC467B"); var id = typeof(IManager).GUID; var views = typeof(IViews).GUID;
    var m = (IManager)shell.QueryService(ref service, ref id); var v = (IViews)shell.QueryService(ref views, ref views);
    IntPtr view, next; v.ForWindow(h, out view); m.GetAdjacent(m.GetCurrent(), side, out next); m.MoveView(view, next);
  }
  public static void Focus(IntPtr h) { mouse_event(1, 0, 0, 0, UIntPtr.Zero); SetForegroundWindow(h); Thread.Sleep(150); }
}
'@
[void][D]::SetProcessDpiAwarenessContext([IntPtr](-4))
$WIN = 0x5B; $SHIFT = 0x10; $CTRL = 0x11; $LEFT = 0x25; $RIGHT = 0x27
$prefix = 'GPDesk'; $fails = 0; $procs = @(); $h = @{}; $made = @()
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops'

function Now { $b = (Get-ItemProperty $key).CurrentVirtualDesktop; if ($b) { [BitConverter]::ToString($b) } }
function All { $b = (Get-ItemProperty $key).VirtualDesktopIDs; for ($i = 0; $i -lt $b.Length; $i += 16) { [BitConverter]::ToString($b, $i, 16) } }
function Until($test, $seconds = 4) { foreach ($i in 1..($seconds * 20)) { if (& $test) { return $true }; Start-Sleep -m 50 }; $false }
function Mine { $h.Values -contains [D]::GetForegroundWindow() }
function Keys([int[]]$k) { foreach ($x in $k) { [D]::Key($x, $false) }; [array]::Reverse($k); foreach ($x in $k) { [D]::Key($x, $true) } }
function Press([int[]]$k) { if (!(Mine)) { throw 'focus left the test windows, stopping' }; Keys $k; Start-Sleep -m 250 }
function Focus($n) { if (!(Until { [D]::Focus($h[$n]); [D]::GetForegroundWindow() -eq $h[$n] })) { throw "could not focus $n" } }
function Check($what, $ok, $info = '') { if ($ok) { "ok    $what" } else { $script:fails++; "FAIL  $what  $info" } }
function Ctl { & "$Bin\ghostctl.exe" @args; if ($LASTEXITCODE) { throw "ghostctl $args failed" } }
function Open($n, $x) {
  $code = "Add-Type -A System.Windows.Forms;`$f=New-Object Windows.Forms.Form;`$f.Text='$prefix $n';`$f.StartPosition='Manual';`$f.Left=$x;`$f.Top=250;`$f.Width=700;`$f.Height=500;[Windows.Forms.Application]::Run(`$f)"
  $script:procs += Start-Process powershell "-NoProfile -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))" -NoNewWindow -PassThru
}
function Opened($n) {
  if (!(Until { $script:w = [D]::FindWindow([NullString]::Value, "$prefix $n"); [D]::IsWindowVisible($script:w) } 40)) { throw "$n did not open" }
  $script:h[$n] = $script:w
}
# The panes of the current desktop by window name, once every window is in place.
function Panes {
  @(Ctl list) | % { $c = $_ -split "`t"; $n = $h.Keys | ? { ('0x{0:x}' -f [long]$h[$_]) -eq $c[3] }; [pscustomobject]@{ Name = $(if ($n) { $n } elseif ($c[3] -eq '-') { '-' } else { '?' }); Rect = $c[2]; H = $(if ($n) { $h[$n] }) } }
}
function Expect($what, $want) {
  $ok = Until { $script:p = @(Panes); (($script:p.Name -join ' ') -eq $want) -and !($script:p | ? { $_.H -and [D]::Frame($_.H) -ne $_.Rect }) }
  Check $what $ok "panes: $($p.Name -join ' '), want: $want"
}
$home0 = Now

function Use-Settings {
  $env:GHOSTPANE_DATA = "$env:TEMP\gp-data-$PID"; $env:GHOSTPANE_CONFIG = [IO.Path]::GetTempFileName(); Set-Content $env:GHOSTPANE_CONFIG 'update_check=false'
}
# Adds a desktop at the end and goes there.
function Add-Desktop {
  $old = @(All); if ($made) { Keys $WIN, $CTRL, 0x44 } else { Press $WIN, $CTRL, 0x44 }
  if (!(Until { @(All).Count -gt $old.Count -and $old -notcontains (Now) })) { throw 'could not add a desktop' }
  $script:made += Now; Start-Sleep -m 700
}
# Quits Ghostpane, removes our desktops and goes back to where the user was.
function Close-Everything {
  if ($gp -and !$gp.HasExited) { Start-Sleep -m 500; if (!$gp.HasExited) { $gp.Kill() } }
  # Close our desktops, each time from one of our own windows on it.
  foreach ($d in @($made)[$made.Count..0] | ? { $_ }) {
    foreach ($try in 1..12) { if ((Now) -eq $d) { break }; $i = @(All); $k = if ([array]::IndexOf($i, (Now)) -lt [array]::IndexOf($i, $d)) { $RIGHT } else { $LEFT }; Keys $WIN, $CTRL, $k; Start-Sleep -m 700 }
    $w = $h.Values | ? { [D]::Here($_) } | select -First 1
    if (!$w) { Open "End$d" 300; Opened "End$d"; $w = $h["End$d"] }
    [D]::Focus($w)
    if ((Now) -eq $d -and [D]::GetForegroundWindow() -eq $w) { Keys $WIN, $CTRL, 0x73; Start-Sleep -m 800 } else { "NOTE  a test desktop is still open" }
  }
  $procs | ? { !$_.HasExited } | % { $_.Kill() }
  # Closing the last window can make Windows show the desktop of whatever gets the focus.
  Start-Sleep -m 1000
  foreach ($try in 1..12) { if (!$home0 -or (Now) -eq $home0) { break }; $i = @(All); $k = if ([array]::IndexOf($i, (Now)) -lt [array]::IndexOf($i, $home0)) { $RIGHT } else { $LEFT }; Keys $WIN, $CTRL, $k; Start-Sleep -m 700 }
  foreach ($k in $WIN, $SHIFT, $CTRL) { [D]::Key($k, $true) }
  if ($env:GHOSTPANE_CONFIG) { Remove-Item $env:GHOSTPANE_CONFIG; Remove-Item $env:GHOSTPANE_DATA -Recurse -EA SilentlyContinue }
}
