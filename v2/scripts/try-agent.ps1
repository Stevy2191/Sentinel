# Installs, updates and removes the agent on this Windows, the way a person does.
# Only for a machine of CI's (v2-image.yml), as an administrator:
#   .\try-agent.ps1 FOLDER
# FOLDER has install.ps1, agent\ as in the image, and newer\ with another build
# of the installer. Nothing answers as Sentinel here, so the agent keeps asking.
param([string]$Folder)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# Made for this test; its Sentinel is gone.
$token = 'snta_G_X8tb9pr13donRxCTbO7a0L9PKDeFqnICvs-A3UM6UuL1dRm_78FANx2Kca5vtc0L4Cu2mSe83TakKXkqgP1w'
$home_ = "$env:ProgramData\Sentinel Agent"
$state = "$home_\state"
$agent = "$env:ProgramFiles\Sentinel Agent\sentinel-agent.exe"
$server = 'http://127.0.0.1:3101'

function Expect([string]$What, $Is, $Text = '') {
  if (-not $Is) { throw "${What}: $($Text | Out-String)" }
  Write-Host "ok  $What"
}
function Installer([string[]]$Ask) {
  (Start-Process msiexec.exe -ArgumentList ($Ask + '/qn', '/norestart') -Wait -PassThru).ExitCode
}
# Runs the command, and gives what it stopped with.
function Command([hashtable]$With) {
  try {
    & ([scriptblock]::Create((Invoke-RestMethod "$server/install.ps1"))) @With | Out-Host
    'nothing'
  } catch { "$_" }
}
# Every build has a number of its own, which Windows knows it by.
function Listed {
  $all = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
  , @($all | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'Sentinel Agent' })
}
# The agent of Sentinel 1, the way its installer left it.
function Install-Old {
  $place = "$env:ProgramFiles\SentinelAgent"
  New-Item -ItemType Directory -Force $place, "$env:ProgramData\SentinelAgent" | Out-Null
  Copy-Item "$Folder\v1.exe" "$place\sentinel-agent.exe"
  New-Service SentinelAgent -BinaryPathName "`"$place\sentinel-agent.exe`"" -DisplayName 'Sentinel Monitoring Agent' -StartupType Automatic | Out-Null
  $settings = 'SENTINEL_URL=http://127.0.0.1:9', 'AGENT_ID=agent_trial', 'SERVER_TOKEN=srv_trial', 'SERVER_NAME=trial', 'OS_TYPE=windows'
  Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\SentinelAgent -Name Environment -Value $settings -Type MultiString
  Start-Service SentinelAgent
}
function OldRuns { (Get-Service SentinelV1Agent).Status -eq 'Running' }
function Runs { (Get-Service SentinelAgent).Status -eq 'Running' }

$Folder = (Resolve-Path $Folder).Path
$script = (Get-Content -Raw "$Folder\install.ps1").Replace('@SERVER@', $server)
[IO.File]::WriteAllText("$Folder\install.ps1", $script)
$web = Start-Process python -ArgumentList '-m', 'http.server', '3101', '--bind', '127.0.0.1', '--directory', "`"$Folder`"" -PassThru
Start-Sleep 3
try {
  $said = Command @{}
  Expect 'it needs a token' ($said -match 'needs an install token') $said
  $said = Command @{ Token = 'snta_wrong' }
  Expect 'a wrong token is not taken' ($said -match 'could not be installed') $said
  Expect 'and nothing is left' (-not (Get-Service SentinelAgent -ErrorAction SilentlyContinue))

  Install-Old
  $said = Command @{ Token = $token }
  Expect 'the agent of Sentinel 1 goes on beside it' (OldRuns)
  Expect 'installed; it says that this is not Sentinel' ($said -match 'does not report yet') $said
  Expect 'no installer left' (-not (Get-ChildItem $env:ProgramFiles -Filter 'Sentinel Agent installer*' | Where-Object { -not (Test-Path "$($_.FullName)\install.log") }))
  $service = Get-CimInstance Win32_Service -Filter "Name='SentinelAgent'"
  Expect 'the service runs' ($service.State -eq 'Running') $service
  Expect 'by itself after a start' ($service.StartMode -eq 'Auto') $service
  Expect 'with an account of its own' ($service.StartName -eq 'NT SERVICE\SentinelAgent') $service.StartName

  foreach ($place in $home_, $state, "$state\agent.key") {
    $who = (Get-Acl $place).Access | ForEach-Object { "$($_.IdentityReference)" } | Sort-Object -Unique
    $others = $who | Where-Object { $_ -notin 'NT AUTHORITY\SYSTEM', 'BUILTIN\Administrators', 'NT SERVICE\SentinelAgent' }
    Expect "only the agent and administrators: $place" (-not $others) $who
  }
  $settings = (Get-Acl $home_).Access | Where-Object { "$($_.IdentityReference)" -eq 'NT SERVICE\SentinelAgent' }
  Expect 'it cannot change its settings' (-not ("$($settings.FileSystemRights)" -match 'Write|Modify|Full')) $settings

  # It measures from the start, as its own account.
  Start-Sleep 25
  $log = Get-Content "$state\agent.log"
  $log | Out-Host
  Expect 'every value can be read by its account' (-not ($log -match 'cannot be read')) $log

  Get-Process sentinel-agent | Where-Object Path -eq $agent | Stop-Process -Force
  Start-Sleep 15
  Expect 'Windows starts it again' (Runs)

  $key = (Get-FileHash "$state\agent.key").Hash
  $code = Installer @('/i', "`"$Folder\newer\sentinel-agent_amd64.msi`"", '/l*v', "`"$Folder\update.log`"", "SERVER=$server", "TOKEN=$token")
  Expect 'another build takes its place' ($code -eq 0) $code
  Expect 'which runs' (Runs)
  Expect 'with the same key' ((Get-FileHash "$state\agent.key").Hash -eq $key)
  $listed = Listed
  Expect 'and is listed once' ($listed.Count -eq 1) $listed
  $lines = Select-String -Path "$Folder\update.log" -SimpleMatch 'TOKEN' | ForEach-Object Line
  Expect 'its log names the token' $lines
  Expect 'and hides it' (-not (Select-String -Path "$Folder\update.log" -SimpleMatch $token.Substring(8, 30)))
  foreach ($place in 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion', 'HKLM\SOFTWARE\Classes\Installer', 'HKLM\SYSTEM\CurrentControlSet\Services\SentinelAgent') {
    $found = reg.exe query $place /s /f $token.Substring(8, 30) | Select-String -SimpleMatch 'snta_'
    Expect "nor is it in $place" (-not $found) $found
  }
  # No token: it keeps the one that is there.
  $said = Command @{}
  Expect 'the command again, without a token' ($said -match 'does not report yet') $said

  $listed = Listed
  Expect 'and it is still listed once' ($listed.Count -eq 1) $listed
  $code = Installer @('/x', $listed[0].PSChildName)
  Expect 'removed' ($code -eq 0) $code
  Expect 'the agent of Sentinel 1 still runs' (OldRuns)
  Expect 'without its service' (-not (Get-Service SentinelAgent -ErrorAction SilentlyContinue))
  Expect 'and its program' (-not (Test-Path $agent))
  Expect 'its key stays' (Test-Path "$state\agent.key")
} finally {
  Stop-Process $web.Id
  Get-ChildItem $env:ProgramFiles -Filter 'Sentinel Agent installer*' | ForEach-Object { Get-Content "$($_.FullName)\install.log" -Tail 60 | Out-Host }
}
Write-Host 'The agent can be installed on this Windows.'
# The last program that ran, such as `reg`, said 1: not found, as it should.
exit 0
