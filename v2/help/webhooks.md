# Webhooks

A webhook tells another system what happens in Sentinel, as JSON: a problem
opened, someone took it, a host was added. Use one for your own scripts and
automation tools.

To tell **people**, use an [alert channel](alert-channels.md) instead. A
webhook has no conditions, waits for nobody, and gets events during a
downtime too.

## Make one

You need the **Manage settings** permission and access to every site.

1. Open **Configure > Integrations** and choose **+ Webhook**.
2. Enter a name and the address, and choose the [events](#events). Add
   headers if the other system wants a password or token; they need an
   `https://` address.
3. Save. Sentinel shows the webhook's **key only once**: the other system
   needs it to check that an event comes from Sentinel.
4. Choose **Send test**. What came back is under **What was sent**.

**New key** replaces the key at once. The address and the headers are never
shown again; leave them empty to keep them. If you move the webhook to
another server, enter its headers again.

## Events

| Event | When |
| --- | --- |
| `problem.opened`, `problem.closed` | A problem begins or is over |
| `problem.severity` | It got more or less severe |
| `problem.acknowledged`, `problem.unacknowledged` | Someone took it or gave it back |
| `problem.comment` | Someone wrote something |
| `problem.suppressed`, `problem.unsuppressed` | Alerts were silenced or not any more |
| `problem.ticket` | It got a ticket |
| `change.created`, `change.updated`, `change.deleted` | Someone changed the configuration: a host, a rule, a user, a setting |

**Problems from** leaves out less severe problems. If a problem that
was sent gets less severe, its later events still come.

## What is sent

```json
{
  "type": "problem.opened",
  "timestamp": "2026-12-24T08:15:00Z",
  "data": {
    "server": "Sentinel",
    "by": null,
    "text": "No answer to 5 pings",
    "from_severity": null,
    "problem": {
      "id": 812,
      "title": "core-sw-01 is down",
      "url": "https://monitor.example.org/problems/812",
      "state": "open",
      "severity": "disaster",
      "output": "No answer to 5 pings",
      "opened_at": "2026-12-24T08:15:00Z",
      "closed_at": null,
      "close_note": null,
      "acknowledged_by": null,
      "quiet": null,
      "ticket": null,
      "service": null,
      "trigger": null,
      "host": {"id": 7, "name": "core-sw-01", "address": "10.20.0.1", "folder": "HQ"}
    }
  }
}
```

- `by` is who did it; `null` is Sentinel itself.
- `problem` is how the problem was when the event was sent.
- `quiet` says why nobody is alerted, such as `downtime` or `symptom`
  (another problem caused it).
- Changes have `by` (`kind` and `name`), `object` (`type`, `id` and `name`)
  and `changes`, a list of fields with `before` and `after`. Passwords,
  tokens and keys are never in it. Names of people are.

New fields can come at any time, so ignore those you don't know.

## Check where it came from

Requests are signed as in [Standard Webhooks](https://www.standardwebhooks.com/),
which has libraries for most languages. By hand:

1. Join the header `webhook-id`, a dot, the header `webhook-timestamp`, a
   dot, and the body exactly as it came.
2. Take the key without `whsec_`, decode it from base64, and compute the
   HMAC-SHA256 of that text with it.
3. In base64 and with `v1,` in front, it must be the header
   `webhook-signature`.
4. Refuse requests whose timestamp is more than 5 minutes off.

## When it fails

Answer with any 2xx status within 10 seconds. Redirects are not followed.

- **No answer, 408, 425, 429 or 5xx:** Sentinel tries again after 30
  seconds, 2, 10 and 30 minutes, then every hour, for a day. While the other
  system is away, later events wait for it.
- **Any other status:** it is not tried again.

An event can arrive twice, always with the same `webhook-id`, and not always
in order after a failure. **What was sent** shows every event with what came
back; click one for its JSON or to send it again. The log keeps 90 days
([How long data is kept](data-retention.md)). Turning a webhook off drops
what it still had to send.

## With the API

Everything here also works through the [API](api.md). This makes a webhook;
the answer holds its key:

```json
POST /api/v2/webhooks
{
  "name": "Automation",
  "url": "https://automation.example.org/in/sentinel",
  "events": ["problem.opened", "problem.closed"],
  "min_severity": "high",
  "headers": [{"name": "Authorization", "value": "Bearer ..."}]
}
```
