# Your own articles and runbooks

Write down what only your team knows, such as whom to call when the fiber
is cut. Your articles are in the **Help wiki** under **Your own**, and
search finds them like any other. They stay in this Sentinel and are part
of its database, so a database backup has them too.

An article that says what to do when something fails is a **runbook**. A
problem links to it, so whoever takes the problem has the steps at hand.

## Write an article

1. Open the **Help wiki** and choose **Write one** beside **Your own**.
2. Give it a title and write the text. **Preview** shows how it will look.
3. Choose **Save**.

The text is Markdown:

| Type | For |
| --- | --- |
| `## Before you go` | A heading |
| `1. Call the carrier` | A numbered step |
| `- Spare fiber` | A list |
| `**Do not unplug it**` | Bold |
| `[Status page](https://example.org)` | A link |
| `[Problems](problems.md)` | A link to a Help article, by its name in the address |

For a picture, paste it, drop it in, or choose **Add a picture**. PNG,
JPEG, GIF and WebP work, up to 5 MB each and 200 MB in all.

**Edit** and **Delete** are on the article itself. A deleted article is
gone for good. One that a host, folder, rule or service still uses cannot
be deleted.

Do not write passwords in an article. Everyone who can sign in can read
it, also people who are limited to a site.

## Link it to problems

| For | Where |
| --- | --- |
| One service | **Runbook** on the [service's page](service-page.md) |
| One host | The **Runbook** setting on the host |
| A folder or site | The **Runbook** setting in [Folders and sites](folders-and-sites.md) |
| Many hosts, by tag or label | A rule in the **Runbook** rule set of [Thresholds and settings](thresholds-and-settings.md) |

The nearest one is used: the service's own first, then the host's, a
rule's, and the folder's. [The problem's page](problem-page.md) shows it
under **What happened**.

## Who can write

Writing, changing and deleting articles needs the **Manage settings** permission.
Choosing a runbook for a host or service needs **Edit inventory**. Every
change is in the [audit log](audit-log.md).
