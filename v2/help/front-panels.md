# Front panels

The **Overview** of a switch or router shows its front, with every port as it
is now. Point at a port for its speed and traffic, and click it for
[its own page](ports.md).

## Two views

| View | What you see |
| --- | --- |
| Realistic | A drawing of the device. Sentinel has one for some Ubiquiti and Cisco models |
| Simple | Numbered boxes, for every other device and on small screens |

**Simple view** and **Realistic view** at the top right switch between them.
Your browser remembers the choice.

## What the lights mean

| Simple view | Realistic view | Means |
| --- | --- | --- |
| Green | Green, or white from 10 Gb/s on | Up |
| Yellow | Yellow | Up, with errors or nearly full |
| Gray | Dark | Down |
| Dashed, crossed out | Dark | Turned off on the device |

In the realistic view a port with traffic blinks, and faster when it is more
than half full. All lights are dark when the device does not answer or its
last reading is too old.

## Put the layout right

A device does not say where its ports are, so Sentinel works it out from
their names. If the simple view does not look like your device:

1. Choose **Fix layout**. It needs the permission to change settings.
2. List the groups of ports from left to right: the first and last number, the
   type, and how the rows are numbered.
3. Check the picture below the groups and choose **Save**.

This counts for every device of the same model. **Use Sentinel's own layout**
takes it back.

There is no **Fix layout** when the numbers of the ports repeat, or when the
device does not say its model.

A stack shows each of its switches. Modules that slide into the device are
shown at the end, by the number of their slot.
