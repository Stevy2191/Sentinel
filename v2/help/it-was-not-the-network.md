# How to explain to leadership that it wasn't the network

It was not the network. You know it, the switch knows it. Now you need to say
it in a meeting.

## Before the meeting

1. Check that it was not the network. This step is not a joke.
2. Open the host's page, then **Graphs**, and pick the time it happened.
3. Look at **Latency** and at the errors on the port for the same time. A flat
   line is worth a thousand words.
4. Check DNS. Then check DNS again.

## Words that work

| What you want to say | What you say |
| --- | --- |
| It wasn't the network. | The network carried every packet it was given. |
| It was DNS. | A naming service did not name. |
| Somebody unplugged it. | We found an opportunity in physical access. |
| The application is slow. | The network delivered the question in 2 ms. The answer took 40 seconds to think of. |
| I told you so in March. | This is in line with our earlier recommendation. |

## If it was the network

It happens to the best of us. Say so, say what fixed it, and write it on the
problem as a comment. Then bring donuts.

There is [more like this](easter-eggs.md).
