# Website checks

A **website** service (kind `http`) asks a web address for a page and
checks what comes back: the status code, how long it took, and, if you
want, a word on the page or a value in a JSON answer. Use it for web
sites, web apps, device admin pages and health-check addresses such as
`/health`.

Each check records the **response time** (ms), the **status code** and
the **size** of the answer, so you can graph them.

## Settings

Only the address is required. Everything else has a sensible default.

| Setting | Default | |
| --- | --- | --- |
| Address (`url`) | required | A full `http://` or `https://` address, or just a path such as `/health`, which means `https://<the host's name or address>/health` |
| Method (`method`) | GET | GET, HEAD, POST, PUT, PATCH, DELETE or OPTIONS |
| Accepted status codes (`status_codes`) | 200-399 | Codes and ranges, such as `200`, `200-299,301` or `2xx` |
| Text that must be on the page (`keyword`) | none | Matches exact case |
| Text that must NOT be on the page (`keyword_absent`) | none | For example `Error` or `Maintenance` |
| Where to look in a JSON answer (`json_path`) | none | For example `status`, `data.items[0].state` or `$.health` |
| What it must equal (`json_equals`) | none | Compared as text: `up`, `true`, `3` |
| A number on the page (`value_pattern`) | none | A regular expression; the part in parentheses is the number: `Visitors: ([0-9,]+)` |
| Unit of that number (`value_unit`) | none | |
| Limits of that number (`value_warn_high`, `value_crit_high`, `value_warn_low`, `value_crit_low`) | none | From this value up, or down |
| Warning when the response time reaches (`warn_ms`) | none | |
| Critical when it reaches (`crit_ms`) | none | |
| Follow redirects (`follow_redirects`) | on | Up to 10 |
| Check the certificate (`tls_verify`) | on | See below |
| Extra headers (`headers`) | none | Up to 20, for example `Accept: application/json` |
| Request body (`body`) | none | For a POST or PUT |

With `json_path` set and no `json_equals`, the check only needs the
value to be there.

## A number from a page

Many programs give their numbers at a web address: jobs in a queue, people
signed in, the temperature of a room. Say where the number is, with
`json_path` for a JSON answer or `value_pattern` for any other page, and
Sentinel keeps it as a graph. Add limits to be told when it is too high or
too low. All of this is under **Advanced**.

The check is critical when the number is not there any more, so a page that
was redesigned does not go unnoticed.

## What each result means

- **OK**: an accepted status code, every content test passed, and the
  response time is under the limits. Example: `OK: HTTP 200 in 85 ms
  (14.2 KB).`
- **Warning**: everything passed but the page was slower than
  `warn_ms`.
- **Critical**: a status code that is not accepted, missing (or
  unwanted) text, a JSON value that does not match, slower than
  `crit_ms`, no answer in time, a refused connection, a failed
  certificate check, or more than 10 redirects. The output says which,
  for example `CRITICAL: HTTP 200 in 40 ms (2.1 KB), but "Welcome" was not
  on the page.`
- **Unknown**: the settings are not valid, or the address is a path and
  the host has no name or address.

Only the first 1 MiB of a page is read. A word further down is not found,
and the output says so.

## Redirects

Redirects are followed by default, and the status code that counts is the
one from the last page. If you turn following off, a redirect (301, 302,
...) is judged like any other code: the default 200-399 accepts it, and
the output shows where it pointed when it is not accepted. This is a handy
way to check that `http://` sends people to `https://`: set
`follow_redirects` off and `status_codes` to `301`.

## Certificates

For `https://` addresses the certificate is checked against the trusted
authorities of the Sentinel server, so a page with an expired, untrusted
or wrong-name certificate is critical. For a device with a self-signed
certificate you can turn **Check the certificate** (`tls_verify`) off.
That means Sentinel cannot tell the real device from an impostor, so do
it only on trusted networks. To be warned before a certificate expires,
add a [certificate check](certificate-checks.md).

## Signing in

A website check can sign in, for pages behind a login or an API that
wants a token:

| Setting | |
| --- | --- |
| Sign-in (`auth`) | `none` (default), `basic` (user name and password) or `bearer` (a token, as `Authorization: Bearer ...`) |
| User name (`username`) | For basic sign-in |
| Password (secret `password`) | For basic sign-in |
| Token (secret `token`) | For bearer sign-in |
| Client certificate (`client_cert`) | A PEM certificate, for sites that ask the visitor for one |
| Client certificate's key (secret `client_key`) | Its PEM private key, without a password |

Passwords, tokens and keys are **secrets**. They are encrypted as soon as
you save them, can only be used by this one check, and are never shown
again, not even to administrators: the check only shows which ones are
set. To change one, enter the new value; to remove one, clear it. The
change history records that a secret was set or removed, never its value.

A saved password or token stays with the server you entered it for. When
you change the address to another server, enter it again.

Sign-in only works over `https://`, so a password never crosses the
network in clear text. When a redirect leads to another site, the sign-in
is not sent there.

A wrong password usually shows as `CRITICAL: HTTP 401 ...`, since 401 is
not an accepted status code. If a secret can no longer be opened (for
example after the server's secret key was replaced), the check is
UNKNOWN and asks you to enter it again.

Headers that carry secrets (`Authorization`, `Cookie`, or any name with
`token`, `key`, `secret`, `password` or `auth` in it) are refused in
**Extra headers**, and so is an address with a user name and password in
it, because those settings are stored as plain text. Use the sign-in
settings above instead.

## Good to know

- Sentinel goes straight to the site and ignores any proxy settings of
  the server.
- It sends the header `User-Agent: Sentinel/<version> (monitoring)`, so
  you can spot (or exclude) its visits in web logs.
- How often checks run and how many failures it takes before a problem
  opens are explained in [How checks are scheduled](check-scheduling.md).
