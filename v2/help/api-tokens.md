# API tokens

An **API token** lets a script use the [Sentinel API](api.md) as you. Make
one for each script, so you can see what each one does and revoke one
without breaking the others.

## Making a token

Open [Your profile](your-profile.md) from your name at the top right. Under
**API tokens**, choose **+ New token**, then:

- **Name:** what it is for, such as `backup script`.
- **What it may do** (below).
- **Works for:** 7 days to a year (90 days if you do not choose). Every
  token expires; make a new one before then. The list says so when one has
  two weeks or less left.

Sentinel shows the token **once**. Copy it into your script's secret store right away:
Sentinel keeps only a fingerprint (hash) of it and cannot show it again.
Tokens start with `sntl_`, so secret scanners can spot one pasted
somewhere it should not be.

You can have up to 25 working tokens.

**Not there?** Tokens need the **Use the API** permission. Administrators
have it; anyone else gets it from a role an administrator makes for that,
see [Users, roles and sites](users-and-roles.md). It can go with a role that
only looks: such a token reads, and changes nothing.

## What a token may do

| Choice | The token can |
| --- | --- |
| **Read** (`read`, default) | Read what you can read. No changes of any kind |
| **Read and change** (`write`) | Do what you can do, except managing users, changing server settings, reading the audit log, and seeing secrets in configurations or who watches what on media servers |
| **AI assistant** (`assistant`) | Connect an [AI assistant](ai-assistants.md), and nothing else: it looks, tests and proposes changes that wait for your yes |
| **Everything** (`admin`) | Do everything you can do |

A token **never does more than you can do now**. It works only in the
sites you can see, and if your role changes, your tokens change with it at
once. Without **Use the API**, your tokens stop working, reading included,
until a role gives it back. If your account is disabled, your tokens stop working; if you must
choose a new password, they wait until you have.

If you sign in with Microsoft, your tokens also stop when you have not
signed in for 30 days, until you do again. If your account comes from Active
Directory, they stop when it is turned off there, and when Active Directory could not
be asked for 24 hours.

Some actions always need a person: making tokens, and changing accounts,
roles, settings, stored passwords and alert channels, for example. Tokens are
refused for those, whatever their scope.

## Using a token

Send it in the `Authorization` header:

```bash
curl -H "Authorization: Bearer sntl_..." https://monitor.example.org/api/v2/hosts
```

A missing, wrong, expired or revoked token gets `401 unauthorized`; a
token without the right scope or permission, or whose owner may not use
the API, gets `403 forbidden`.

## Keeping track

The list shows each token's name, its first characters, scope, expiry, and
when and from where it was last used (updated at most once a minute).
Expired tokens stay listed for 30 days, so you can see why a script
stopped. **Revoke** stops a token at once. A script can also revoke its own
token (`DELETE /api/v2/tokens/{id}`).

Administrators see everyone's tokens in **Admin > API tokens** and can
revoke any of them. No one else sees that page. Making and
revoking tokens is recorded in the [audit log](audit-log.md), and changes a
script makes are recorded as that token (for example `noc (token backup
script)`).
