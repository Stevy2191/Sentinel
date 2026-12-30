# Getting around

Every page has the same frame: the page list on the left, and a bar along
the top.

## The page list

Pages are in groups: **Monitor** (what is happening), **Visualize**
(dashboards), **Configure** (what Sentinel watches and how), **Alerting**
(who hears about it), **Admin** (people and the server) and **Help**. A
group's name is large, with an icon; its pages are indented under it. The
icon of the group you are in is brighter. All groups are open. Click a group's
name to fold it; Sentinel remembers that for you. Menus inside a page, such as the one of **Network tools**, work the same way. You only see pages you are allowed to use; an administrator
can change your roles (see [Users and roles](users-and-roles.md)).

On a phone or a narrow window, open the page list with the **☰** button.

## On your phone's home screen

Open Sentinel in your phone's browser and choose **Add to Home screen** (in
the browser's menu; on an iPhone under **Share**). The icon opens Sentinel in
that browser. Android may put the browser's own small logo on its corner. An
icon you added earlier keeps its old picture: remove it and add it again.

## The top bar

- **← Back** is on every page that is not in the page list, such as a host
  or a port. It goes to the page you came from, as you left it: the same tab,
  filters and place in the list. It ends at a page of the page list, which
  has no Back button. If you opened a page straight from a link, such as one
  in an alert, it goes to the page above it: from a port to its host, from a
  host to the list of hosts.
- Next to it: the group and page you are on. The pages above it are links.
- **Search**: see below.
- **Live**: what you see keeps itself up to date (see
  [Lists and live updates](lists-and-live-updates.md#live-updates)).
- **?** opens the help article for the page you are on, beside the page, so
  you can follow it while you work. Type in it to search all of Help.
- Your name opens your menu: [your profile](your-profile.md), the theme, and **Sign out**.

## Search

Press **/** anywhere (or click the search box) and type part of a name, an
IP address, a label such as `rack:A1`, or a question. Sentinel looks
through:

- **Hosts**, with their state, by name, DNS name, address or label.
- **Services**, by their name or their host's.
- **Outside services**, by their name or address.
- **Folders**: opens the hosts in them.
- **Pages**, also under other names: "home" finds the Overview.
- **Help** articles, forgiving small typos.

Choose with the arrow keys and **Enter**, or click. **Esc** closes it. You
only find what you are allowed to see. **Ctrl K** (or **⌘ K**) works too,
also while you are typing in a form.

## Finding help

**Help > About** shows [which Sentinel this is](about-sentinel.md), and where to report a problem.

**Help > Help wiki** has every article, with search. Ask in your own words
("pause a host"); small typos are fine.

## Dark or light

Open your menu and pick **Dark** (the default), **Light** or **Follow my
computer**. The choice is yours alone; other people keep their own.

## Times

All times are in one time zone: the one you chose, or else the server's
(set on **All hosts**, see [Folders and sites](folders-and-sites.md)). Rest
the pointer on a time to see it in UTC and how long ago it was.

## Unsaved changes

If you leave a page with edits you have not saved, Sentinel asks first.
**Keep editing** takes you back with nothing lost.

## When something goes wrong

- **Could not load…**: the server had a problem or could not be reached.
  Press **Try again**. If it keeps happening, give your administrator the
  request number shown; it finds the matching lines in the server's log.
- **Not found**: it was deleted, the link is wrong, or it is at a site you
  do not have access to.
- **You do not have access to this**: ask an administrator for the role
  you need.
