# The page of a port

Everything about one port of a switch, router or firewall. Open it by clicking
a port: in the **Interfaces** tab of the host, on its front panel, or under
**Busiest ports** and **Neighbors**.

At the top is what goes through it now, in bits per second and in percent of
its speed, and how many packets are lost to errors and discards.

## Traffic

Choose how far back to look, up to a year, or drag across the graph to look
closer. **Show** changes what is drawn:

| Choice | What it is |
| --- | --- |
| **Bits per second** | What came in and went out |
| **Percent of its speed** | The same, compared with the speed the port has now |
| **Errors and discards** | Packets that arrived broken, and packets the device had to drop. Errors often mean a bad cable or optic, discards a port that is too busy |
| **Packets per second** | Normal, multicast and broadcast packets, for ports that are read often |

Uplinks, internet ports, servers and every port with alerts are read each time
the host is checked. All other ports are read every 5 minutes.

## By month

| Column | What it is |
| --- | --- |
| **95th in**, **95th out** | 95 percent of the time, the 5-minute average was at or below this. Many internet providers bill by the higher of the two |
| **Total in**, **Total out** | How much went through, counted in thousands as providers do: 1 GB is 1,000 MB |
| **Measured** | How much of the month Sentinel measured. The totals are those of that time, so with 90% the real total is higher |

Sentinel keeps this for the last 12 months. A month begins at midnight in the
time zone of the host, which its folder or site can set (see
[Folders and sites](folders-and-sites.md)). Your provider may use another time
zone or count a little differently, so expect small differences to a bill.

**Several ports together**, such as two internet lines on one contract: in the
**Interfaces** tab, tick up to 12 ports and choose **Traffic by month**. They
are added up for every 5 minutes before the 95th percentile is taken. A bundle
already counts what its ports carry, so ports in a bundle you ticked are left
out.

## Role and alerts

**Role** is what the port is for. Sentinel works it out from what is connected
and says why. Choose another there if it is wrong.

**Alerts** says whether you are told when the port is in trouble. **Turn on**
adds a check for it. Its thresholds, and where each one comes from, then show
on this page too. For a port in a bundle, the check of the bundle speaks.
