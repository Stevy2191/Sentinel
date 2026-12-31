turn off or on the Monitor switch of a system service (System services of a server); stop monitoring, ignore, unmonitor, leave out, do not warn about, disable one Windows service, Linux service, systemd unit, program of the system
POST /devices/offers {"hosts": [12], "offer": {"kind": "agent", "metric": "service_state", "instance": "backup"}, "ignore": true}
Only that one is left out of the check Services, which goes on for all others. "ignore": false turns it on again. `instance` is exactly as in GET /hosts/{id}/offers (fields: metric, instance, name, ignored, service_id), often not the name that people see. One with a service_id has a check of its own: pause or disable that check too.

watch, monitor or graph one thing that a host reports: a disk, sensor, fan, power supply, container, program, tunnel, toner, one system service; turn its alerts on; add the check that is marked New
POST /hosts/{id}/offers {"watch": [{"kind": "agent", "metric": "container_state", "instance": "web"}]}
Adds a check of it. What there is, and its exact kind, metric and instance: GET /hosts/{id}/offers. `ignore` hides what is new and nobody wants; it stops no check that is there.

turn off, disable, pause, stop, mute, silence or enable, turn on, resume one check (service) of a host; alerts of a port, tunnel or sensor off
POST /services/{id}/state {"state": "disabled", "note": "Not needed here"}
`paused` for a while, `disabled` for good, `enabled` to start again. The id is in GET /hosts/{id}/services, and of a port's check in GET /hosts/{id}/ports (service_id). It stops the whole check: look for a narrower way when the check is about many things.

turn on alerts of a port of a switch, watch or monitor a port or interface
POST /hosts/{id}/services {"name": "Interface 0/12", "kind": "snmp", "params": {"part": "port", "instance": "431"}}
`instance` is the id of the port in GET /hosts/{id}/ports, as text. A port that has a service_id there has its check already: turn that on or off.

turn off, disable, pause, stop or enable, turn on, resume all checks of a host
POST /hosts/{id}/state {"state": "paused", "note": "Moves on Friday"}
Nothing is checked meanwhile. To keep checking and tell nobody, turn its alerts off or plan a downtime.

turn off, mute, silence or turn on alerts, notifications, messages of a host, and go on checking it
PUT /hosts/{id}/alerts {"on": false}
For good, until somebody turns them on. For a time, plan a downtime.

downtime, maintenance window, planned work; silence, mute, snooze alerts of hosts, checks, a site or folder for a time
POST /downtimes {"targets": [{"kind": "host", "host_id": 12}], "ends_at": "2027-01-31T17:00:00Z", "reason": "New firmware"}
One that comes back every week or month: POST /downtimes/series.

acknowledge, ack, comment on, close, snooze, suppress, silence a problem, change its severity
POST /problems/actions {"ids": [7], "action": "acknowledge", "note": "Ordered a new fan"}
`suppress` with `until` is quiet for a time.

change thresholds, limits, warning and critical levels of CPU, memory, disk, storage, temperature, battery, toner, port traffic for one host
PUT /hosts/{id}/settings/{key} {"value": {"high": {"warning": 85, "critical": 95}, "for_minutes": 5}}
Keys such as levels.storage_pct, levels.cpu_pct, levels.memory_pct, levels.temperature: GET /hosts/{id}/settings has them all, with what applies now. `low` instead of `high` where too little is bad. DELETE of the same path inherits again. A ping, website or port check has its levels in its own params: PUT /services/{id}.

change thresholds, levels, intervals for many hosts, a site, a kind of host or some checks only: a rule
POST /rule-sets/{set}/rules {"settings": {"levels.storage_pct": {"high": {"warning": 85, "critical": 95}}}, "check_name": "^Storage /data", "note": "Fills up on purpose"}
Sets and their keys: GET /rule-sets, such as thresholds.device and checking.intervals. For a whole folder: PUT /folders/{id}/settings/{key}.

change how often a host is checked, the check interval, frequency, retries, attempts before it is a problem
PUT /hosts/{id}/settings/{key} {"value": 300}
Keys: check.interval_seconds, check.retry_interval_seconds, check.max_attempts. For a folder: PUT /folders/{id}/settings/{key}.

turn off or on, disable, enable a rule of thresholds and settings
PUT /rules/{id} {"enabled": false}
The rules: GET /rule-sets/{set}/rules.

turn off or on, disable, enable a trigger
PUT /triggers/{id} {"enabled": false}
The triggers: GET /hosts/{id}/triggers.

turn off or on, disable, enable an alert action: who is told of what
PUT /alert-actions/{id} {"enabled": false}
The actions: GET /alert-actions. Without one that is on, nobody is told.

turn off or on, disable, enable a rule that adds found devices by itself (auto-add)
PUT /discovery/auto-add/{id} {"enabled": false}
The rules: GET /discovery/auto-add.

stop a discovery scan from running by itself, turn off its schedule
PUT /discovery/scans/{id} {"repeat": null}
The scans: GET /discovery/scans.

turn off or on the nightly config backup of a switch or firewall
PUT /hosts/{id}/settings/{key} {"value": false}
The key is config.backup.

turn off or on, disable, enable a rule for configurations (config check, compliance)
PUT /configs/rules/{id} {"enabled": false}
The rules: GET /configs/rules.

say what a port is for: uplink, server, phone, access point, not in use
PUT /hosts/{id}/ports/{port}/role {"role": "uplink"}
Roles: uplink, network_link, wan, server, access_point, phone, access, unused; null lets Sentinel decide.
