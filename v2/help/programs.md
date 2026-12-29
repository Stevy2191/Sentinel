# Watch a program

Does it still run? Does it slowly take all the memory? A server with the
[agent](install-the-agent.md) can count programs by name. If the program is a service of the
system, watch the [service](server-checks.md) instead: the system knows why one failed.

## Add the check

1. Open the server under **Monitor > Hosts**, and choose **Services**, then **Add a check**.
2. Choose **Program**, and type its name. The agent offers what runs now, and says how many there are.
3. Turn on what you want a warning for, and choose **Add check**.

| You type | Sentinel counts |
| --- | --- |
| `nginx` | Every program with exactly this name |
| `php-fpm*` | Every program whose name begins so. `*` is anything, `?` is one character |
| `sqlservr.exe` or `sqlservr` | The same on Windows, where capital letters do not matter |

On Linux it is the name that `ps -e` shows, on Windows the one in the tab **Details** of the Task Manager.
Linux keeps only the first 15 characters of a name. You can type the whole name; one that begins with
the same 15 counts too. A program in a container counts like any other.

## When it is a problem

| What | State |
| --- | --- |
| It does not run | Critical |
| Fewer or more run than you said | Warning |
| Together they use more of the CPU than you said | Warning |
| Together they use more memory than you said | Warning |
| The agent does not count it | Unknown |

100 % of the CPU is all cores together. Memory is what belongs to the programs alone, so it is less than
some tools show.

The check has graphs of the number, the CPU and the memory.

## Many programs with the same name

Programs in Java, Python or Node.js are often all called `java`, `python3` or `node`. The name does not
tell them apart, and Sentinel does not read command lines, because they may have passwords in them.
Watch the service that starts the program, its [open port](server-checks.md#open-ports), or
a [file](files-and-folders.md) that it writes.

## "The agent does not count this program"

- The agent is older than this check. Update it, see [install the agent](install-the-agent.md).
- The system hides programs from other accounts (`hidepid` on Linux).
