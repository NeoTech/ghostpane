# Switches between tabs, panes and desktops as fast as it can, at random, and checks that
# Ghostpane survives. Uses desktops and windows of its own; hands off while it runs.
#   powershell -ExecutionPolicy Bypass -File tests\stress.ps1 [-Seed 7] [-Seconds 60]
param([string]$Bin = "$PSScriptRoot\..\target\release", [int]$Seed = (Get-Random -Maximum 100000), [int]$Seconds = 60)
. "$PSScriptRoot\desktop-helpers.ps1"
$prefix = 'GPStress'; $names = '1', '2', '3', '4', '5'; $rnd = New-Object Random $Seed; $log = @(); $count = 0
function Pick($list) { $list[$rnd.Next($list.Count)] }
$commands = 'next-tab', 'previous-tab', 'next-tab', 'move-left', 'move-right', 'move-up', 'move-down', 'focus-left', 'focus-right', 'focus-up', 'focus-down', 'zoom', 'split-vertical', 'split-horizontal', 'close-pane', 'release', 'dock', 'resize-left', 'resize-right', 'resize-up', 'resize-down', 'show-panes', 'shortcuts', 'arranger'
$keys = @(0x5B, 0x10, 0x22), @(0x5B, 0x10, 0x21), @(0x5B, 0x10, 0x25), @(0x5B, 0x10, 0x27), @(0x5B, 0x10, 0x26), @(0x5B, 0x10, 0x28), @(0x5B, 0x12, 0x25), @(0x5B, 0x12, 0x27), @(0x5B, 0x12, 0x26), @(0x5B, 0x12, 0x28), @(0x5B, 0x11, 0x25), @(0x5B, 0x11, 0x27), @(0x5B, 0x10, 0x5A)

"seed $Seed"
try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  $start = @(All); Use-Settings; Open S 300; Opened S; Focus S; Add-Desktop; Add-Desktop
  $x = 100; foreach ($n in $names) { Open $n $x; $x += 150 }; foreach ($n in $names) { Opened $n }
  $gp = Start-Process "$Bin\ghostpane.exe" '--background' -PassThru; [void]$gp.Handle; Start-Sleep -m 800
  Ctl arrange --pattern 2x2 --window $prefix
  $time = [Diagnostics.Stopwatch]::StartNew(); $ErrorActionPreference = 'Continue'
  while ($time.Elapsed.TotalSeconds -lt $Seconds -and !$gp.HasExited) {
    $count++; $k = $rnd.Next(100); $c = $null
    if ($k -lt 40 -and (Mine)) { $c = Pick $keys; Keys ([int[]]$c.Clone()) }
    elseif ($k -lt 44) { $c = 'arrange', '--pattern', (Pick @('1x1', '2x2', '3x1', '6x4', 'main-left', 'center')) }
    elseif ($k -lt 46) { $c = 'collect', '--pattern', (Pick @('1x1', '2x1', '2x2')) }
    elseif ($k -lt 47 -and @(All).Count -lt 8) { $c = 'spread', '--pattern', '2x1' }
    elseif ($k -lt 50 -and (Mine)) {
      # Holds the keys and clicks some split buttons.
      $c = 'mouse', 'split'; [D]::Key(0x5B, $false); [D]::Key(0x10, $false); Start-Sleep -m 420
      foreach ($i in 0..$rnd.Next(3)) {
        $b = [D]::Visible('GhostpaneSplit'); if (!$b.Count) { break }
        $r = [int[]]([D]::Frame((Pick $b)) -split ','); [void][D]::SetCursorPos($r[0] + $rnd.Next([math]::Max(1, $r[2] - $r[0])), $r[1] + 20)
        if ($b -contains [D]::At($r[0] + 20, $r[1] + 20)) { [D]::Mouse($true); [D]::Mouse($false) }
      }
      [D]::Key(0x10, $true); [D]::Key(0x5B, $true)
    }
    elseif ($k -lt 60) {
      # Holds the keys over some pane, and sometimes clicks the tabs there.
      $r = (Pick @(& "$Bin\ghostctl.exe" list 2>$null)) -split "`t"; if ($r.Count -lt 3) { continue }
      $r = [int[]]($r[2] -split ','); $c = 'mouse', $r[0], $r[1]
      [void][D]::SetCursorPos($r[0] + $rnd.Next(300), $r[1] + 2); [D]::Key(0x5B, $false); [D]::Key(0x10, $false); Start-Sleep -m (Pick @(0, 100, 450))
      $s = [D]::FindWindow('GhostpaneTabs', [NullString]::Value)
      if ([D]::IsWindowVisible($s)) {
        $t = [int[]]([D]::Frame($s) -split ','); $x = $t[0] + $rnd.Next([math]::Max(1, $t[2] - $t[0])); $y = $t[1] + 20
        if ([D]::At($x, $y) -eq $s) { [void][D]::SetCursorPos($x, $y); [D]::Mouse($true); [D]::Mouse($false) }
      }
      [D]::Key(0x10, $true); [D]::Key(0x5B, $true)
    }
    else { $c = (Pick $commands), '--window', "$prefix $(Pick $names)" }
    $log += $c -join ' '
    if ($c[0] -is [string] -and $c[0] -ne 'mouse') { if ($c -notcontains '--window') { $c += '--window', $prefix }; & "$Bin\ghostctl.exe" @c *> $null }
  }
  $ErrorActionPreference = 'Stop'
  Check "survives $count random steps in $Seconds seconds" (!$gp.HasExited) "$(if ($gp.HasExited) { 'exit code 0x{0:X8}' -f $gp.ExitCode })"
  if ($gp.HasExited) { 'last steps:'; $log | select -Last 15; Get-Content "$env:GHOSTPANE_DATA\crash.log" } else {
    Check 'and still answers' (Until { & "$Bin\ghostctl.exe" list *> $null; !$LASTEXITCODE })
    [D]::Key(0x1B, $false); [D]::Key(0x1B, $true); Ctl quit
  }
} finally {
  foreach ($k in 0x5B, 0x10, 0x11, 0x12) { [D]::Key($k, $true) }
  $made = @(All | ? { $_ -ne $home0 -and $start -notcontains $_ })
  Close-Everything
}
"$fails failed"; exit $fails
