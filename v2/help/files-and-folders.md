# Watch a file or folder

Is last night's backup there? Is a folder filling up? A server with the
[agent](install-the-agent.md) can look at it. Sentinel sees names, sizes and times, and never
what is in the files.

## Add the check

1. Open the server under **Monitor > Hosts**, and choose **Services**, then **Add a check**.
2. Type the whole path on the server, as in the table below, and give the check a name.
3. Choose **Look now**. The agent looks at once, and you see what is there.
4. Turn on what you want a warning for, and choose **Add check**.

| You type | Sentinel looks at |
| --- | --- |
| `/srv/backup/orders.dump` | This one file |
| `/srv/backup/*.dump` | The files in this folder with such a name. `*` is anything, `?` is one character |
| `/srv/backup` or `D:\Backup` | Every file in the folder, and in the folders inside it |

`*` and `?` work only in the last part. A folder on another server, such as
`\\files\backup`, cannot be used: watch it on the server that has it.

## When it is a problem

| What | State |
| --- | --- |
| It is not there, or no file has such a name | Critical |
| The newest file is older than you said | Warning |
| The newest file is smaller than you said | Warning |
| All files together are larger than you said | Warning |
| There are more files than you said | Warning |
| The agent may not look, or the disk gives no answer | Unknown |

For a backup that runs each night, 26 hours is a good age: it leaves two hours for a slow night.
Add a smallest size too, because a backup that failed often leaves an empty file.

The agent looks about once a minute, and less often at folders that take long to read.

## "The agent may not look there"

The agent has an account of its own with few rights. Give it the right to read the folder.

On Linux, for the folder and all in it, now and later:

```
sudo setfacl -R -m u:sentinel-agent:rX /srv/backup
sudo setfacl -R -d -m u:sentinel-agent:rX /srv/backup
```

It must be able to go through the folders above it too: `sudo setfacl -m u:sentinel-agent:x /srv`.

On Windows, in PowerShell as administrator:

```
icacls "D:\Backup" /grant "NT SERVICE\SentinelAgent:(OI)(CI)RX"
```

With this right the agent could also read the files. It does not, and Sentinel has no way
to ask for it.

## Good to know

- `/tmp` and `/var/tmp` are different for the agent than for you: Linux gives it empty ones of its own.
- Links inside a folder are not followed. The path itself may be a link.
- It counts up to 100,000 files, for 20 seconds. With more, the check says "At least", and the age and
  size of the newest file are not judged, because a newer one may be among the rest.
- A server can have 50 of these checks.
- "It may be older than this check" means that the agent needs an [update](agents.md).
