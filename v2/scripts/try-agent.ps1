# Installs, updates and removes the agent on this Windows, the way a person does.
# Only for a machine of CI's (v2-image.yml), as an administrator:
#   .\try-agent.ps1 FOLDER
# FOLDER has install.ps1, agent\ as in the image, and newer\ with another build
# of the installer, and signed\ with a release of it (key.pub is its key). Nothing answers as Sentinel here, so the agent keeps asking.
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
# The agent of Sentinel 1, the way its installer left it. A service that only runs stands in for it.
function Install-Old {
  $place = "$env:ProgramFiles\SentinelAgent"
  New-Item -ItemType Directory -Force $place, "$env:ProgramData\SentinelAgent" | Out-Null
  $stand = 'public class Old : System.ServiceProcess.ServiceBase { public static void Main() { Run(new Old()); } }'
  Add-Type -TypeDefinition $stand -ReferencedAssemblies System.ServiceProcess -OutputType ConsoleApplication -OutputAssembly "$place\sentinel-agent.exe"
  New-Service SentinelAgent -BinaryPathName "`"$place\sentinel-agent.exe`"" -DisplayName 'Sentinel Monitoring Agent' -StartupType Automatic | Out-Null
  $settings = 'SENTINEL_URL=http://127.0.0.1:9', 'AGENT_ID=agent_trial', 'SERVER_TOKEN=srv_trial', 'SERVER_NAME=trial', 'OS_TYPE=windows'
  Set-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Services\SentinelAgent -Name Environment -Value $settings -Type MultiString
  Start-Service SentinelAgent
}
# Whether the agent that runs now has written its state.
function Tidied {
  try {
    $id = (Get-CimInstance Win32_Service -Filter "Name='SentinelAgent'").ProcessId
    if (-not $id) { return $false }
    $since = ([DateTimeOffset](Get-Process -Id $id).StartTime).ToUnixTimeMilliseconds()
    $note = Get-Content -Raw "$state\status.json" | ConvertFrom-Json
    -not $note.stopped -and $note.at -gt $since
  } catch { $false }
}
# What the agent does with a release that it took from Sentinel.
function Bring {
  # The updater says how it went, and starts the agent again before it ends.
  # Until then Windows does not start another one.
  $over = Wait-For { -not (Get-Process updater -ErrorAction SilentlyContinue) } 60
  Expect 'no update is running' $over (Get-Process updater -ErrorAction SilentlyContinue)
  # An agent that starts removes what is left of an update, which would be these
  # files. It writes its state after that.
  Expect 'the agent has started' (Wait-For { Tidied } 60) (Get-Content "$state\status.json" -ErrorAction SilentlyContinue)
  Copy-Item "$Folder\signed\release.txt" "$state\update-release.txt"
  Copy-Item "$Folder\signed\release.sig" "$state\update-release.sig"
  Copy-Item "$Folder\signed\sentinel-agent_amd64.msi" "$state\update-package"
}
# Runs sc.exe as the agent's own account.
function AsAgent([string]$Ask) {
  $does = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\sc.exe" -Argument $Ask
  $who = New-ScheduledTaskPrincipal -UserId 'NT SERVICE\SentinelAgent' -LogonType ServiceAccount
  Register-ScheduledTask TrySentinel -Action $does -Principal $who -Force | Out-Null
  Start-ScheduledTask TrySentinel
  Start-Sleep 3
  Write-Host "    sc.exe $Ask`: $((Get-ScheduledTaskInfo TrySentinel).LastTaskResult)"
  Unregister-ScheduledTask TrySentinel -Confirm:$false
}
function Wait-For([scriptblock]$Is, [int]$Seconds) {
  $end = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $end) {
    if (& $Is) { return $true }
    Start-Sleep -Milliseconds 300
  }
  $false
}
function OldRuns { (Get-Service SentinelV1Agent).Status -eq 'Running' }
function Runs { (Get-Service SentinelAgent).Status -eq 'Running' }

$Folder = (Resolve-Path $Folder).Path
$script = (Get-Content -Raw "$Folder\install.ps1").Replace('@SERVER@', $server)
[IO.File]::WriteAllText("$Folder\install.ps1", $script)
$web = Start-Process python -ArgumentList '-m', 'http.server', '3101', '--bind', '127.0.0.1', '--directory', "`"$Folder`"" -PassThru
try {
  # The first program of a new machine can take half a minute to start.
  $up = Wait-For { try { Invoke-WebRequest -UseBasicParsing "$server/install.ps1" | Out-Null; $true } catch { $false } } 180
  Expect 'the commands can be fetched' $up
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

  # A script of an administrator, run by that account. Only its own folder can
  # be written to, so what it says goes there.
  Expect 'there is a folder for scripts' (Test-Path "$home_\checks")
  Set-Content "$home_\checks\try.ps1" "whoami | Set-Content '$state\ran.txt'"
  $ran = Wait-For { Test-Path "$state\ran.txt" } 90
  Expect 'it runs a script' $ran (Get-Content "$state\agent.log")
  Start-Sleep 1
  $as = Get-Content "$state\ran.txt"
  Expect 'as its own account' ("$as" -match 'sentinelagent') $as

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

  # Windows takes the package for installed, and the program is another one.
  $right = (Get-FileHash $agent).Hash
  Stop-Service SentinelAgent
  Start-Sleep 2
  [IO.File]::AppendAllText($agent, 'x')
  Command @{} | Out-Null
  Expect 'the command puts its program back' ((Get-FileHash $agent).Hash -eq $right)
  Expect 'which runs again' (Wait-For { Runs } 30)

  # An update from Sentinel, from where the agent has brought the files. It has
  # the right to start the updater, and no more.
  $update = "$env:ProgramFiles\Sentinel Agent\update"
  $before = (Get-FileHash $agent).Hash
  Copy-Item "$Folder\signed\key.pub" "$home_\release-keys"
  Bring
  AsAgent 'config SentinelAgentUpdate start= disabled'
  AsAgent 'stop SentinelAgent'
  Expect 'the agent changes no service' ((Runs) -and (Get-Service SentinelAgentUpdate).StartType -eq 'Manual')
  AsAgent 'start SentinelAgentUpdate'
  Expect 'it does not reach Sentinel' (Wait-For { Test-Path "$update\failed" } 480) (Get-ChildItem $update)
  Expect 'and says so' ((Get-Content "$update\failed") -match 'did not reach Sentinel') (Get-Content "$update\failed")
  Expect 'the agent from before is back' ((Get-FileHash $agent).Hash -eq $before)
  Expect 'and runs' (Wait-For { Runs } 30)

  Bring
  AsAgent 'start SentinelAgentUpdate'
  # Nothing answers here, so this says that Sentinel did.
  $done = Wait-For {
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    try { [IO.File]::WriteAllText("$state\status.json", "{`"at`":$now,`"stopped`":false,`"standing`":`"trusted`",`"answered`":$now,`"problem`":null,`"waiting`":0}") } catch { }
    Test-Path "$update\number"
  } 240
  Expect 'updated' $done $(Get-ChildItem $update; Get-Content "$update\failed" -ErrorAction SilentlyContinue)
  Expect 'to the program of the release' ((Get-FileHash $agent).Hash -eq (Get-Content "$Folder\signed\programs.txt").Split(' ')[0])
  Expect 'nothing went wrong' (Wait-For { -not (Test-Path "$update\failed") } 10)
  Expect 'the new one runs' (Runs)
  Expect 'and may be updated again' ((sc.exe sdshow SentinelAgentUpdate) -join '' -match 'RP[A-Z]*;;;S-1-5-80-')

  Bring
  AsAgent 'start SentinelAgentUpdate'
  Expect 'the same release is not taken again' (Wait-For { (Test-Path "$update\failed") -and (Get-Content "$update\failed") -match 'not newer' } 60)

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
  if (Test-Path "$env:ProgramFiles\Sentinel Agent\update\install.log") { Get-Content "$env:ProgramFiles\Sentinel Agent\update\install.log" -Tail 60 | Out-Host }
  Get-ChildItem $env:ProgramFiles -Filter 'Sentinel Agent installer*' | ForEach-Object { Get-Content "$($_.FullName)\install.log" -Tail 60 | Out-Host }
}
Write-Host 'The agent can be installed on this Windows.'
# The last program that ran, such as `reg`, said 1: not found, as it should.
exit 0
