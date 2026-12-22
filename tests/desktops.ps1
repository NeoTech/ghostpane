# Checks panes on separate virtual desktops, and moving windows between them.
#   powershell -ExecutionPolicy Bypass -File tests\desktops.ps1
# It adds two desktops at the end, works only there with its own windows, removes them
# and returns to the one you were on. Hands off mouse and keyboard while it runs.
param([string]$Bin = "$PSScriptRoot\..\target\release")
. "$PSScriptRoot\desktop-helpers.ps1"

try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  Use-Settings; Open S 300; Opened S; Focus S; Add-Desktop; Add-Desktop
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
  Focus A; Ctl dock --window 'GPDesk A'; Expect 'A joins C as a tab' 'C A'; Focus A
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
  Close-Everything
}
"$fails failed, $(@(All).Count) desktops, back where we started: $((Now) -eq $home0)"; exit $fails
