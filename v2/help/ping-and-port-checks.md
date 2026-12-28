# Ping and port checks

Two kinds of check work on any device with an address: **ping** (is it
there, how fast, how much is lost) and **port** (does a service answer on a
TCP port). A host's own up/down check is one of these too, chosen by its
**Host check** setting.

## Ping

Each check sends 5 pings, 200 ms apart, and waits up to 1 second for each
reply. It records the packet loss, the round trip (fastest, average,
slowest) and the jitter (how much the round trip varies from one ping to
the next), so you can graph them.

| Setting | Default | |
| --- | --- | --- |
| Pings per check (`count`) | 5 | 1 to 20 |
| Wait for each reply (`timeout_ms`) | 1,000 ms | |
| Warning when the average round trip reaches (`warn_rtt_ms`) | 100 ms | |
| Critical when it reaches (`crit_rtt_ms`) | 500 ms | |
| Warning at packet loss (`warn_loss_pct`) | 20 % | |
| Critical at packet loss (`crit_loss_pct`) | 60 % | |

No replies at all is always critical. For a **host check**, only that
matters: a host that answers slowly or loses some pings is still up (add
a ping service if you want to be warned about a slow or lossy link).

To see all day how a line behaves, use a [latency target](latency.md): 20 pings
every minute, drawn as a band.

Example output: `OK: 5 of 5 replies, round trip 1.2 ms (0.9 to 1.5 ms),
jitter 0.4 ms.`

### If ping says Sentinel may not send pings

Sentinel pings without special rights where the system allows it. On a
Linux server, allow it with:

```
sudo sysctl -w net.ipv4.ping_group_range="0 2147483647"
sudo sysctl -w net.ipv6.ping_group_range="0 2147483647"
```

(add the same lines to `/etc/sysctl.d/` to keep them), or give Sentinel the
`CAP_NET_RAW` capability. Docker allows it inside containers by default. Until then,
ping checks are UNKNOWN rather than failing.

## Port (TCP)

Connects to a port and records how long that took. Optionally it can:

- **Start TLS** after connecting (`tls`), for example for IMAPS on 993.
  The certificate is checked unless you turn **Check the certificate**
  (`tls_verify`) off, for a device with a self-signed certificate. Turning
  it off means Sentinel cannot tell the real device from an impostor, so do
  it only on trusted networks. Certificate expiry has its own check.
- **Send** a line (`send`, for example `QUIT\r\n`) and **expect** text in
  the answer (`expect`, for example `ESMTP`). If the text is missing, the
  check is critical and shows what the device said instead.
- Warn or go critical when connecting takes longer than a number of
  milliseconds (`warn_ms`, `crit_ms`).

A refused connection, no answer in time, or a failed TLS handshake is
critical. A name that cannot be looked up is critical too.

## Names

A name with a dot in it, such as `www.example.org`, is looked up exactly as
you typed it, also for website and certificate checks. A short name such as
`nas` gets the Sentinel server's search domain added, as on any other
computer. So `nas` works where a search domain is set up, but for a partial
name with a dot, such as `nas.hq`, enter the full name:
`nas.hq.example.org`.

How often checks run and how many failures it takes before a problem opens
are explained in [How checks are scheduled](check-scheduling.md).
