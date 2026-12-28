# Changes that wait for review

Code: `crate::api::changes`, `sentinel_store::pending_changes`, migration
0062, web `web/src/pending/`. Tests: `crates/sentinel-server/tests/changes.rs`,
`web/e2e/config.last.spec.ts`. Help: `pending-changes.md`.

## Leaving a change

There is no separate API to leave one. Send the usual request with
`x-sentinel-review: 1`. The handler checks permissions, then calls

```rust
hold(&state, &user, || Op::DeleteRule { id }).await?;
```

`hold` returns `Ok` when the change should just be made. Otherwise it tries
the change out, so that a wrong field is refused now, stores it, and returns
`ApiError::Held`, which is a **202 with `{"held": id}`** and not an error.
With the setting `changes.review_all` it holds every call, with or without
the header. A change that changes nothing never waits.

In the web app `api(…, 'now')` or `api(…, 'later')` sends the header. For
every 202 the client dispatches `sentinel:held` on `window` and throws a
`HeldError`: open dialogs close (`Modal` listens), and the review opens
(`now`) or a note shows (`later`). `FormError` says it on pages that are not
a dialog. So a new form needs nothing to work with "review every change".

## What is stored

An `Op`: the request as data, in JSON, **sealed** with the key ring because
it can hold a channel's token. When it is decided the content is deleted;
who left it, who decided and when stay for a year. The kind of who left it
is an `ActorKind`, so an assistant can be one later. An `Op` that waits must
stay readable after an update: add fields with `#[serde(default)]`, and do
not rename variants.

## Preview and activation

`run` does the changes in the order they were left, inside one transaction,
each in a savepoint and as the person who looks. The preview rolls it back.

- What a change does is what it **wrote into the audit log** in the trial,
  in the shape of `/api/v2/audit`, so the web app has the words already.
  `mark` writes an entry first: from then on the log's lock is held, and
  every later entry is the trial's own.
- Which hosts get other settings is worked out with `rules::Evaluator`
  before and after.
- `locks::configuration` (`sentinel-store`) takes the locks of folders, tags, host groups, rules
  and alerting before the first change, in the order everyone else takes
  them. Without it two transactions could wait for each other.
- `based_on` is a fingerprint of the configuration, the picked changes, and
  the hosts of bulk edits. It holds no ids that a trial makes up, since
  those differ each time. Activation answers 409 when it differs, or when
  one change cannot be done.

`Op::may` repeats the permission check of the handler, for whoever
activates. Tokens can leave changes, never activate them, or "review every
change" would mean nothing. What a token left, and changes of alert
channels, need a second step of the last 5 minutes.

## Making something else wait

1. Add a variant to `Op`, with its permission in `may` and its function in
   `run`. The function has to work on a connection it is given (`…_in`).
2. Call `hold` in the handler after the permission checks.
3. If it changes anything the fingerprint does not see, add that to
   `fingerprint`.

Browser tests that go back to a version or activate everything are
`e2e/*.last.spec.ts`: they run after all others, one by one.
