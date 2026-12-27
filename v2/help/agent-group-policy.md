# Install the agent with Group Policy

For many Windows servers in a domain. A startup script installs the agent on each server
the next time it starts. A server that has the agent already is left alone.

Only a few servers? The [one command](install-the-agent.md) is quicker.

## 1. Make the command

In Sentinel open **Hosts > Add host > Server**, choose the folder, and set **How many** to
**Several**. Show the command and open the tab **Windows**.

The command works for 24 hours and up to 50 servers. A server that starts later still
gets the agent; it then waits under [Hosts > Agents](agents.md) until you approve it.

## 2. Make the script

Save this as `sentinel-agent.ps1`, with your command in the middle:

```
if (-not (Get-Service SentinelAgent -ErrorAction SilentlyContinue)) {
  [Net.ServicePointManager]::SecurityProtocol = 'Tls12'; & ([scriptblock]::Create((irm https://sentinel.example.org/install.ps1))) -Token snta_...
}
```

**Whoever can read this file can add a server to Sentinel** until the token ends. Put it
in a shared folder that only **Domain Computers** and administrators can read. A script
that is kept inside the policy itself can be read by everyone in the domain.

## 3. Make the policy

1. In **Group Policy Management** make a policy and link it to the servers' unit.
2. Open **Computer Configuration > Policies > Windows Settings > Scripts > Startup**, and
   the tab **PowerShell Scripts**.
3. Choose **Add**, and give the full path, such as
   `\\files-01.example.org\deploy$\sentinel-agent.ps1`.
4. Do the servers only run signed scripts? Set **Computer Configuration > Policies >
   Administrative Templates > Windows Components > Windows PowerShell > Turn on Script
   Execution** to one that allows yours, or sign it.

Try it with one server first: run `gpupdate /force` there and restart it.

## 4. When all of them are there

**Hosts > Agents** lists the servers that arrived. Then delete the script and the policy.
Removing the policy does not remove the agent.

## It does not come

- On the server, look under **Event Viewer > Applications and Services Logs > Microsoft >
  Windows > GroupPolicy > Operational**.
- Run the command by hand in a PowerShell that was opened as an administrator. It says
  what is wrong.
- The network may not be ready when the script runs. Turn on **Computer Configuration >
  Policies > Administrative Templates > System > Logon > Always wait for the network at
  computer startup and logon**.
