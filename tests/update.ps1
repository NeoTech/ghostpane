# Checks updating against a fake GitHub on this machine, with specially built copies
# (see GHOSTPANE_TEST_API in src/update.rs). Without -Iscc it checks finding updates and
# refusing bad ones, and installs nothing. With -Iscc <path to ISCC.exe> it also installs
# an old version for real, updates it and uninstalls it. Quit a running Ghostpane first.
param([string]$Iscc = "")
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$work = Join-Path ([IO.Path]::GetTempPath()) "gp-update-$PID"
$port = 48713; $api = "http://localhost:$port"
$fails = 0; $server = $null
function Check($what, $ok, $info = '') { if ($ok) { "ok    $what" } else { $script:fails++; "FAIL  $what  $info" } }
function Build($version) {
  $env:GHOSTPANE_TEST_API = "$api/latest.json"; $env:GHOSTPANE_TEST_VERSION = $version
  cmd /c "cargo build --quiet --locked --manifest-path `"$root\Cargo.toml`" --target-dir `"$root\target\update-test`" 2>&1"
  if ($LASTEXITCODE) { throw 'build failed' }
  New-Item -ItemType Directory "$work\$version" | Out-Null
  Copy-Item "$root\target\update-test\debug\ghostpane.exe", "$root\target\update-test\debug\ghostctl.exe" "$work\$version"
}
# Publishes a release on the fake GitHub.
function Publish($version, $file, $digest) {
  $name = "ghostpane-$version-setup.exe"
  if ($file) { Copy-Item $file "$work\www\$name" }
  @{ tag_name = "v$version"; assets = @(@{ name = $name; browser_download_url = "$api/$name"; digest = $digest }) } |
    ConvertTo-Json -Depth 5 | Set-Content "$work\www\latest.json" -Encoding ascii
}
function Digest($file) { 'sha256:' + (Get-FileHash $file -Algorithm SHA256).Hash.ToLower() }
function Ctl { cmd /c "`"$dir\ghostctl.exe`" $args 2>&1" }
function WaitFor($pattern, $seconds) {
  foreach ($i in 1..($seconds * 5)) { $s = (Ctl version) -join ' '; if ($s -match $pattern) { break }; Start-Sleep -m 200 }
  $script:last = $s; $s -match $pattern
}

try {
  if (Get-Process ghostpane -EA SilentlyContinue) { throw 'Ghostpane is already running, quit it first' }
  New-Item -ItemType Directory "$work\www" | Out-Null
  $env:GHOSTPANE_DATA = "$work\data"; $env:GHOSTPANE_CONFIG = "$work\conf"; Set-Content $env:GHOSTPANE_CONFIG 'update_check=true'
  Build 9.9.9; Build 0.0.1
  $server = Start-Job -ArgumentList $port, "$work\www" {
    param($port, $www)
    $l = New-Object Net.HttpListener; $l.Prefixes.Add("http://localhost:$port/"); $l.Start()
    while ($true) {
      # Wait in short steps: a job that blocks here could not be stopped.
      $t = $l.GetContextAsync(); while (!$t.Wait(200)) { }
      $c = $t.Result; $f = Join-Path $www ([IO.Path]::GetFileName($c.Request.Url.LocalPath))
      if (Test-Path $f) { $b = [IO.File]::ReadAllBytes($f); $c.Response.OutputStream.Write($b, 0, $b.Length) } else { $c.Response.StatusCode = 404 }
      $c.Response.Close()
    }
  }

  # A stand-in installer that leaves a mark if it is ever run.
  $fake = "$work\fake.exe"; $mark = "$work\ran.txt"
  Add-Type -OutputAssembly $fake -OutputType ConsoleApplication -TypeDefinition "class P { static void Main(string[] a) { System.IO.File.WriteAllText(@`"$mark`", string.Join(`" `", a)); } }"
  $dir = "$work\0.0.1"
  Publish 9.9.9 $fake (Digest $fake)
  & "$dir\ghostpane.exe"; Start-Sleep 1
  Check 'finds a new version by itself' (WaitFor '9\.9\.9 is available' 20) $last
  Check 'does not install unasked' (!(Test-Path $mark))
  $answer = Ctl update; Check 'a copy without installer is not replaced' ("$answer" -match 'not set up by the installer') $answer
  Set-Content "$dir\unins000.exe" ''
  Publish 9.9.9 $null ('sha256:' + '0' * 64); [void](Ctl update)
  Check 'refuses a wrong checksum' (WaitFor 'checksum of the download does not match' 10) $last
  Publish 9.9.9 $null $null; [void](Ctl update)
  Check 'refuses a missing checksum' (WaitFor 'has no checksum' 10) $last
  Check 'neither was run' (!(Test-Path $mark))
  Publish 0.0.1 $null $null; [void](Ctl update)
  Check 'the same version is up to date' (WaitFor 'up to date' 10) $last
  Publish 9.9.9 $null $null; [void](Ctl update); [void](WaitFor 'has no checksum' 10) # Not "up to date" any more.
  Remove-Item "$work\www\latest.json"; [void](Ctl update)
  Check 'no releases at all is up to date' (WaitFor 'up to date' 10) $last
  Publish 9.9.9 $fake (Digest $fake); [void](Ctl update)
  Check 'reports an installer that gives up' (WaitFor 'stopped before it was done' 10) $last
  Check 'a good installer is run silently' ((Get-Content $mark -EA SilentlyContinue) -match '/VERYSILENT.*/RELAUNCH=1')
  [void](Ctl quit); Start-Sleep 1

  if ($Iscc) {
    foreach ($v in '0.0.1', '9.9.9') {
      Remove-Item "$work\$v\unins000.exe" -EA SilentlyContinue
      & $Iscc /Q "/DAppVersion=$v" "/DBinDir=$work\$v" "/O$work\setup" "$root\installer\ghostpane.iss"
      if ($LASTEXITCODE) { throw 'Inno Setup failed' }
    }
    $new = "$work\setup\ghostpane-9.9.9-setup.exe"; Publish 9.9.9 $new (Digest $new)
    $dir = "$work\installed"
    Start-Process "$work\setup\ghostpane-0.0.1-setup.exe" "/VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER /DIR=`"$dir`"" -Wait
    & "$dir\ghostpane.exe"; Start-Sleep 2
    Check 'the old version runs' (WaitFor '^0\.0\.1' 10) $last
    [void](Ctl split-vertical); [void](Ctl split-horizontal); Start-Sleep 2; $panes = @(Ctl list)
    Check 'three panes before the update' ($panes.Count -eq 3) ($panes -join ' | ')
    [void](Ctl update)
    Check 'it updates and restarts as the new version' (WaitFor '^9\.9\.9' 60) $last
    Start-Sleep 1; $now = @(Ctl list); Check 'the panes survive the update' (($now -join ' | ') -eq ($panes -join ' | ')) "$($now -join ' | '), before: $($panes -join ' | ')"
    Check 'only one copy runs' (@(Get-Process ghostpane).Count -eq 1)
    Start-Process "$dir\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES' -Wait
  }
} finally {
  Get-Process ghostpane -EA SilentlyContinue | ? { $_.Path -like "$work*" } | Stop-Process -Force
  if ($server) { Stop-Job $server; Remove-Job $server -Force }
  Start-Sleep -m 500
  Remove-Item $work -Recurse -Force -EA SilentlyContinue
  Remove-Item (Join-Path ([IO.Path]::GetTempPath()) 'ghostpane-9.9.9-setup.exe') -EA SilentlyContinue
  $env:GHOSTPANE_TEST_API = $env:GHOSTPANE_TEST_VERSION = $env:GHOSTPANE_CONFIG = $env:GHOSTPANE_DATA = $null
}
"$fails failed"; exit $fails
