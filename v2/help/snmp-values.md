# Check a single SNMP value

Most of what a device says over SNMP is read [by itself](add-a-device.md).
When you want one more value, such as a room sensor's temperature or the
text a machine shows as its state, add it as a check of its own.

## Add it

1. Open the host and press **Add service**, then **SNMP value**.
2. Give it a name and the value's **OID**, such as `1.3.6.1.2.1.1.3.0`.
   A name works too, such as `sysUpTime.0`, when its MIB file is in
   Sentinel.
3. Say when it is a problem, or leave that empty to only see the value:
   - **A number:** warning and critical from a value up, from a value down,
     or both. "From 70 up" includes 70.
   - **A text:** what the value must contain, be, or not be. It is critical
     when it is not.
4. For a text, **What it means when it is not** says it in plain words, such
   as `The line is down`. That becomes the title of the problem, in alerts and
   reports too. What you write after the first sentence shows below the title.

The host needs an SNMP [credential](credentials.md). Sentinel adds the check
**SNMP answers** with the first value, so a device that stops answering is
one problem, not one for each value.

A number is kept as a graph. A text shows in the check's result.

## Under Advanced

| Setting | What it does |
|---|---|
| Multiply by | Devices often leave out the decimal point: `0.1` turns 235 into 23.5. The limits are for the number after this |
| It is a counter | Shows how much the value goes up per second. The first number comes with the second check |

## When it says UNKNOWN

- **"The device has no value at …"**: the OID is not there on this model or
  version. For one value of a table, the number of its row must be at the
  end, such as `.3` for the third port.
- **"… which is not a number"**: remove the limits and say which text is
  good instead.

Sentinel does not read places where devices keep passwords.
