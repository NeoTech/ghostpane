# End-to-end check: starts Ghostpane, opens its own test windows, presses the real
# (default) shortcuts and checks where the windows end up.
#   powershell -ExecutionPolicy Bypass -File tests\smoke.ps1
# Hands off mouse and keyboard while it runs. It only presses keys while one of its
# own windows has the focus, and stops otherwise. Quit a running Ghostpane first.
param([string]$Exe = "$PSScriptRoot\..\target\release\ghostpane.exe", [string]$Shots = "")
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class T {
  public struct R { public int L, T, Rt, B; }
  [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32", CharSet = CharSet.Unicode)] public static extern short VkKeyScan(char c);
  [DllImport("user32")] public static extern uint MapVirtualKey(uint c, uint t);
  [DllImport("user32")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e);
  [DllImport("user32")] public static extern void mouse_event(uint f, int x, int y, int d, UIntPtr e);
  [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("dwmapi")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string c, string t);
  public static IntPtr[] Visible(string c) {
    var all = new System.Collections.Generic.List<IntPtr>(); var h = IntPtr.Zero;
    while ((h = FindWindowEx(IntPtr.Zero, h, c, null)) != IntPtr.Zero) if (IsWindowVisible(h)) all.Add(h);
    return all.ToArray();
  }
  public static R Frame(IntPtr h) { R r; DwmGetWindowAttribute(h, 9, out r, 16); return r; }
  public static void Key(int vk, bool up) {
    uint f = (uint)(up ? 2 : 0); if ((vk >= 0x21 && vk <= 0x28) || vk == 0x5B) f |= 1;
    keybd_event((byte)vk, (byte)MapVirtualKey((uint)vk, 0), f, UIntPtr.Zero); Thread.Sleep(20);
  }
  public static void Focus(IntPtr h) { mouse_event(1, 0, 0, 0, UIntPtr.Zero); SetForegroundWindow(h); Thread.Sleep(150); }
  public static void Drag(int x0, int y0, int x1, int y1) {
    SetCursorPos(x0, y0); Thread.Sleep(80); mouse_event(2, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80);
    for (int i = 1; i <= 20; i++) { SetCursorPos(x0 + (x1 - x0) * i / 20, y0 + (y1 - y0) * i / 20); Thread.Sleep(15); }
    Thread.Sleep(150);
  }
  public static void Drop() { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
}
'@
[void][T]::SetProcessDpiAwarenessContext([IntPtr](-4))
$WIN = 0x5B; $SHIFT = 0x10; $CTRL = 0x11; $ALT = 0x12
$LT = [T]::VkKeyScan('<') -band 0xff; $DASH = [T]::VkKeyScan('-') -band 0xff
$fails = 0; $procs = @(); $wins = @{}

function Start-TestWindow($name, $x, $y) {
  $code = "Add-Type -A System.Windows.Forms;`$f=New-Object Windows.Forms.Form;`$f.Text='GPTest $name';`$f.StartPosition='Manual';`$f.Left=$x;`$f.Top=$y;`$f.Width=700;`$f.Height=500;`$f.TopMost=`$true;[Windows.Forms.Application]::Run(`$f)"
  $enc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
  $script:procs += Start-Process powershell "-NoProfile -EncodedCommand $enc" -NoNewWindow -PassThru
}
function Wait-TestWindow($name) {
  foreach ($i in 1..100) { Start-Sleep -m 100; $h = [T]::FindWindow([NullString]::Value, "GPTest $name"); if ([T]::IsWindowVisible($h)) { break } }
  if (![T]::IsWindowVisible($h)) { throw "test window $name did not open" }
  $script:wins[$name] = $h
}
function Focus($name) { [T]::Focus($wins[$name]); if ([T]::GetForegroundWindow() -ne $wins[$name]) { throw "could not focus $name" } }
function Press([int[]]$keys) {
  if ($wins.Values -notcontains [T]::GetForegroundWindow()) { throw 'focus left the test windows, stopping' }
  foreach ($k in $keys) { [T]::Key($k, $false) }
  [array]::Reverse($keys); foreach ($k in $keys) { [T]::Key($k, $true) }
  Start-Sleep -m 200
}
function Check($what, $ok, $info = '') { if ($ok) { "ok    $what" } else { $script:fails++; "FAIL  $what  $info" } }
function Frame($n) { $r = [T]::Frame($wins[$n]); , @($r.L, $r.T, $r.Rt, $r.B) }
# Waits for the window to arrive, then makes sure it stays (the app places twice).
function At($what, $name, $want) {
  $hits = 0
  foreach ($i in 1..30) {
    $g = Frame $name; $d = 0..3 | % { [math]::Abs($g[$_] - $want[$_]) } | measure -Max
    if ($d.Maximum -le 1) { $hits++ } else { $hits = 0 }
    if ($hits -eq 3) { break }
    Start-Sleep -m 100
  }
  Check $what ($hits -eq 3) "got $g, want $want"
}

try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  $env:GHOSTPANE_DATA = "$env:TEMP\gp-data-$PID"; $env:GHOSTPANE_CONFIG = [IO.Path]::GetTempFileName(); Set-Content $env:GHOSTPANE_CONFIG 'update_check=false'
  $gp = Start-Process $Exe '--background' -PassThru; Start-Sleep -m 800
  Start-TestWindow A 300 200; Start-TestWindow B 900 300; Start-TestWindow C 1200 500
  'A', 'B', 'C' | % { Wait-TestWindow $_ }; Start-Sleep -m 400
  $a = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
  $g = 8; $h = 4; $L = $a.Left + $h; $Tp = $a.Top + $h; $Rt = $a.Right - $h; $Bt = $a.Bottom - $h
  $mx = $L + [int](($Rt - $L) / 2); $my = $Tp + [int](($Bt - $Tp) / 2)
  $left = @(($L + $h), ($Tp + $h), ($mx - $h), ($Bt - $h))
  $rtop = @(($mx + $h), ($Tp + $h), ($Rt - $h), ($my - $h)); $rbot = @(($mx + $h), ($my + $h), ($Rt - $h), ($Bt - $h))
  $right = @($rtop[0], $rtop[1], $rtop[2], $rbot[3]); $full = @($left[0], $left[1], $right[2], $right[3])
  $before = Frame A

  Focus A; Press $WIN, $SHIFT, $LT;         At 'split docks A on the left' A $left
  Focus B; Press $WIN, $SHIFT, 0x0D;        At 'dock puts B in the empty pane' B $right
  if ($fails) { throw 'docking does not work, so the remaining checks would mean nothing' }
  Start-Sleep 2
  Press $WIN, $SHIFT, $DASH;                At 'horizontal split keeps B on top' B $rtop
  Focus C; Press $WIN, $SHIFT, 0x0D;        At 'dock puts C in the new pane' C $rbot
  Focus A; Press $WIN, $SHIFT, 0x27;        At 'move right: A lands on the right' A $rtop
                                            At 'move right: B took its place' B $left
  Press $WIN, $SHIFT, 0x25;                 At 'move left puts A back' A $left
  Press $WIN, $ALT, 0x27;                   Check 'focus right goes to B' ([T]::GetForegroundWindow() -eq $wins.B)
  Press $WIN, $ALT, 0x28;                   Check 'focus down goes to C' ([T]::GetForegroundWindow() -eq $wins.C)
  Press $WIN, $SHIFT, 0x5A;                 At 'zoom fills the screen' C $full
  Press $WIN, $SHIFT, 0x5A;                 At 'zoom again goes back' C $rbot
  Press $WIN, $CTRL, $SHIFT, 0x27;          $n = $left.Clone(); $n[2] += 40; At 'resize pushes the divider' A $n
  Press $WIN, $CTRL, $SHIFT, 0x25;          At 'resize back' A $left

  Focus A; $f = Frame A
  [T]::Drag($f[0] + 300, $f[1] + 14, $f[0] + 600, $f[1] + 300); [T]::Drop(); Start-Sleep -m 600
  At 'plain drag snaps back' A $left
  [T]::Drag($f[2] - 1, $f[1] + 300, $f[2] + 199, $f[1] + 300); [T]::Drop(); Start-Sleep -m 600
  $w = (Frame A)[2]; Check 'dragging a border moves the divider' ([math]::Abs($w - $left[2] - 200) -le 3 -and (Frame B)[0] - $w -eq $g) "A right $w, B left $((Frame B)[0])"
  $edge = $w; [T]::Drag($edge - 1, $f[1] + 300, $left[2] - 1, $f[1] + 300); [T]::Drop(); Start-Sleep -m 600
  $left = Frame A; $rtop = Frame B; $rbot = Frame C

  [T]::Key($CTRL, $false); [T]::Drag($f[0] + 300, $f[1] + 14, $rbot[0] + 400, $rbot[1] + 300)
  [T]::Drop(); Start-Sleep -m 60; [T]::Key($CTRL, $true); Start-Sleep -m 600
  At 'ctrl+drag moves A to the other pane' A $rbot
  At 'ctrl+drag swaps C back' C $left

  Focus A; Press $WIN, $SHIFT, 0x08;        At 'release restores the old position' A $before
  $f = Frame A; [T]::Key($CTRL, $false); [T]::Drag($f[0] + 300, $f[1] + 14, $left[0] + 300, $left[1] + 200)
  [T]::Drop(); Start-Sleep -m 60; [T]::Key($CTRL, $true); Start-Sleep -m 600
  Check 'the floating window was not already there' ($f[0] -ne $left[0])
  At 'ctrl+drag docks a floating window' A $left
  At 'the window that was there stays as a tab' C $left

  # Holding the keys that switch tabs shows them, wherever the mouse is in the pane.
  function Strip { $s = [T]::FindWindow('GhostpaneTabs', [NullString]::Value); if ([T]::IsWindowVisible($s)) { $s } }
  function Soon($test) { foreach ($i in 1..30) { if (& $test) { return $true }; Start-Sleep -m 50 }; $false }
  function Hold([int[]]$keys, $test) { foreach ($k in $keys) { [T]::Key($k, $false) }; Soon $test; foreach ($k in $keys) { [T]::Key($k, $true) } }
  $cx = ($left[0] + $left[2]) / 2; $cy = ($left[1] + $left[3]) / 2; [void][T]::SetCursorPos($cx, $cy)
  Check 'no tabs in the middle of a pane' (Soon { !(Strip) })
  [void][T]::SetCursorPos($left[0] + 200, $left[1] + 2); Start-Sleep -m 900
  Check 'and none with the mouse at the top edge' (!(Strip)); [void][T]::SetCursorPos($cx, $cy)
  $bottom = { $s = Strip; if ($s) { $r = [T]::Frame($s); [math]::Abs(($r.L + $r.Rt) / 2 - $cx) -le 1 -and $left[3] - $r.B -ge 20 -and $left[3] - $r.B -le 80 -and $r.T -gt $cy + 22 } }
  Check 'holding Win+Shift shows them at the bottom' (Hold $WIN, $SHIFT $bottom)
  Check 'letting go hides them' (Soon { !(Strip) })
  Check 'and does not open the Start menu' ([T]::GetForegroundWindow() -eq $wins.A)
  [void][T]::SetCursorPos($rtop[0] + 200, $rtop[1] + 200)
  Check 'a pane with one window shows none' (!(Hold $WIN, $SHIFT { Strip }))
  [void][T]::SetCursorPos($cx, $cy); $ctl = Join-Path (Split-Path $Exe) ghostctl.exe
  Set-Content $env:GHOSTPANE_CONFIG 'update_check=false', 'next-tab=ctrl+alt+n'; & $ctl reload
  Check 'other keys in the settings: those show them' (Hold $CTRL, $ALT $bottom)
  Check 'and Win+Shift no longer does' ((Soon { !(Strip) }) -and !(Hold $WIN, $SHIFT { Strip }))
  Set-Content $env:GHOSTPANE_CONFIG 'update_check=false'; & $ctl reload; Focus A
  Start-Sleep 2
  Focus B; Press $WIN, $SHIFT, 0x58;        $f = Frame B; Check 'close pane releases B' ($f[2] - $f[0] -lt 800) "B $f"

  Focus A; Press $WIN, $SHIFT, 0x48; Start-Sleep -m 300
  $help = [T]::FindWindow('GhostpaneHelp', [NullString]::Value)
  Check 'shortcut help opens with the focus' ($help -ne [IntPtr]::Zero -and [T]::GetForegroundWindow() -eq $help)
  if ($Shots) {
    $r = [T]::Frame($help); $i = New-Object Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T)
    [Drawing.Graphics]::FromImage($i).CopyFromScreen($r.L, $r.T, 0, 0, $i.Size); $i.Save("$Shots\help.png")
  }
  if ([T]::GetForegroundWindow() -eq $help) { [T]::Key(0x1B, $false); [T]::Key(0x1B, $true) }; Start-Sleep -m 300
  Check 'Esc closes it' (![T]::IsWindow($help))
  Check 'and the focus goes back' ([T]::GetForegroundWindow() -eq $wins.A)
  Press $WIN, $SHIFT, 0x48; Focus B; Start-Sleep -m 200
  Check 'clicking away closes it and keeps the new focus' ([T]::FindWindow('GhostpaneHelp', [NullString]::Value) -eq [IntPtr]::Zero -and [T]::GetForegroundWindow() -eq $wins.B)

  # Holding Win+Shift also shows buttons on every pane, which can be clicked in a row.
  # They are one window: split side by side, split top and bottom, remove.
  function List { @(& $ctl list) | % { $c = $_ -split "`t"; [pscustomobject]@{ Id = $c[0]; F = $c[1]; R = [int[]]($c[2] -split ','); W = $c[3] } } }
  function Buttons { @([T]::Visible('GhostpaneSplit') | % { $r = [T]::Frame($_); [pscustomobject]@{ X = ($r.L + $r.Rt) / 2; Y = ($r.T + $r.B) / 2; W = $r.Rt - $r.L } }) }
  function Centered { $b = @(Buttons); $p = @(List | sort Id -Unique); $b.Count -eq $p.Count -and !($p | ? { $q = $_.R; !($b | ? { [math]::Abs($_.X - ($q[0] + $q[2]) / 2) -le 1 -and [math]::Abs($_.Y - ($q[1] + $q[3]) / 2) -le 1 }) }) }
  function Empty { @(List | ? { $_.W -eq '-' }) }
  function Has($name) { @(List | ? { $_.W -eq ('0x{0:x}' -f [long]$wins[$name]) }).Count -eq 1 }
  function Split($name, [int]$side) { Click (List | ? { $_.W -eq ('0x{0:x}' -f [long]$wins[$name]) }).R $side }
  # Clicks the left (-1), middle (0) or right (1) button of the pane that is here.
  function Click($q, [int]$side) {
    $x = ($q[0] + $q[2]) / 2; $y = ($q[1] + $q[3]) / 2
    $b = Buttons | sort { [math]::Abs($_.X - $x) + [math]::Abs($_.Y - $y) } | select -First 1
    [void][T]::SetCursorPos($b.X + $side * $b.W / 3, $b.Y); Start-Sleep -m 80; [T]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -m 30; [T]::Drop()
  }
  $q = @(List | sort Id -Unique); $n = $q.Count; $w = (Frame A)[2] - (Frame A)[0]
  Focus A; Check 'no split buttons without the keys' (!(Buttons))
  [T]::Key($WIN, $false); [T]::Key($SHIFT, $false)
  Check 'holding Win+Shift shows split buttons on every pane' ($n -eq 2 -and (Soon { Centered })) "$n panes, $(@(Buttons).Count) buttons"
  Split A -1; Check 'clicking the first splits side by side' (Soon { @(List | sort Id -Unique).Count -eq $n + 1 -and [math]::Abs((Frame A)[2] - (Frame A)[0] - ($w - $g) / 2) -le 1 }) "A $(Frame A)"
  Check 'the new pane has buttons too' (Soon { Centered }) "$(@(Buttons).Count) buttons"
  $tall = (Frame A)[3] - (Frame A)[1]
  Split A 0; Check 'clicking the second splits top and bottom, keys still held' (Soon { @(List | sort Id -Unique).Count -eq $n + 2 -and [math]::Abs((Frame A)[3] - (Frame A)[1] - ($tall - $g) / 2) -le 1 }) "A $(Frame A)"
  [T]::Key($SHIFT, $true); [T]::Key($WIN, $true)
  Check 'letting go hides them' (Soon { !(Buttons) }); Check 'the focus stayed where it was' ([T]::GetForegroundWindow() -eq $wins.A)
  [T]::Key($WIN, $false); [T]::Key($SHIFT, $false); $shown = Soon { Buttons }
  [T]::Key(0x51, $false); [T]::Key(0x51, $true); Check 'any other key hides them' ($shown -and (Soon { !(Buttons) }))
  Start-Sleep -m 600; Check 'until the keys are pressed again' (!(Buttons))
  [T]::Key($SHIFT, $true); [T]::Key($WIN, $true)

  # Win+Shift+Q selects the empty panes in turn, for Win+Shift+X to remove.
  function Selected { (List | ? { $_.F -match '\*' } | select -First 1) }
  Focus A; $empty = @(Empty).Count; $picked = @(1..($empty + 1) | % { Press $WIN, $SHIFT, 0x51; Selected })
  Check 'Win+Shift+Q selects one empty pane after the other' ($empty -gt 1 -and !($picked | ? { $_.W -ne '-' }) -and @($picked.Id | sort -Unique).Count -eq $empty -and $picked[0].Id -eq $picked[-1].Id) "$($picked | % { $_.Id + ' ' + $_.W })"
  Check 'the focus stays in the window' ([T]::GetForegroundWindow() -eq $wins.A)
  [T]::Key($WIN, $false); [T]::Key($SHIFT, $false); Start-Sleep 5; [T]::Key(0x58, $false); [T]::Key(0x58, $true)
  Check 'Win+Shift+X removes it, however long the keys are held' ((Soon { (List).Id -notcontains $picked[-1].Id }) -and @(Empty).Count -eq $empty - 1 -and (Has A)) "$((List | % { $_.Id + ' ' + $_.W }) -join ', ')"
  [T]::Key($SHIFT, $true); [T]::Key($WIN, $true); Start-Sleep -m 200

  [T]::Key($WIN, $false); [T]::Key($SHIFT, $false); [void](Soon { Centered })
  foreach ($e in 2..$empty) { $left = @(Empty); Click $left[0].R 1; [void](Soon { @(Empty).Count -lt $left.Count }); [void](Soon { Centered }) }
  Check 'clicking the cross removes empty panes, one after the other' ((Soon { !(Empty) }) -and (Has A)) "$((List | % { $_.Id + ' ' + $_.W }) -join ', ')"
  Check 'the buttons follow' (Soon { Centered })
  Split A 1; Check 'and a pane with a window, which floats again' (Soon { !(Has A) }); Check 'the window is still there' ([T]::IsWindowVisible($wins.A))
  [T]::Key($SHIFT, $true); [T]::Key($WIN, $true); Start-Sleep -m 200

  Set-Content $env:GHOSTPANE_CONFIG 'update_check=false', 'split-vertical=ctrl+alt+n'; & $ctl reload; Focus A
  Check 'other keys in the settings: those show them' (Hold $CTRL, $ALT { Buttons })
  Check 'and Win+Shift no longer does' ((Soon { !(Buttons) }) -and !(Hold $WIN, $SHIFT { Buttons }))
  Focus A

  $pos = Frame A
  [void][T]::PostMessage([T]::FindWindow('Ghostpane', [NullString]::Value), 0x10, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -m 700
  Check 'exit ends the process' $gp.HasExited
  At 'exit leaves windows where they are' A $pos
  Check 'all programs still run' (!($wins.Values | ? { ![T]::IsWindow($_) }))
} finally {
  foreach ($k in $WIN, $SHIFT, $CTRL, $ALT) { [T]::Key($k, $true) }
  [T]::Drop()
  if ($gp -and !$gp.HasExited) { $gp.Kill() }
  if ($env:GHOSTPANE_CONFIG) { Remove-Item $env:GHOSTPANE_CONFIG; Remove-Item $env:GHOSTPANE_DATA -Recurse -EA SilentlyContinue }
  $procs | ? { !$_.HasExited } | % { $_.Kill() }
}
"$fails failed"; exit $fails
