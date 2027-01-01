# Developer docs

How Sentinel 2 is built, for anyone changing its code. How to *use*
Sentinel is in the Help articles (`v2/help/`); what we are building and why
is in the plan (`v2/docs/plan.md`).

## Start here

1. `v2/CLAUDE.md`: the hard rules, the branch workflow and the commands.
2. [Architecture](architecture.md): the parts, how a check result travels
   through them, and where new code goes.
3. [Data model](data-model.md): every table and how they relate.
4. [State engine](state-engine.md): how a result becomes a state and a
   problem.
5. [Add a probe](adding-a-probe.md): a worked example that touches most of
   the monitoring code.

## By subject

| Subject | Notes |
| --- | --- |
| **Monitoring** | [Probes](probes.md), [problems](problems.md), [downtime](downtime.md), [one outage, one alert](one-outage-one-alert.md), [push checks](push.md), [trigger expressions](triggers.md), [scheduler](scheduler.md), [ingest pipeline and problems](ingest.md), [state engine](state-engine.md), [metrics store](metrics.md), [self-monitoring and System health](self-monitoring.md), [About page and looking for updates](updates.md), [load test](load-test.md), [simulated devices](simulated-devices.md) |
| **Servers** | [The agent](agent.md) |
| **Alerting** | [Alerts](alerts.md), [on-call](on-call.md), [alert channels](alert-channels.md), [webhooks out](webhooks.md), [reports](reports.md) |
| **Devices** | [Credentials](credentials.md), [configuration backup](config-backup.md), [reading devices over SNMP](snmp.md), [one poll, many checks](devices.md), [what is connected to what](connections.md), [find a device](find-a-device.md), [where a host runs](where-a-host-runs.md), [wall jacks](wall-jacks.md), [network tools](network-tools.md), [address use](address-use.md), [latency](latency.md), [outside services](outside-services.md), [media servers](media-servers.md), [virtualization](virtualization.md), [VPN tunnels](vpn-tunnels.md), [IP SLA and QoS](ip-sla-and-qos.md), [finding devices](discovery.md), [device profiles](device-profiles.md), [MIB library](mibs.md), [graphs](graphs.md), [front panels](front-panels.md), [network map](network-map.md) |
| **Inventory** | [Folders, sites and inherited settings](folders.md), [hosts](hosts.md), [retired hosts](retired-hosts.md), [services](services.md), [tags and labels](tags.md), [custom fields](custom-fields.md), [host groups](host-groups.md), [time periods and user groups](time-periods-and-groups.md), [rules](rules.md), [bulk edit and Clone host](bulk-edit.md), [Nagios import](nagios-import.md) |
| **Accounts and access** | [Local accounts](accounts.md), [sessions](sessions.md), [MFA](mfa.md), [passkeys](passkeys.md), [invitations and password reset](invitations.md), [roles, grants and scopes](roles.md), [API tokens](api-tokens.md), [Active Directory](active-directory.md), [Sign in with Microsoft](microsoft-sign-in.md), [first-run setup](first-run-setup.md) |
| **Platform** | [HTTP API](api.md), [request security](security.md), [configuration, settings and secrets](configuration.md), [database and migrations](database.md), [audit log and change history](audit-log.md), [earlier versions of the configuration](config-versions.md), [changes that wait for review](pending-changes.md), [threat model](threat-model.md), [image and Docker Compose deploy](deploy.md), [the `sentinel` command](command-line.md) |
| **Web app** | [Web app: shell, pages, data, demo server, browser tests](web.md), [live updates and lists](live-and-lists.md), [host and service pages](host-pages.md), [people's own Overview pages](overview-pages.md), [your own Help articles](help.md), [public website](website.md) |
| **Integrations** | [Ticketing](ticketing.md) (Zoho Desk), [AI assistants (MCP server)](ai-assistants.md), [PRISM ticketing connector](prism-connector.md) (contract) |

## Keeping these true

- The notes change in the same PR as the code. A PR that adds a table
  updates [data-model.md](data-model.md); one that adds a crate, a
  background task or a step in the result path updates
  [architecture.md](architecture.md).
- Say what the code does now. What is still to come goes under a "Not
  here yet" heading at the end, and is removed by the PR that builds it.
- Name the code (`crate::ingest::Judge`) rather than line numbers, and give
  the reason for a rule, not only the rule.
- A new notes file gets a line in the table above.
