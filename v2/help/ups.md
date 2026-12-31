# UPSes

Add a UPS by the address of its network card: **Monitor > Hosts > Add host > UPS**. The
card needs SNMP turned on, and Sentinel a [credential](credentials.md) for it.
Sentinel then offers what the UPS tells, with the useful things chosen already.

| Check | A problem when |
| --- | --- |
| **Power** | It runs on battery, on bypass, or gives no power |
| **Battery** | The UPS says it is low or empty |
| **Battery charge** | 50 % or less, critical at 25 % |
| **Battery minutes left** | 5 or less, critical at 2 |
| **Battery temperature** | 40 °C or more for 10 minutes, critical at 50 °C |
| **UPS temperature** (Tripp Lite) | 50 °C or more for 10 minutes, critical at 60 °C |
| **Load** | 80 % or more for 5 minutes, critical at 95 % |
| **Self-test** | The last one failed |
| **Battery pack**, **Battery care**, **Battery replacement** | The battery is weak or has to be replaced. Which one there is depends on the maker |

While it runs on battery, **Power** says how much charge and how many minutes are
left. **Battery time left** at the top of its page is the UPS's own estimate; below it is
the shortest of the last 24 hours. Input and output voltage are kept as graphs, without a check.

It works with any UPS that knows the standard way of telling (UPS-MIB). For Tripp
Lite, Eaton and APC Sentinel also reads what only they tell.

## Change when it is a problem

Under **Configure > Thresholds and settings**, the rule set **UPSes: battery and
load** has the levels for charge, minutes and load. The temperature is in
**Processor, memory, storage and sensors**. For one UPS only, open the check and
choose **Edit**. See [Thresholds and settings](thresholds-and-settings.md).

## A UPS that was added before

Open its page and choose **Watch more**. New checks are listed there once Sentinel
knows them.

## Try it

Do not pull the plug to see if it works. Most UPSes have a self-test in their own
web page, and that shows here too.
