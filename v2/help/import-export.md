# Export and import the configuration

A file takes folders, rules, alert actions and more from one Sentinel to
another, for example from a test install to the real one. Only
administrators can do this.

## Export

1. Open **Admin > Earlier versions** and press **Export**.
2. Clear the boxes of what you do not want in the file.
3. Press **Download**.

What a rule or action refers to comes along: its tag groups, host groups
and time periods.

The file is text in the JSON format, so you can read it, compare it or keep
it with other files. Everything in it is called by its name. Alert actions
can have the user names of people in them.

## Import

1. Open **Admin > Earlier versions** and press **Import**.
2. Choose the file. Sentinel tries it out and shows everything that would
   change, and how many hosts each new rule matches. Nothing has changed
   yet.
3. Press **Import** and confirm with your second step.

An import adds and changes, and never removes anything:

- What has the same name is changed. Where the file says nothing, what is
  here stays.
- New rules go below the rules that are here, so yours are used first.
- Importing the same file again changes nothing.

You can also import a version you downloaded under **Earlier versions**. To
undo an import, go back to the version before it: see
[Earlier versions](earlier-versions.md).

## What is not in a file

- Passwords and other secrets
- Credentials and alert channels. Add them by hand first, with the same
  names: folders and alert actions find them by name.
- Hosts, people and dashboards

What an import cannot do is listed under **What is left out**, with the
reason. Add what is missing, then import the file again.
