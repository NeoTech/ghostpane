# Checks tabs and the arranger popup, on desktops of its own with its own blank windows.
#   powershell -ExecutionPolicy Bypass -File tests\arrange.ps1
# With -Shots <folder> it also takes the pictures for the README. Hands off mouse and
# keyboard while it runs.
param([string]$Bin = "$PSScriptRoot\..\target\release", [string]$Shots = "")
. "$PSScriptRoot\desktop-helpers.ps1"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$names = '1', '2', '3', '4', '5'

function Rect($h) { , [int[]]([D]::Frame($h) -split ',') }
function Shot($name, [int[]]$r) {
  if (!$Shots) { return }
  $i = New-Object Drawing.Bitmap ($r[2] - $r[0]), ($r[3] - $r[1])
  $g = [Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($r[0], $r[1], 0, 0, $i.Size); $i.Save("$Shots\$name.png")
}
function Popup($class) { $w = [D]::FindWindow($class, [NullString]::Value); if ($w -ne [IntPtr]::Zero -and [D]::IsWindowVisible($w)) { $w } }
# Panes by ID, each with its windows; the front one is first.
function Stacks { @(Ctl list) | % { $c = $_ -split "`t"; [pscustomobject]@{ Id = $c[0]; Behind = $c[1] -match '\+'; Rect = $c[2]; Window = $c[3] } } | sort Behind | group Id }
# Waits until there are this many windows in this many panes, all in place.
function Holds($what, $windows, $panes) {
  $ok = Until { $script:s = @(Stacks); $w = @($s.Group | ? Window -ne '-'); $s.Count -eq $panes -and $w.Count -eq $windows -and !($w | ? { [D]::Frame([IntPtr][Convert]::ToInt64($_.Window, 16)) -ne $_.Rect }) } 6
  Check $what $ok "$(@($s.Group | ? Window -ne '-').Count) windows in $($s.Count) panes, on desktop $([array]::IndexOf(@(All), (Now)) + 1) of $(@(All).Count)"
}
# Presses the mouse at one spot of the arranger and releases it at another (at 96 DPI).
function Drag($w, $x0, $y0, $x1, $y1) {
  $r = Rect $w; $k = ($r[2] - $r[0]) / 600
  [void][D]::SetCursorPos($r[0] + $x0 * $k, $r[1] + $y0 * $k); Start-Sleep -m 80; [D]::Mouse($true)
  [void][D]::SetCursorPos($r[0] + $x1 * $k, $r[1] + $y1 * $k); Start-Sleep -m 80; [D]::Mouse($false)
}
function Arranger {
  Focus '1'; Press $WIN, $SHIFT, 0x47
  if (!(Until { Popup GhostpaneArranger })) { throw 'the arranger did not open' }
  Popup GhostpaneArranger
}
# The buttons take every window, so there must be none but ours.
function OnlyOurs { if (@(Ctl windows | ? { $_ -notmatch $prefix }).Count) { throw 'other windows are on this desktop, stopping' } }

try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  Use-Settings; Open S 300; Opened S; Focus S; Add-Desktop; $prefix = 'Blank window'; $base = $made[0]; $count = @(All).Count
  # A plain backdrop, so that no picture shows the desktop behind.
  $code = "Add-Type -A System.Windows.Forms,System.Drawing;`$f=New-Object Windows.Forms.Form;`$f.FormBorderStyle='None';`$f.ShowInTaskbar=`$false;`$f.StartPosition='Manual';`$f.Bounds=[Windows.Forms.Screen]::PrimaryScreen.WorkingArea;`$f.BackColor='SlateGray';`$f.Text='GPBackdrop';[Windows.Forms.Application]::Run(`$f)"
  $procs += Start-Process powershell "-NoProfile -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))" -NoNewWindow -PassThru
  if (!(Until { [D]::IsWindowVisible([D]::FindWindow([NullString]::Value, 'GPBackdrop')) } 10)) { throw 'no backdrop' }
  $x = 200; foreach ($n in $names) { Open $n $x; $x += 350 }; foreach ($n in $names) { Opened $n }
  $gp = Start-Process "$Bin\ghostpane.exe" '--background' -PassThru; Start-Sleep -m 800
  OnlyOurs

  Ctl arrange --pattern 2x2 --window $prefix; Holds 'arrange: five windows in four panes' 5 4
  $stack = $s | ? Count -eq 2; Check 'one pane has two tabs' (@($stack).Count -eq 1)
  function Front { ((Stacks) | ? Name -eq $stack.Name).Group[0].Window }
  $r = [int[]]($stack.Group[0].Rect -split ','); $cx = ($r[0] + $r[2]) / 2; $cy = ($r[1] + $r[3]) / 2
  function OnTop { '0x{0:x}' -f [long][D]::At($cx, $cy) }
  $first = Front; Check 'the front tab is on top' ((OnTop) -eq $first)
  Ctl next-tab --window $first; Check 'next-tab shows the other window' (Until { (Front) -ne $first -and (OnTop) -eq (Front) })

  # Holding the keys brings up the strip, the mouse alone does not.
  [void][D]::SetCursorPos($cx, $cy); [void](Until { !(Popup GhostpaneTabs) }); Check 'no strip in the middle of a pane' (!(Popup GhostpaneTabs))
  [void][D]::SetCursorPos($r[0] + 60, $r[1] + 2); Start-Sleep -m 900; Check 'nor at its top edge' (!(Popup GhostpaneTabs))
  [D]::Key($WIN, $false); [D]::Key($SHIFT, $false); Check 'the strip shows with the keys held' (Until { Popup GhostpaneTabs })
  $t = Rect (Popup GhostpaneTabs); [void][D]::SetCursorPos($t[0] + 60, $t[1] + 20); Start-Sleep -m 600
  Shot tabs @(($r[0] - 8), ($r[1] - 8), ($r[2] + 8), ($r[3] + 8))
  $was = Front; $other = $stack.Group.Window | ? { $_ -ne $was }
  $index = [array]::IndexOf(@(Ctl list | ? { $_ -match "^$($stack.Name)\s" } | % { ($_ -split "`t")[3] }), $other)
  [void][D]::SetCursorPos($t[0] + ($t[2] - $t[0]) / 2 * ($index + 0.5), $t[1] + 20); [D]::Mouse($true); [D]::Mouse($false); [D]::Key($SHIFT, $true); [D]::Key($WIN, $true)
  Check 'clicking a tab shows that window' (Until { (Front) -eq $other -and (OnTop) -eq $other })
  [void][D]::SetCursorPos($cx, $cy); Check 'the strip goes away' (Until { !(Popup GhostpaneTabs) })
  $a = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea; Shot panes @($a.Left, $a.Top, $a.Right, $a.Bottom)

  # The split buttons, on a layout that shows off both kinds.
  Focus '1'; Ctl arrange --pattern main-left --window $prefix; Start-Sleep -m 900
  [void][D]::SetCursorPos($a.Left + ($a.Right - $a.Left) / 3 - 50, ($a.Top + $a.Bottom) / 2)
  [D]::Key($WIN, $false); [D]::Key($SHIFT, $false); Check 'split buttons on all three panes' (Until { [D]::Visible('GhostpaneSplit').Count -eq 3 })
  [void][D]::SetCursorPos($a.Left + ($a.Right - $a.Left) / 3 - 52, ($a.Top + $a.Bottom) / 2); Start-Sleep -m 900
  Shot split @($a.Left, $a.Top, $a.Right, $a.Bottom); [D]::Key($SHIFT, $true); [D]::Key($WIN, $true)
  Ctl arrange --pattern 2x2 --window $prefix; Holds 'and back to four panes' 5 4

  # The popup.
  $w = Arranger; Drag $w 40 90 145 90; Drag $w 460 100 520 100; Drag $w 40 90 145 145; Start-Sleep -m 100
  Shot arranger (Rect $w); [D]::Key(0x1B, $false); [D]::Key(0x1B, $true)
  Check 'Esc closes the arranger' (Until { !(Popup GhostpaneArranger) }); Holds 'and changes nothing' 5 4
  $w = Arranger; Drag $w 40 90 145 90; OnlyOurs; Drag $w 100 328 110 328; Holds 'dragging three columns, then This desktop' 5 3
  $w = Arranger; Drag $w 400 100 410 105; OnlyOurs; Drag $w 300 328 310 328
  Check 'Spread out adds a desktop' (Until { @(All).Count -eq $count + 1 } 8); $made = @(All)[($count - 1)..99]
  Check 'and comes back' (Until { (Now) -eq $base } 8); Start-Sleep -m 900; Holds 'one window per pane here' 3 3
  Focus '1'; if (![D]::Here($h['1'])) { throw 'lost a window' }
  Keys $WIN, $CTRL, $RIGHT; [void](Until { (Now) -eq $made[1] }); Start-Sleep -m 900; Holds 'and the rest there, same pattern' 2 3

  Ctl collect --pattern center --window $prefix; Holds 'collect brings all five to this desktop' 5 3
  Ctl spread --pattern 2x1 --window $prefix
  Check 'spreading over two more desktops' (Until { @(All).Count -eq $count + 3 } 10); $made = @(All)[($count - 1)..99]
  [void](Until { (Now) -eq $made[1] } 8); Start-Sleep -m 900; Holds 'two stay' 2 2
  Keys $WIN, $CTRL, $RIGHT; [void](Until { (Now) -eq $made[2] }); Start-Sleep -m 900; Holds 'two on the next' 2 2
  Keys $WIN, $CTRL, $RIGHT; [void](Until { (Now) -eq $made[3] }); Start-Sleep -m 900; Holds 'one on the last' 1 2
  Ctl collect --pattern 1x1 --window $prefix; Holds 'collect into a single pane' 5 1
  $at = Now; Start-Sleep 5; Holds 'and it stays that way' 5 1; Check 'on the same desktop' ((Now) -eq $at)

  Focus '1'; Press $WIN, $SHIFT, 0x48; if (Until { Popup GhostpaneHelp }) { Start-Sleep -m 200; Shot shortcuts (Rect (Popup GhostpaneHelp)); [D]::Key(0x1B, $false); [D]::Key(0x1B, $true) }
  Start-Sleep -m 300; Ctl reset; Holds 'reset lets go of everything' 0 1
  Ctl quit
} finally {
  [D]::Mouse($false)
  Close-Everything
}
"$fails failed, $(@(All).Count) desktops, back where we started: $((Now) -eq $home0)"; exit $fails
