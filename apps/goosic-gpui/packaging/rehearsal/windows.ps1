# Updates the last released WinUI app to a GPUI Setup exactly as the installed app would, and checks
# what a listener would find afterwards. For a throwaway Windows, such as a GitHub runner: it
# installs, seeds and removes Goosic for the current user.
#
# Usage: windows.ps1 -OldSetup <file> -NewSetup <file> -Shots <folder>
param([Parameter(Mandatory)][string]$OldSetup, [Parameter(Mandatory)][string]$NewSetup, [Parameter(Mandatory)][string]$Shots)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This replaces the Goosic of whoever runs it. It is for a throwaway machine.' }
New-Item -ItemType Directory -Force $Shots | Out-Null
$app = "$env:LOCALAPPDATA\Programs\Goosic"
$exe = "$app\Goosic.Windows.exe"
$script:failures = @()
function Check([string]$What, [bool]$Holds) {
    if ($Holds) { "ok      $What" } else { "FAILED  $What"; $script:failures += $What }
}
function Shot([string]$Name) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $drawing = [System.Drawing.Graphics]::FromImage($picture)
    $drawing.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $picture.Save((Join-Path $Shots "$Name.png"))
    $drawing.Dispose(); $picture.Dispose()
}
function Running { @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($app) }) }

'== The released app, with an account nobody can sign in to'
$account = '11111111-1111-4111-8111-111111111111'
$profile = '22222222-2222-4222-8222-222222222222'
New-Item -ItemType Directory -Force "$env:APPDATA\goosic", "$env:LOCALAPPDATA\Goosic" | Out-Null
$accounts = @{ version = 1; epoch = 1; activeAccountId = $account
    accounts = @(@{ id = $account; webkitProfileId = $profile; displayName = 'Rehearsal' }) }
[IO.File]::WriteAllText("$env:APPDATA\goosic\accounts.json", ($accounts | ConvertTo-Json -Depth 5))
[IO.File]::WriteAllText("$env:LOCALAPPDATA\Goosic\windows-shell.json", '{"recentSearches":["rehearsal search"],"debugMode":true}')
Start-Process $OldSetup '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait
Check 'the released app is installed' (Test-Path "$app\Goosic.Windows.dll")
Start-Process $exe
Start-Sleep 25
Shot '1-released'
Check 'the released app is running' ((Running).Count -gt 0)
$old = (Get-ChildItem $app -Recurse -File).Count
$web = "$env:LOCALAPPDATA\Goosic\WebView2\profiles\EBWebView"
'WebView2 profiles: ' + ((Get-ChildItem $web -Directory -ErrorAction SilentlyContinue | Where-Object Name -Match 'Profile|account|guest').Name -join ', ')
$theirs = Join-Path $web ('WV2Profile_account-' + $profile.Replace('-', ''))
Check 'the account''s profile is where the new app looks for it' (Test-Path $theirs)

'== The update, as the released app starts it'
# Not -Wait, which also waits for the app Setup opens.
$setup = Start-Process $NewSetup "/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1 /LOG=`"$PWD\setup.log`"" -PassThru
Check 'Setup finished' ($setup.WaitForExit(180000))
Check 'Setup succeeded' ($setup.ExitCode -eq 0)
if ($setup.ExitCode -ne 0) { Get-Content setup.log -Tail 60 }
Select-String -Path setup.log -Pattern 'Still in use' -ErrorAction SilentlyContinue | Select-Object -Last 5 | ForEach-Object Line
Start-Sleep 25
Shot '2-updated'
$now = Running
'Running: ' + (($now | ForEach-Object { "$($_.ProcessName) $([int]($_.WorkingSet64 / 1MB)) MB" }) -join ', ')
Check 'the new shell opened by itself' ($now.ProcessName -contains 'Goosic.Windows')
Check 'its service is running' ($now.ProcessName -contains 'goosic-service')
Check 'its web host is running' ($now.ProcessName -contains 'goosic-web-host')
Check 'no console window came with it' (@($now | Where-Object MainWindowTitle -Like '*.exe*').Count -eq 0)
$now | ForEach-Object { "  $($_.ProcessName): '$($_.MainWindowTitle)'" }
Check 'nothing of WinUI is left' (-not (Test-Path "$app\Goosic.Windows.dll") -and -not (Test-Path "$app\Microsoft.ui.xaml.dll"))
Get-ChildItem $app | ForEach-Object { "  $($_.Name)" }
"Files: $old before, $((Get-ChildItem $app -Recurse -File).Count) now"
$entry = @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' | Where-Object DisplayName -Like 'Goosic*')
'Installed apps: ' + (($entry | ForEach-Object { "$($_.DisplayName) $($_.DisplayVersion)" }) -join ', ')
Check 'Windows lists one Goosic' ($entry.Count -eq 1)
$kept = Get-Content "$env:APPDATA\goosic\accounts.json" -Raw | ConvertFrom-Json
Check 'the account is still there' ($kept.activeAccountId -eq $account)
Check 'its web profile was not copied or replaced' ((Test-Path $theirs) -and -not (Test-Path "$env:LOCALAPPDATA\goosic\gpui-web-profiles\$profile"))
Check 'its web engine opened that profile' (@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object CommandLine -Like '*Goosic\WebView2\profiles*').Count -gt 0)
Start-Process $exe
Start-Sleep 5
Check 'opening it again does not start a second one' (@((Running) | Where-Object ProcessName -EQ 'Goosic.Windows').Count -eq 1)
'== The log'
Get-Content "$env:APPDATA\goosic\logs\goosic-gpui.log" -ErrorAction SilentlyContinue

'== As a guest, which is what plays'
Running | Where-Object ProcessName -EQ 'Goosic.Windows' | ForEach-Object { $_.CloseMainWindow() | Out-Null }
Start-Sleep 6
Check 'closing the window ends all of it' ((Running).Count -eq 0)
Running | Stop-Process -Force -ErrorAction SilentlyContinue
Remove-Item "$env:APPDATA\goosic\accounts.json"
$env:GOOSIC_DEMO_SONG = 'dQw4w9WgXcQ'
Start-Process $exe
Start-Sleep 45
Shot '3-guest-playing'
Check 'it is still running' ((Running).ProcessName -contains 'Goosic.Windows')
Get-Content "$env:APPDATA\goosic\logs\goosic-gpui.log" -ErrorAction SilentlyContinue
Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error' } -MaxEvents 5 -ErrorAction SilentlyContinue | ForEach-Object Message

'== The new app updating itself'
Running | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep 2
$env:GOOSIC_DEMO_SONG = $null
$env:GOOSIC_UPDATE_FILE = $NewSetup
$first = Start-Process $exe -PassThru
$env:GOOSIC_UPDATE_FILE = $null
Start-Sleep 40
Shot '4-updated-itself'
$now = @(Running | Where-Object ProcessName -EQ 'Goosic.Windows')
Check 'it closed for the update' $first.HasExited
Check 'the updated app opened by itself' ($now.Count -eq 1 -and $now[0].Id -ne $first.Id)
Check 'its web host is running' ((Running).ProcessName -contains 'goosic-web-host')

'== Uninstalling'
Running | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Process "$app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait
Start-Sleep 5
Check 'the uninstaller removes it' (-not (Test-Path $exe))
if ($script:failures) { throw "$($script:failures.Count) checks failed: $($script:failures -join '; ')" }
