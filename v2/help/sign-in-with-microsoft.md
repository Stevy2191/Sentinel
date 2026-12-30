# Sign in with Microsoft

People can sign in to Sentinel with their work account from Microsoft
Entra ID (Microsoft 365). It is optional: without it, nothing changes, and
[local accounts](local-accounts.md) keep working next to it.

Groups in Entra decide who gets in and what they may do. Someone in none of
the groups you list cannot sign in.

You need to be an Administrator in Sentinel and allowed to register
applications in Entra. Sentinel needs its web address in **Admin >
Settings**, over HTTPS (Microsoft accepts plain HTTP only for `localhost`),
and must be able to reach `login.microsoftonline.com`.

## 1. Register Sentinel at Microsoft

In the [Entra admin center](https://entra.microsoft.com), under **App
registrations**:

1. Choose **New registration**. Name it Sentinel and pick **Accounts in
   this organizational directory only**.
2. As the redirect URI, pick **Web** and paste the one from **Admin >
   Authentication** in Sentinel.
3. From the **Overview** page, copy the **Application (client) ID** and the
   **Directory (tenant) ID**.
4. Under **Certificates & secrets**, make a **client secret** and copy its
   **Value** (not its ID). Note when it expires: on that day the button
   stops working until you paste a new one into Sentinel.
5. Under **Token configuration**, choose **Add groups claim** and pick
   **Security groups** for the **ID** token. If people are in more than
   200 groups, pick **Groups assigned to the application** and assign the
   groups to Sentinel under **Enterprise applications** (groups inside
   those groups then do not count).
6. Also under **Token configuration**, choose **Add optional claim**, then
   **ID**, and add `amr`, so that Microsoft tells Sentinel when it asked for a
   second step. If it is not in that list, open **Manifest** and add
   `{ "name": "amr", "essential": false }` to `idToken` under
   `optionalClaims`.
8. Do you also use [Active Directory](active-directory.md#together-with-sign-in-with-microsoft)
   in Sentinel? Add `onprem_sid` too, so that someone who uses both is one person.

## 2. Set it up in Sentinel

In **Admin > Authentication**, under **Sign in with Microsoft**:

1. Paste the tenant ID, the client ID and the client secret, and **Save**.
2. Under **Who gets in**, choose **Add group**. Give it a name, paste the
   group's **Object ID** from Entra, and pick the roles and sites its
   members get. The object ID of one person works too.
3. Choose **Test sign-in**. You sign in at Microsoft, and Sentinel shows
   what it would do with that account, and what is still missing at
   Microsoft. Nothing changes and you stay signed in as you are.
4. When the test is right, turn on **Show the button on the sign-in page**
   and **Save**.

**Keep at least one local Administrator.** Sentinel refuses to remove the
last one, so that you can still get in when Microsoft is down or the client
secret has expired.

## What people may do

- **Roles and sites come from the groups alone**, and are brought up to
  date at every sign-in. You cannot change them on the person.
- **In several groups, people get the roles of all of them, in the sites
  of all of them.** One group without a limit means every site. Someone
  who is an *Operator* through HQ and a *Viewer* through Annex is an
  Operator in both, so make the groups with that in mind.
- A change to a group here applies to its members at once. A change to who
  is in it at Microsoft applies at the next sign-in, 12 hours later at
  most.
- The account in Sentinel is made at the first sign-in. It belongs to that
  person at Microsoft for good: a new name or email address changes
  nothing, and someone who later gets the same address does not get the
  account.
- If a local account already has the same user name, the sign-in is
  refused. Delete the local account, or keep using it.

People who also have an account from [Active Directory](active-directory.md) get their
roles and sites from their groups there instead.

## Second step

When Microsoft says it asked for a second step, Sentinel does not ask
again. When it does not say so, Sentinel asks for its own, as for a local
account.

If your organization requires one from everybody but Microsoft does not
tell, turn on **Microsoft always asks for a second step**. Do that only if
it is true: Sentinel then believes it without checking.

## Staying signed in

A Microsoft sign-in lasts 12 hours, or shorter with the idle timeout, so
that someone who left your organization is out by the next day. To put
someone out at once, turn their account off in **Admin > Users and roles**;
they cannot come back in through Microsoft either.

Their [API tokens](api-tokens.md) stop working when they have not signed in
for 30 days, and work again after they do. For a script that has to run for
years, use a local account.

## Messages and what they mean

| Message | What to do |
| --- | --- |
| **AADSTS50011**, redirect URI does not match | Copy the redirect URI from Sentinel again. It has to be the same to the letter, and of the type **Web** |
| **AADSTS7000215**, invalid client secret | You copied the secret's ID, or it was replaced. Make a new one and paste its **Value** |
| **AADSTS7000222**, the secret has expired | Make a new secret at Microsoft and paste it into Sentinel |
| You are in none of the groups | The person is in no group listed in Sentinel. **Test sign-in** shows the group IDs Microsoft sent |
| In more groups than Microsoft lists | Choose **Groups assigned to the application** in step 5 |
| Sentinel still asks for a code | Microsoft did not say that it asked for one. See step 6 |
| The sign-in took too long | Come back within 15 minutes, in the same browser |

Every try is in the [audit log](audit-log.md), with the reason.
