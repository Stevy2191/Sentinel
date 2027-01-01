# Reports (developer notes, P5-H1 to H4, I7)

Reports about an incident or a period, put together by people, made on a
schedule, as a page, PDF and Word. Help: `reports.md`, `incident-reports.md`.

## From facts to paper

1. `reports/facts.rs` reads what the parts that are on need
   (`sentinel_store::reports`, `uptime::between`, graphs).
2. `reports/period.rs` and `reports/incident.rs` turn that into a
   `sentinel_report::Document`. They are pure and hold all rules of counting.
   Every time is written out here, in the report's time zone (`time.rs`).
3. The browser draws the `Document` (`web/src/reports/PaperSheet.tsx`), Typst
   sets it as PDF (`report.typ`), `docx.rs` writes it as Word. Charts in Word
   are pictures of the same Typst drawing. Typst runs inside this process
   with no files, packages or network: `Desk` gives it the template, the data
   as JSON and the logo, and nothing in the data is read as markup.
   Keep bibliographies out of the template: `deny.toml` lets two warnings
   about what reads them through, and a test checks it.

`cargo run -p sentinel-report --example make -- report.json report.pdf` (or
`.docx`) is for work on the template.

## How it counts

The rules are in `help/reports.md`, "How it counts". Behind them:

- Problems with a `root_id` are never incidents; `problem_hosts` keeps the
  names of deleted hosts, so an outage does not vanish with its switch.
- Hosts cut off come from `parents_now` with an `UNREACHABLE` state in the
  time of the problem, and from symptoms of it.
- Folders, groups or tags that are chosen but gone match nothing. A report
  must never cover more than was chosen.

## What an incident report says

`reports/story.rs` writes the summary, the lines of the timeline and the
cause; `reports/facts.rs` (`hints`) reads what it needs for that.

- `reading.rs` reads the value and the limit back out of what the check said
  (`9 %, WARN at 10 % or less`). Problems keep those words in
  `problem_events`, so the report shows the limit that went then. When a check
  says it in other words, add them to its tests there.
- The chart takes the value of the check itself (`status::check_series`,
  `candidates`). If there is none, there is no chart: a ping time next to an
  empty cartridge only misleads. Values that change over days (`is_slow`) get
  days before the incident instead of hours.
- `signs` gives two lists, what was seen and what is likely. Something goes
  into the first only if Sentinel has it in its data. Leaders read these
  reports, so a guess never stands there as a fact, and a cause that a person
  chose takes all guesses away.

## What people change

`reports/changes.rs` puts it over the finished `Document`. `reports.words`
has the text of a whole part under its id, and one place under
`part/row/column` (`0`, `1`, …; `0n` is the small line there). Parts have
`without` (keys of rows left out) and `added` (rows people wrote). A key says
what the row is about, never its place, so changes stay put while a draft
keeps up with the facts. Parts of a period report name rows by what is in
them.

## Draft, final, versions

A draft is worked out every time it is opened; only its title, parts and
words are kept (`reports.basis`, `reports.words`). **Make final** stores the
`Document` (`reports.paper`) without parts that say nothing; from then on it
is read from there. **Correct it** moves it to `report_versions`.

Words that nobody wrote are written by Sentinel. An empty text that a person
saved is a choice and stays empty.

## Who sees what

`reports.folders` is what a report is about; `NULL` is everything. People see
a report when their scope covers all of it, otherwise it does not exist for
them. A draft checks the folders it has now. Saving, sending and making
final need a session: they can send facts to addresses outside.

Someone limited to sites who saves a report without folders gets their own
sites filled in (`settle_folders`).

## Schedule and email

`reports/send.rs` looks twice a minute. One transaction takes the setup
(`FOR UPDATE SKIP LOCKED`), makes the report, queues its emails and sets the
next time. A missed run is made once, for the time it should have run at.
`report_mails` is the queue: claimed with a lease, tried again after
1, 5, 30 minutes, 2 and 6 hours. People who may not see the report are left
out when it is queued.

With **Let me finish it first** the report is a draft with `send_after`; an
email without files tells the owner, and **Make final** queues the others.
A correction never goes out by itself.

## A new part

Its key in `setup.rs` (`OF_PERIOD`, `OF_INCIDENT` or `SHARED`), its branch in
`part` of `period.rs` or `incident.rs` (there with the keys of its rows), its line in `web/src/reports/parts.ts`,
and the tables in Help. A new kind of `Block` needs `PaperBlock.tsx`,
`report.typ` and `docx.rs`.

Tests: `reports/tests.rs` (counting), `tests/reports.rs` (the API, schedule
and a stand-in mail server), `web/e2e/reports.changes.spec.ts`.
