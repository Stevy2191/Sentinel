`kind` and `params` of a check (service). Leave a setting out to take its default (in parentheses). Times are ms.

icmp, a ping: warn_rtt_ms (100), crit_rtt_ms (500), warn_loss_pct (20), crit_loss_pct (60), count (5), timeout_ms (1000)
latency, 20 pings a minute all day: target (the host), circuit (a circuit's id), warn_rtt_ms (100), crit_rtt_ms (500), warn_loss_pct (10), crit_loss_pct (50)
tcp, a port answers: port (needed), warn_ms, crit_ms, send, expect (text in the answer), tls (false), tls_verify (true), server_name
http, a web page: url (needed: https://... or a path on the host such as /health), method (GET), status_codes ("200-399"), keyword, keyword_absent, warn_ms, crit_ms, json_path + json_equals, value_pattern (regular expression, its group is a number) + value_unit + value_warn_high, value_crit_high, value_warn_low, value_crit_low, headers ({"Accept": "..."}, no secrets), body, follow_redirects (true), tls_verify (true), auth ("none", "basic" with username, "bearer"; the person types the password or token)
tls, a certificate: port (443), server_name, warn_days (30), crit_days (14), check_chain (true; false for a certificate of the device's own making)
dns, a name resolves: name (the host's), type ("A", "AAAA", "CNAME", "MX", "TXT", "NS", "SOA", "PTR", "SRV"), expect (["10.20.0.2"]), expect_only (false), server, check_serials (false; SOA), warn_ms, crit_ms
domain, how long a domain is registered: domain (the host's), warn_days (30), crit_days (7)
push, a job reports in: period_seconds (3600), grace_seconds (300), unit
vendor, a status page: url (needed), parts (["..."]), regions
snmp, one value of a device: part: "value" (needed), oid (needed; a number or a name), unit, warn_high, crit_high, warn_low, crit_low, or expect + compare ("contains", "contains_not", "is", "is_not", "matches", "matches_not") + any_case (false), scale (1), per_second (false)

Everything else that Sentinel reads from a device over SNMP (CPU, memory, ports, fans, power, UPS, printers) it offers by itself: GET /hosts/{id}/offers, then POST /hosts/{id}/offers. The same for agents and media servers. Sentinel adds checks of the kinds date, group, config and self itself.
When it warns can also be set for many hosts at once: GET /rule-sets, and GET /hosts/{id}/settings to see what applies now and where it comes from.
