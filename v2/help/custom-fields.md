# Custom fields

Write down what you need to know about a host, such as its asset tag or when
its warranty ends. A date can remind you before it comes.

Sentinel starts with four fields: **Asset tag**, **Owner**, **Purchased** and
**Warranty ends**. Change or delete them, or add your own, under
**Configure > Tags and labels > Custom fields**.

## Fill them in

Open the host and choose **Change** beside **Custom fields**. You need the
right to edit that host. The search box on the Hosts page finds hosts by what
is filled in, and **View > Export CSV** includes it.

## Add or change a field

Choose **+ Field**, or **Edit** beside one. You need the **Manage settings**
permission.

| Setting | What it does |
| --- | --- |
| **Holds** | Text, one of a list, or a date. This cannot be changed later. |
| **Shown on** | All hosts, only devices and servers, or only websites and domains. |
| **Choices** | For one of a list. Renaming a choice renames it on every host. A choice that a host still has cannot be removed. |
| **Remind before this date** | See below. |

Deleting a field deletes what is filled in on every host.

## Reminders

With **Remind before this date**, every host with a date gets a check with the
name of the field. It turns **Warning** and later **High** as many days before
the date as you set (at first 60 and 14), and stays High after the date. It works like any other
problem: it shows on **Problems**, [actions](alerts.md) tell people about it,
and you can acknowledge it.

When you have renewed the warranty, enter the new date and the problem closes.
To stop reminding for one host, empty the date, or pause the check on its page.
The check follows the field, so it cannot be edited or deleted itself.

A copy made with **Clone** starts with empty fields.

For scripts: `/api/v2/custom-fields` and `/api/v2/hosts/{id}/custom-fields`,
see [the API](api.md).
