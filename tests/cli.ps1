# Checks pane behaviour through ghostctl. No faked keys or mouse, so you can keep
# working while it runs. Quit a running Ghostpane first.
#   powershell -ExecutionPolicy Bypass -File tests\cli.ps1
param([string]$Bin = "$PSScriptRoot\..\target\release")
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  public struct R { public int L, T, Rt, B; }
  [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("dwmapi")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  public static string Frame(long h) { R r; DwmGetWindowAttribute((IntPtr)h, 9, out r, 16); return r.L + "," + r.T + "," + r.Rt + "," + r.B; }
}
'@
[void][W]::SetProcessDpiAwarenessContext([IntPtr](-4))
# Its own settings file, and your startup entry is put back at the end.
$env:GHOSTPANE_DATA = "$env:TEMP\gp-data-$PID"; $conf = [IO.Path]::GetTempFileName(); $env:GHOSTPANE_CONFIG = $conf
function Settings($line) { Set-Content $conf 'update_check=false', $line }; Settings ''
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Startup { (Get-ItemProperty $run -EA SilentlyContinue).Ghostpane }
$startup = Startup
$fails = 0; $procs = @(); $h = @{}

function Ctl { $script:out = & "$Bin\ghostctl.exe" @args; if ($LASTEXITCODE) { throw "ghostctl $args failed" } }
function Refused { $ErrorActionPreference = 'Continue'; & "$Bin\ghostctl.exe" @args 2>$null; $LASTEXITCODE -eq 1 }
function Check($what, $ok, $info = '') { if ($ok) { "ok    $what" } else { $script:fails++; "FAIL  $what  $info" } }
function Panes { @(& "$Bin\ghostctl.exe" list | % { $c = $_ -split "`t"; [pscustomobject]@{ Id = $c[0]; Flags = $c[1]; Rect = $c[2]; Window = $c[3] } }) }
function PaneOf($n) { Panes | ? Window -eq $h[$n] }
# The pane list says who is where; then the real windows must agree, and stay.
function Expect($what, $names) {
  $p = Panes; $got = ($p | % { $w = $_.Window; $k = $h.Keys | ? { $h[$_] -eq $w }; if ($k) { $k } else { '-' } }) -join ' '
  if ($got -ne $names) { return Check $what $false "panes hold '$got', want '$names'" }
  $hits = 0; $bad = ''
  foreach ($i in 1..30) {
    $bad = $p | ? { $_.Window -ne '-' } | ? { [W]::Frame([Convert]::ToInt64($_.Window, 16)) -ne $_.Rect }
    if ($bad) { $hits = 0 } else { $hits++ }
    if ($hits -eq 3) { break }; Start-Sleep -m 80
  }
  Check $what ($hits -eq 3) "windows not in place: $($bad | Out-String)"
}

try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  Check 'ghostctl reports when the app is not running' (Refused list)
  $x = 200
  foreach ($n in 'A', 'B', 'C') {
    $code = "Add-Type -A System.Windows.Forms;`$f=New-Object Windows.Forms.Form;`$f.Text='GPCli $n';`$f.StartPosition='Manual';`$f.Left=$x;`$f.Top=$x;`$f.Width=700;`$f.Height=500;[Windows.Forms.Application]::Run(`$f)"
    $procs += Start-Process powershell "-NoProfile -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))" -NoNewWindow -PassThru
    $x += 250
  }
  $gp = Start-Process "$Bin\ghostpane.exe" '--background' -PassThru
  foreach ($i in 1..100) {
    Start-Sleep -m 100
    $list = @(cmd /c "`"$Bin\ghostctl.exe`" windows 2>nul") -match 'GPCli'
    if ($list.Count -eq 3) { break }
  }
  if ($list.Count -ne 3) { throw 'test windows did not open' }
  foreach ($l in $list) { $c = $l -split "`t"; $h[$c[1].Substring(6)] = $c[0] }
  Start-Sleep -m 500
  $before = @{}; foreach ($n in 'A', 'B', 'C') { $before[$n] = [W]::Frame([Convert]::ToInt64($h[$n], 16)) }
  function Now($n) { [W]::Frame([Convert]::ToInt64($h[$n], 16)) }
  function Floats($what, $n) { foreach ($i in 1..30) { if ((Now $n) -eq $before[$n]) { break }; Start-Sleep -m 80 }; Check $what ((Now $n) -eq $before[$n]) "at $(Now $n), was $($before[$n])" }

  Ctl split-vertical --window $h.A;                 Expect 'split docks the window beside an empty pane' 'A -'
  Ctl dock --window 'gpcli b';                      Expect 'dock by title fills the empty pane' 'A B'
  Ctl split-horizontal --window $h.B;               Expect 'split keeps the window in the first half' 'A B -'
  Ctl move-down --window $h.B;                      Expect 'move into an empty pane' 'A - B'
  Ctl move-up --window $h.B;                        Expect 'and back' 'A B -'
  Ctl dock --window $h.C;                           Expect 'dock finds the empty pane' 'A B C'
  Ctl move-left --window $h.C;                      Expect 'move swaps two windows' 'C B A'
  Ctl move-right --window $h.C;                     $s = (Panes | % Window) -join ' '; Check 'move right leaves the left pane' ((Panes)[0].Window -ne $h.C) $s
  Ctl dock --window $h.A --pane (Panes)[0].Id;      Ctl dock --window $h.B --pane (Panes)[1].Id; Expect 'dock --pane rearranges' 'A B C'
  $r = (PaneOf A).Rect; Ctl resize-right --window $h.A; Expect 'resize keeps windows in their panes' 'A B C'
  Check 'resize widened the pane' ([int]((PaneOf A).Rect -split ',')[2] - [int]($r -split ',')[2] -eq 40)
  Ctl resize-left --window $h.A;                    Check 'resize back' ((PaneOf A).Rect -eq $r)
  $small = (PaneOf C).Rect; Ctl zoom --window $h.C; Check 'zoom flags the pane' ((PaneOf C).Flags -match 'Z')
  Expect 'zoom resizes the window' 'A B C';         Check 'zoomed is bigger' ((PaneOf C).Rect -ne $small)
  Ctl zoom --window $h.C;                           Expect 'unzoom' 'A B C'
  Ctl release --window $h.B;                        Expect 'release leaves the pane empty' 'A - C'; Floats 'release restores the old position' B
  Ctl dock --window $h.B --pane (PaneOf C).Id;      Expect 'docking into a full pane adds a tab' 'A - C B'
  $front = { (Panes | ? { $_.Id -eq (PaneOf C).Id -and $_.Flags -notmatch '\+' }).Window }
  Check 'the new tab is in front' ((& $front) -eq $h.B)
  Ctl close-pane --window $h.B;                     Expect 'close-pane gives the space to its neighbour' 'A -'; Floats 'its windows float again' B; Floats 'both of them' C
  Ctl dock --window $h.B
  [void][W]::PostMessage([IntPtr][Convert]::ToInt64($h.B, 16), 0x10, [IntPtr]::Zero, [IntPtr]::Zero); Start-Sleep -m 500
  Expect 'closing a program empties its pane' 'A -'
  Check 'errors: unknown command' (Refused wat);    Check 'errors: unknown window' (Refused dock --window nosuchwindow123)
  Check 'errors: unknown pane' (Refused dock --window $h.A --pane 9999); Check 'errors: missing value' (Refused dock --pane)
  Check 'errors: arranging needs a pattern' (Refused arrange); Check 'errors: unknown pattern' (Refused arrange --pattern 9x9 --window GPCli)
  Ctl help; Check 'help lists the commands' (($out -join "`n") -match 'split-vertical')
  Ctl reload; Expect 'reload keeps the panes' 'A -'
  Settings 'start_with_windows=true'; Ctl reload
  Check 'start_with_windows=true adds the startup entry' ((Startup) -like "*ghostpane.exe`" --background") (Startup)
  Settings 'gap = 8'; Ctl reload;          Check 'no setting leaves the entry alone' ([bool](Startup))
  Settings 'start_with_windows=false'; Ctl reload; Check 'start_with_windows=false removes it' (!(Startup)) (Startup)
  Ctl reload;                                       Check 'removing it twice is fine' (!(Startup))
  Settings 'start_with_windows=maybe';     Check 'errors: bad setting' (Refused reload); Settings ''
  Ctl reset; Expect 'reset goes back to one empty pane' '-'; Floats 'reset restores windows' A
  Ctl split-vertical --window $h.A; Expect 'ready to quit' 'A -'
  $at = Now A; Ctl quit; [void]$gp.WaitForExit(3000)
  Check 'quit ends the app' $gp.HasExited;          Start-Sleep -m 300; Check 'quit leaves windows in place' ((Now A) -eq $at)
} finally {
  if ($gp -and !$gp.HasExited) { $gp.Kill() }
  Remove-Item $conf
  if ($startup) { Set-ItemProperty $run Ghostpane $startup } elseif (Startup) { Remove-ItemProperty $run Ghostpane }
  $procs | ? { !$_.HasExited } | % { $_.Kill() }
}
"$fails failed"; exit $fails
