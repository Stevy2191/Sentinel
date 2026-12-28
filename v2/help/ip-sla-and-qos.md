# IP SLA and QoS

A Cisco switch or router can tell two things that Sentinel cannot measure from outside.
Each has a tab of its own on the page of the device, once there is something to show:

- **IP SLA**: the device itself pings, connects or sends test calls to somewhere, all
  the time. That tells how the line between *it* and there is, and not the one from
  Sentinel.
- **QoS**: how much goes through each class of traffic on a port, and how much of it is
  dropped.

Sentinel reads both over [SNMP](device-profiles.md) and changes nothing on the device.

## IP SLA

You set the operations up on the device, for example a ping to the annex and test calls
to a router that answers them (`ip sla responder`). Give each a **tag**: Sentinel uses it
as its name.

| Column | Means |
| --- | --- |
| **State** | How the last run went, as the device says it |
| **Operation** | Its tag, or its number when it has none. Below it what it does, and how often |
| **To** | The address or web page it goes to |
| **Time** | How long the answer took |
| **Jitter** | How much that varies. Calls sound bad from about 30 ms |
| **Lost** | Packets that did not come back |
| **Call quality** | The MOS, from 1 (bad) to 5. Above 4 is a good call. Only for jitter operations with a codec |
| **Time, 24 hours** | The answer times of the last day |

| State | Means |
| --- | --- |
| ✓ **OK** | It was answered in time |
| ▲ **Warning** | The line below says why. **Over its threshold**: it was answered, but slower than the threshold set on the device |
| ✕ **Failed** | The line below says why, such as **No answer in time** |
| **Not running** | It was never started, or its time is over. Start it with `ip sla schedule` |

## QoS

Each line is a class of a policy that is on a port, for traffic that goes **out** or comes
**in**. A class within another shows as **shaped / voice**.

- **Now** is all that wanted to go through the class, with what was dropped.
- **Dropped** is the part of it that the switch threw away since the last reading.

Drops in **class-default** on a full line are what QoS is for. Drops in the class of your
calls are not: the class gets too little, or more is put in it than was planned.

**Only what drops traffic now** leaves out the rest. Sentinel reads up to 200 classes of a
device, those for traffic going out first, as that is where a port gets full. A line above
the list says when there are more.

## Be told

Nobody is told about either until you click **Off** in the column **Alerts**, as only you
know which ones matter. That makes a [service](services.md) of the device:

- an operation is critical when it fails, and a warning over its threshold;
- a class is a warning when 1% is dropped for 15 minutes, and critical at 5%. Change that
  in the settings of the service.

## There is no such tab

- It shows up a few minutes after SNMP is set up, and up to ten minutes after you added
  the first operation or policy.
- The SNMP user on the device may be limited to a view that leaves this out.
- Some Catalyst switches count their QoS in hardware and do not tell it over SNMP, or
  tell only zeros. `show policy-map interface` on the switch shows what it knows.
- Sentinel does not read this from other makes yet.
