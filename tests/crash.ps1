# Checks the crash log with crashes on purpose, and that the panes come back after one.
#   powershell -ExecutionPolicy Bypass -File tests\crash.ps1
# With -LogOnly it opens no windows, and a running Ghostpane can stay.
param([string]$Bin = "$PSScriptRoot\..\target\release", [switch]$LogOnly)
$ErrorActionPreference = 'Stop'
$env:GHOSTPANE_DATA = $data = "$env:TEMP\gp-crash-$PID"; $log = "$data\crash.log"; $layout = "$data\layout.json"
$env:GHOSTPANE_CONFIG = $conf = [IO.Path]::GetTempFileName(); Set-Content $conf 'update_check=false'
$fails = 0; $procs = @(); $gp = $null
function Check($what, $ok, $info = '') { if ($ok) { "ok    $what" } else { $script:fails++; "FAIL  $what  $info" } }
function Until($test, $seconds = 5) { foreach ($i in 1..($seconds * 10)) { if (& $test) { return $true }; Start-Sleep -m 100 }; $false }
function Ctl { & "$Bin\ghostctl.exe" @args; if ($LASTEXITCODE) { throw "ghostctl $args failed" } }
function Start-Ghostpane { $script:gp = Start-Process "$Bin\ghostpane.exe" '--background' -PassThru; if (!(Until { $ErrorActionPreference = 'Continue'; & "$Bin\ghostctl.exe" list 2>$null | Out-Null; !$LASTEXITCODE })) { throw 'Ghostpane did not start' }; Start-Sleep -m 500 }
function Open($n, $x) {
  $code = "Add-Type -A System.Windows.Forms;`$f=New-Object Windows.Forms.Form;`$f.Text='GPCrash $n';`$f.StartPosition='Manual';`$f.Left=$x;`$f.Top=150;`$f.Width=500;`$f.Height=400;[Windows.Forms.Application]::Run(`$f)"
  $p = Start-Process powershell "-NoProfile -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code)))" -NoNewWindow -PassThru; $script:procs += $p
}

try {
  foreach ($c in @('panic', 'src.crash\.rs:\d+.*\s+on purpose'), @('pointer', 'error 0xc0000005 at ghostpane\.exe\+0x'), @('window', 'error 0xc0000005 at ghostpane\.exe\+0x'),
                 @('stack', 'error 0xc00000fd at ghostpane\.exe\+0x'), @('thread', 'error 0xc0000005 at ghostpane\.exe\+0x')) {
    Remove-Item $log -EA SilentlyContinue
    $p = Start-Process "$Bin\ghostpane.exe" "--crash-test $($c[0])" -PassThru; [void]$p.Handle
    if (!$p.WaitForExit(20000)) { $p.Kill(); Check "$($c[0]): the crash ends the process" $false; continue }
    $t = (Get-Content $log -Raw) -replace '\r'
    Check "a crash of kind '$($c[0])' is logged" ($p.ExitCode -and $t -match 'started \d' -and $t -match "CRASHED \d[^\n]*\n[^\0]*$($c[1])" -and $t -match 'code:\n(\s+\S+\n){3}' -and $t -match 'crash test 0x1' -and ([regex]::Matches($t, 'CRASHED').Count -eq 1)) "exit $($p.ExitCode): $t"
  }
  Set-Content $log ("old line`n" * 20000); $p = Start-Process "$Bin\ghostpane.exe" '--crash-test none' -PassThru -Wait
  Check 'the log does not keep growing' ((Get-Item $log).Length -lt 40000 -and (Get-Content $log)[-1] -match 'started')

  if (!$LogOnly) {
    if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
    1..4 | % { Open $_ (100 * $_) }
    if (!(Until { @(Get-Process -Id $procs.Id | ? MainWindowTitle -match GPCrash).Count -eq 4 } 60)) { throw 'the test windows did not open' }
    Start-Ghostpane
    Ctl arrange --pattern main-left --window GPCrash; Ctl resize-right --window 'GPCrash 1'; Ctl resize-down --window 'GPCrash 1'; Ctl next-tab --window 'GPCrash 1'
    Start-Sleep -m 1800; $was = (Ctl list) -join "`n"
    Check 'the panes are saved' (Test-Path $layout)
    Check 'without window titles' (!(Select-String GPCrash $layout, $log))
    $gp.Kill(); $gp.WaitForExit(); Start-Ghostpane; $now = (Ctl list) -join "`n"
    Check 'after a crash everything is back' ($now -eq $was -and $was -match 'GPCrash 4') "was:`n$was`nnow:`n$now"
    Start-Sleep -m 1500
    # A pane with one window. Which one has two depends on the order they opened in.
    $line = ($was -split "`n" | group { ($_ -split "`t")[0] } | ? Count -eq 1 | select -First 1).Group[0]
    $pane = ($line -split "`t")[0]; $n = [regex]::Match($line, 'GPCrash (\d)').Groups[1].Value
    $gp.Kill(); $gp.WaitForExit(); $q = $procs[[int]$n - 1]; $q.Kill(); $q.WaitForExit(); Start-Ghostpane; $now = @(Ctl list)
    Check 'a window that is gone leaves its pane empty' (@($now -match "^$pane\s").Count -eq 1 -and @($now -match "^$pane\s")[0] -match '\t-\t' -and ($now -match 'GPCrash').Count -eq 3) "closed $n in pane $pane, was:`n$was`nnow:`n$($now -join "`n")"
    Ctl quit; [void]$gp.WaitForExit(5000)
    Check 'closing normally forgets the panes' (!(Test-Path $layout)); Check 'and says so in the log' ((Get-Content $log)[-1] -match 'closed: as asked')
    Start-Ghostpane; Check 'so the next start is a fresh one' (@(Ctl list).Count -eq 1)
    Ctl quit; [void]$gp.WaitForExit(5000)
    foreach ($bad in 'nonsense', '{"version":1,"desktops":[{"id":null,"monitors":[{"name":"x","area":[0,0,9,9],"panes":{"split":"rows","at":0.5,"panes":[1,1]}}],"docked":[],"active":1}]}', '{"desktops":[{"id":null,"monitors":[],"docked":[],"active":7}]}') {
      Set-Content $layout $bad; Start-Ghostpane; Check 'a damaged file does no harm' (@(Ctl list).Count -eq 1); Ctl quit; [void]$gp.WaitForExit(5000)
    }
  }
} finally {
  if ($gp -and !$gp.HasExited) { $gp.Kill(); $gp.WaitForExit() }
  $procs | ? { !$_.HasExited } | % { $_.Kill() }
  Remove-Item $data -Recurse -EA SilentlyContinue; Remove-Item $conf
  $env:GHOSTPANE_DATA = $env:GHOSTPANE_CONFIG = $null
}
"$fails failed"; exit $fails
