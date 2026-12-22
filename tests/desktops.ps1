# Checks panes on separate virtual desktops, and moving windows between them.
#   powershell -ExecutionPolicy Bypass -File tests\desktops.ps1
# It adds two desktops at the end, works only there with its own windows, removes them
# and returns to the one you were on. Hands off mouse and keyboard while it runs.
param([string]$Bin = "$PSScriptRoot\..\target\release")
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
  public static string Frame(IntPtr h) { R r; DwmGetWindowAttribute(h, 9, out r, 16); return r.L + "," + r.T + "," + r.Rt + "," + r.B; }
  [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IProvider { [return: MarshalAs(UnmanagedType.IUnknown)] object QueryService(ref Guid s, ref Guid i); }
  [ComImport, Guid("53F5CA0B-158F-4124-900C-057158060B27"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IManager { int Count(); void MoveView(IntPtr view, IntPtr desktop); int CanMove(IntPtr view); IntPtr GetCurrent(); IntPtr GetAll(); void GetAdjacent(IntPtr from, int side, out IntPtr to); }
  [ComImport, Guid("1841C6D7-4F9D-42C0-AF41-8747538F10E5"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IViews { void A(); void B(); void C(); void ForWindow(IntPtr h, out IntPtr view); }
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
$fails = 0; $procs = @(); $h = @{}; $made = @()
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
  $code = "Add-Type -A System.Windows.Forms;`$f=New-Object Windows.Forms.Form;`$f.Text='GPDesk $n';`$f.StartPosition='Manual';`$f.Left=$x;`$f.Top=250;`$f.Width=700;`$f.Height=500;[Windows.Forms.Application]::Run(`$f)"
  $script:procs += Start-Process powershell "-NoProfile -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))" -NoNewWindow -PassThru
}
function Opened($n) {
  if (!(Until { $script:w = [D]::FindWindow([NullString]::Value, "GPDesk $n"); [D]::IsWindowVisible($script:w) } 10)) { throw "$n did not open" }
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
try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  $env:GHOSTPANE_CONFIG = [IO.Path]::GetTempFileName(); Set-Content $env:GHOSTPANE_CONFIG 'update_check=false'
  Open S 300; Opened S; Focus S
  foreach ($i in 1, 2) {
    $old = @(All); if ($i -eq 1) { Press $WIN, $CTRL, 0x44 } else { Keys $WIN, $CTRL, 0x44 }
    if (!(Until { @(All).Count -gt $old.Count -and $old -notcontains (Now) })) { throw 'could not add a desktop' }
    $made += Now; Start-Sleep -m 700
  }
  $one, $two = $made
  Open C 300; Opened C; Start-Sleep -m 300                      # C on desktop two
  Focus C; Press $WIN, $CTRL, $LEFT; [void](Until { (Now) -eq $one }); Start-Sleep -m 700
  Open A 200; Open B 1200; Opened A; Opened B; Start-Sleep -m 300 # A and B on desktop one
  $gp = Start-Process "$Bin\ghostpane.exe" '--background' -PassThru; Start-Sleep -m 800

  Ctl split-vertical --window 'GPDesk A'; Ctl dock --window 'GPDesk B'; Expect 'desktop one has its panes' 'A B'
  Focus B; Press $WIN, $CTRL, $RIGHT; [void](Until { (Now) -eq $two }); Start-Sleep -m 900
  Expect 'desktop two starts empty' '-'
  Focus C; Ctl split-vertical --window 'GPDesk C';              Expect 'and gets its own panes' 'C -'
  Press $WIN, $CTRL, $LEFT; [void](Until { (Now) -eq $one }); Start-Sleep -m 900
  Expect 'desktop one is unchanged' 'A B'

  [D]::Send($h.B, 4); Expect 'moving a window away in Task View empties its pane' 'A -'
  Focus A; Press $WIN, $CTRL, $RIGHT; [void](Until { (Now) -eq $two }); Start-Sleep -m 900
  Expect 'and it arrives undocked' 'C -'; Check 'on the other desktop' ([D]::Here($h.B))
  [D]::Send($h.B, 3); Focus C; Press $WIN, $CTRL, $LEFT; [void](Until { (Now) -eq $one }); Start-Sleep -m 900
  Ctl dock --window 'GPDesk B'; Expect 'back again' 'A B'

  Focus B; Press $WIN, $SHIFT, $RIGHT
  Check 'move right at the edge goes to the next desktop' (Until { (Now) -eq $two })
  Expect 'the window lands in the empty pane' 'C B'
  Check 'it is really there' ([D]::Here($h.B)); Check 'and has the focus' (Until { [D]::GetForegroundWindow() -eq $h.B })
  Start-Sleep -m 900; Check 'and keeps it' ([D]::GetForegroundWindow() -eq $h.B); Expect 'and stays docked' 'C B'
  Press $WIN, $SHIFT, $RIGHT; Start-Sleep -m 900
  Check 'nothing happens past the last desktop' ((Now) -eq $two); Expect 'panes are the same' 'C B'

  Focus C; Press $WIN, $SHIFT, $LEFT
  Check 'move left goes back a desktop' (Until { (Now) -eq $one }); Expect 'and fills the pane B left' 'A C'
  Focus A; Press $WIN, $SHIFT, $RIGHT; Expect 'inside a desktop, move still swaps' 'C A'
  Press $WIN, $SHIFT, $RIGHT; [void](Until { (Now) -eq $two }); Expect 'A joins B' 'A B'
  Start-Sleep -m 900
  Focus A; Press $WIN, $SHIFT, $LEFT; [void](Until { (Now) -eq $one }); Expect 'and returns' 'C A'
  Start-Sleep -m 900
  Focus C; Ctl split-horizontal --window 'GPDesk C'; Ctl close-pane --window 'GPDesk A'; Ctl close-pane --window 'GPDesk C'; Ctl dock --window 'GPDesk C'
  Expect 'one full pane' 'C'
  # Desktop two has a free pane on the left, B on the right. Fill it, so that all are taken.
  Focus A; Ctl dock --window 'GPDesk A'; Expect 'A replaces C' 'A'; Focus A
  Press $WIN, $SHIFT, $RIGHT; [void](Until { (Now) -eq $two }); Expect 'A fills the free pane' 'A B'; Start-Sleep -m 900
  Focus A; Press $WIN, $CTRL, $LEFT; [void](Until { (Now) -eq $one }); Start-Sleep -m 900
  Focus C; Ctl dock --window 'GPDesk C'; Expect 'C docked alone' 'C'; Focus C
  Press $WIN, $SHIFT, $RIGHT; [void](Until { (Now) -eq $two }); Start-Sleep -m 900
  Expect 'with no free pane nobody is pushed out' 'A B'; Check 'and C floats there' ([D]::Here($h.C))

  # Closing desktop two sends its windows to desktop one, undocked.
  Focus A; if ((Now) -ne $two) { throw 'on the wrong desktop' }
  Press $WIN, $CTRL, 0x73; [void](Until { (Now) -eq $one }); $made = @($one); Start-Sleep -m 900
  Expect 'closing a desktop leaves its windows undocked' '-'
  Check 'and they are all here' ([D]::Here($h.A) -and [D]::Here($h.B) -and [D]::Here($h.C))
  Ctl quit
} finally {
  if ($gp -and !$gp.HasExited) { Start-Sleep -m 500; if (!$gp.HasExited) { $gp.Kill() } }
  # Close our desktops, each time from one of our own windows on it.
  foreach ($d in @($made)[-1..-2] | ? { $_ }) {
    foreach ($n in 1..12) { if ((Now) -eq $d) { break }; $i = @(All); $k = if ([array]::IndexOf($i, (Now)) -lt [array]::IndexOf($i, $d)) { $RIGHT } else { $LEFT }; Keys $WIN, $CTRL, $k; Start-Sleep -m 700 }
    $w = $h.Values | ? { [D]::Here($_) } | select -First 1
    if (!$w) { Open "End$d" 300; Opened "End$d"; $w = $h["End$d"] }
    [D]::Focus($w)
    if ((Now) -eq $d -and [D]::GetForegroundWindow() -eq $w) { Keys $WIN, $CTRL, 0x73; Start-Sleep -m 800 } else { "NOTE  a test desktop is still open" }
  }
  $procs | ? { !$_.HasExited } | % { $_.Kill() }
  foreach ($n in 1..12) { if (!$home0 -or (Now) -eq $home0) { break }; $i = @(All); $k = if ([array]::IndexOf($i, (Now)) -lt [array]::IndexOf($i, $home0)) { $RIGHT } else { $LEFT }; Keys $WIN, $CTRL, $k; Start-Sleep -m 700 }
  foreach ($k in $WIN, $SHIFT, $CTRL) { [D]::Key($k, $true) }
  if ($env:GHOSTPANE_CONFIG) { Remove-Item $env:GHOSTPANE_CONFIG }
}
"$fails failed, $(@(All).Count) desktops, back where we started: $((Now) -eq $home0)"; exit $fails
