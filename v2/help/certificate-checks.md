# Certificate checks

A **certificate** service (kind `tls`) connects to a port, does a TLS
handshake and reads the server's certificate. It warns you before the
certificate expires and tells you when it is not trusted, is for the
wrong name, or uses a weak key. It works for any TLS service: web sites
(443), mail (465, 993, 995), LDAPS (636), device admin pages and more.

Each check records the **days left** and the **handshake time** (ms), so
you can graph them.

## Settings

Everything has a default, so a certificate check on a web server needs no
settings at all.

| Setting | Default | |
| --- | --- | --- |
| Port (`port`) | 443 | |
| Name to check (`server_name`) | the host's DNS name | Set it when the host is added by address, or when the site has another name than the host |
| Warning when fewer days are left than (`warn_days`) | 30 | 1 to 365 |
| Critical when fewer days are left than (`crit_days`) | 14 | 0 to 365, not above the warning days |
| Check that the certificate is trusted (`check_chain`) | on | See below |

## What each result means

- **OK**: trusted, for the right name, and more than `warn_days` left.
  Example: `OK: Certificate for www.example.org expires in 89 days
  (2027-03-18), issued by R11, TLS 1.3.`
- **Warning**: fewer than `warn_days` left, or the certificate uses a
  weak key or signature (an RSA key under 2048 bits, an EC key under 256
  bits, a DSA key, or an MD5 or SHA-1 signature). Weak settings are worth
  fixing but rarely urgent, so they warn rather than page someone.
- **Critical**: fewer than `crit_days` left, already expired, not trusted
  (self-signed, or the server leaves out an intermediate certificate), not
  for the name checked, revoked, or the port does not answer with TLS.
  The output says which, for example `... issued by Lab CA, TLS 1.3, but
  the certificate is not for mail.example.org.`
- **Unknown**: the settings are not valid, or the name is not a valid DNS
  name.

When a certificate is renewed, the next check sees the new one, the
problem closes on its own, and you are warned again when the new one gets
close to its end.

## Self-signed certificates

Many switches, UPS cards and printers ship with a self-signed certificate.
To still be warned before it expires, turn **Check that the certificate is
trusted** (`check_chain`) off. Expiry and weak keys are still checked, and
the output ends with "(trust not checked)". The handshake itself is still
real: the device must prove it holds the certificate's key.

Trust is checked against the authorities the Sentinel server trusts (its
operating system's list).

## Hosts added by address

If the host has no DNS name, the check asks for and checks the host's
address. Most public certificates are not issued for an address, so set
`server_name` to the name people use (for example `portal.example.org`).

## Old TLS versions

Sentinel itself only speaks TLS 1.2 and 1.3, so the output shows which of
the two was used. A server that only offers TLS 1.0 or 1.1 (both
retired) fails the handshake, and the check is critical with "The TLS
handshake failed".

How often checks run and how many failures it takes before a problem
opens are explained in [How checks are scheduled](check-scheduling.md).
Website checks also check the certificate on every visit, but only this
check warns you ahead of expiry: see [Website checks](website-checks.md).
