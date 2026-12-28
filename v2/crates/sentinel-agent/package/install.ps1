# Installs the Sentinel agent on Windows. Sentinel shows the whole command, for
# a PowerShell that was opened as an administrator:
#   [Net.ServicePointManager]::SecurityProtocol = 'Tls12'
#   & ([scriptblock]::Create((irm https://sentinel.example.org/install.ps1))) -Token snta_...
# Run it again to update the agent; then it needs no token. Works with the
# PowerShell 5.1 that Windows brings along. Only ASCII in here: an older one
# reads anything else wrong.
param(
  [string]$Token = '',
  [string]$Server = '@SERVER@',
  [string]$Proxy = ''
)

# No `exit`: it would close the window of whoever runs this.
$ErrorActionPreference = 'Stop'
# Drawing its bar takes longer than the download.
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$me = New-Object Security.Principal.WindowsPrincipal ([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
  throw 'This needs an administrator: right-click PowerShell, choose "Run as administrator", and run it there.'
}
if ([Environment]::OSVersion.Version.Major -lt 10 -or -not [Environment]::Is64BitOperatingSystem) {
  throw 'The agent needs a 64-bit Windows Server 2016, Windows 10 or newer. Sentinel can watch this host with ping, ports or SNMP instead.'
}
$Server = $Server.TrimEnd('/')
if (-not $Server) {
  throw 'Say where Sentinel is: -Server https://sentinel.example.org'
}
if ($Server -notmatch '^(https://|http://(127\.0\.0\.1|localhost)(:|$))') {
  throw "The agent only speaks https, and $Server is not. See the Help article `"Running behind a reverse proxy`", then use -Server https://..."
}
foreach ($value in $Server, $Token, $Proxy) {
  if ($value -match '["\s]') { throw 'An address or the token has a space or a quotation mark in it. Copy the whole command from Sentinel.' }
}
$programs = if ($env:ProgramW6432) { $env:ProgramW6432 } else { $env:ProgramFiles }
if (-not $Token -and -not (Test-Path "$env:ProgramData\Sentinel Agent\state\server.key")) {
  throw 'This needs an install token. Copy the whole command from Sentinel: Hosts, Add host, Server.'
}

$name = 'sentinel-agent_amd64.msi'
# Only administrators can write there, so nobody changes the file between the
# look at its checksum and the installation.
$dir = Join-Path $programs ('Sentinel Agent installer ' + [guid]::NewGuid())
$msi = Join-Path $dir $name
$log = Join-Path $dir 'install.log'
$keep = $false
New-Item -ItemType Directory $dir | Out-Null
try {
  Write-Host "Downloading the agent from $Server"
  $web = @{ UseBasicParsing = $true }
  if ($Proxy) { $web.Proxy = $Proxy }
  try {
    Invoke-WebRequest @web "$Server/agent/$name" -OutFile $msi
    Invoke-WebRequest @web "$Server/agent/sha256.txt" -OutFile "$dir\sha256.txt"
  } catch {
    throw "The agent could not be downloaded from ${Server}: $($_.Exception.Message)"
  }
  $sum = (Get-FileHash -Algorithm SHA256 $msi).Hash.ToLowerInvariant()
  if ((Get-Content "$dir\sha256.txt") -notcontains "$sum  $name") {
    throw 'The download is damaged. Try again.'
  }

  # The agent of Sentinel 1 has a service with the same name. It gets another
  # name, and goes on.
  $services = 'HKLM:\SYSTEM\CurrentControlSet\Services'
  $old = Get-CimInstance Win32_Service -Filter "Name='SentinelAgent'"
  if ($old -and $old.PathName -like '*\SentinelAgent\sentinel-agent.exe*') {
    Write-Host 'The agent of Sentinel 1 is here too. It keeps running, and its service is called SentinelV1Agent from now on.'
    if (-not (Get-Service SentinelV1Agent -ErrorAction SilentlyContinue)) {
      New-Service SentinelV1Agent -BinaryPathName $old.PathName -DisplayName 'Sentinel 1 Agent' -StartupType Automatic | Out-Null
    }
    # Its settings are the variables of its service.
    $settings = (Get-ItemProperty "$services\SentinelAgent").Environment
    if ($settings) { Set-ItemProperty "$services\SentinelV1Agent" -Name Environment -Value $settings -Type MultiString }
    Stop-Service SentinelAgent
    sc.exe delete SentinelAgent | Out-Null
    if ($old.State -eq 'Running') { Start-Service SentinelV1Agent }
  }

  Write-Host 'Installing it'
  $agent = "$programs\Sentinel Agent\sentinel-agent.exe"
  $before = if (Test-Path $agent) { (Get-FileHash $agent).Hash }
  $ask = @('/i', "`"$msi`"", '/qn', '/norestart', '/l*v', "`"$log`"", "SERVER=$Server")
  if ($Token) { $ask += "TOKEN=$Token" }
  if ($Proxy) { $ask += "PROXY=$Proxy" }
  $code = (Start-Process msiexec.exe -ArgumentList $ask -Wait -PassThru).ExitCode
  # Windows leaves the program alone when it takes this package for installed.
  # The program may be another one all the same: an update that did not work
  # brings the one before back.
  if ($code -in 0, 3010 -and $before -and (Get-FileHash $agent).Hash -eq $before) {
    $ask += 'REINSTALL=ALL', 'REINSTALLMODE=vamus'
    $code = (Start-Process msiexec.exe -ArgumentList $ask -Wait -PassThru).ExitCode
  }
  if ($code -eq 1618) {
    throw 'Windows is installing something else. Wait until that is done, and try again.'
  }
  # 3010: it is installed, and something else waits for a restart.
  if ($code -notin 0, 3010) {
    $keep = $true
    throw "The agent could not be installed (Windows says $code). The log: $log"
  }
} finally {
  if (-not $keep) { Remove-Item -Recurse -Force $dir }
}

& $agent status --wait 30
$code = $LASTEXITCODE
Write-Host "Look again any time with: & '$agent' status"
# 3: it waits for approval, which is no mistake.
if ($code -notin 0, 3) {
  throw 'The agent is installed, but does not report yet. See above.'
}
