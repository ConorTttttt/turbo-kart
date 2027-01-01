# Starts the INSTALLED Windows app as a player would (no debug options), waits
# until the game window is up and the networking helper is connected, takes a
# picture, checks the processes and that no game pipe name exists, then quits.
# Results: test-results/windows-start/. Run by .github/workflows/windows-app.yml.
$ErrorActionPreference = 'Stop'
$out = New-Item -ItemType Directory -Force 'test-results/windows-start'
$root = Get-ChildItem "$env:LOCALAPPDATA\Programs" -Directory | Where-Object { Test-Path "$($_.FullName)\dev.holochain-moq.turbo-kart.exe" } | Select-Object -First 1
$exe = "$($root.FullName)\dev.holochain-moq.turbo-kart.exe"
$t0 = Get-Date
$app = Start-Process $exe -PassThru -ArgumentList '--profile', 'check'

function Read-Logs { (Get-ChildItem "$env:APPDATA\dev.holochain-moq.turbo-kart", "$env:APPDATA\Turbo Kart Rally" -Recurse -Filter '*.log' -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n" }
function Save-Screen($name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save("$out\$name.png")
  $ms = New-Object System.IO.MemoryStream
  $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Jpeg)
  "PICTURE $name $([Convert]::ToBase64String($ms.ToArray()))" # readable where only the log can be fetched
}

$shown = $false; $net = $false
while (((Get-Date) - $t0).TotalSeconds -lt 240 -and -not ($shown -and $net)) {
  Start-Sleep 2
  $log = Read-Logs
  $shown = $log -match 'game window shown'
  $net = $log -match 'sidecar ready'
  if ($app.HasExited) { break }
}
"window shown: $shown; networking helper ready: $net; after $([int]((Get-Date) - $t0).TotalSeconds) s"
Start-Sleep 15
Save-Screen 'started'
$procs = Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like "$($root.FullName)*" } | Select-Object ProcessId, ParentProcessId, Name
$procs | Format-Table | Out-String
$pipes = @([System.IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -match 'kart-net|turbo-kart-[0-9a-f]{32}' })
"game pipe names another program could open: $($pipes.Count)"
Read-Logs | Out-File "$out\app.log"
Select-String -Path "$out\app.log" -Pattern 'STARTUP|KART-NET' | Select-Object -First 60 | ForEach-Object { $_.Line }

$app.CloseMainWindow() | Out-Null
if (-not $app.WaitForExit(30000)) { 'the app did not quit within 30 s' ; $quit = $false } else { $quit = $true }
Start-Sleep 3
$left = @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like "$($root.FullName)*" })
"processes left after quitting: $($left.Count) $($left.Name -join ', ')"
$left | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
if (-not ($shown -and $net -and $quit) -or $pipes.Count -or $left.Count) { 'FAIL'; exit 1 }
'PASS'
