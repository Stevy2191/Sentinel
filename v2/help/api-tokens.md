# API tokens

An **API token** lets a script use the [Sentinel API](api.md) as you. Make
one for each script, so you can see what each one does and revoke one
without breaking the others.

## Making a token

On your **API tokens** page, choose **New token**, then:

- **Name:** what it is for, such as `backup script`.
- **Scope:** what it may do (below).
- **Expires in:** 1 to 365 days (90 if you do not choose). Every token
  expires; make a new one before then.

Sentinel asks you to confirm with your second step first, then shows the
token **once**. Copy it into your script's secret store right away:
Sentinel keeps only a fingerprint (hash) of it and cannot show it again.
Tokens start with `sntl_`, so secret scanners can spot one pasted
somewhere it should not be.

You can have up to 25 working tokens.

## Scopes

| Scope | The token can |
| --- | --- |
| **Read** (default) | Read what you can read. No changes of any kind |
| **Write** | Do what you can do, except managing users, changing server settings and reading the audit log |
| **Admin** | Do everything you can do |

A token **never does more than you can do now**. It works only in the
sites you can see, and if your role changes, your tokens change with it at
once. If your account is disabled, your tokens stop working; if you must
choose a new password, they wait until you have.

Some actions always need a person: making tokens, and the changes that ask
for your second step again (such as changing someone's role). Tokens are
refused for those, whatever their scope.

## Using a token

Send it in the `Authorization` header:

```bash
curl -H "Authorization: Bearer sntl_..." https://monitor.example.org/api/v2/hosts
```

A missing, wrong, expired or revoked token gets `401 unauthorized`; a
token without the right scope or permission gets `403 forbidden`.

## Keeping track

The list shows each token's name, its first characters, scope, expiry, and
when and from where it was last used (updated at most once a minute).
Expired tokens stay listed for 30 days, so you can see why a script
stopped. **Revoke** stops a token at once. A script can also revoke its own
token (`DELETE /api/v2/tokens/{id}`).

Administrators see everyone's tokens and can revoke any of them. Making and
revoking tokens is recorded in the [audit log](audit-log.md), and changes a
script makes are recorded as that token (for example `noc (token backup
script)`).
