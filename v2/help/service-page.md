# A service's page

Click a service's name in any list to open its page. The top line shows its
state, the host it is on, what kind of check it is, and since when it is in
this state.

- **Last result**: what the check said, in full.
- **Graphs**: what it measured over the last hour, 24 hours, 7 days or 30
  days. Move the pointer over a graph to read a value. Dashed lines show
  where the check turns to warning or critical. If a line is missing, the
  limit is far from the values; the table below has it.
- **Thresholds and where they come from**: every value the check decides
  with. **Set on this service** means someone chose it here; **Default**
  means nobody did. How often it runs comes from the host, a rule or a
  folder; see [Thresholds and settings](thresholds-and-settings.md).
- **Depends on**: services it cannot work without, such as its database. See
  [One outage, one alert](one-outage-one-alert.md).
- **Runbook**: the article that says what to do when it fails. See [Your own
  articles](your-own-articles.md).
- **State changes** and **Problems**: its past.

## Add a service

On the host's page press **Add service**, pick what to check, and fill in
the form. Empty boxes take the default shown in gray. Rarely needed
settings are under **Advanced**.

For a **Push** check, Sentinel shows the address your job has to call. It is
shown only once, so copy it right away. See [Push checks](push-checks.md).

## Change it

- **Edit** changes its name, settings and thresholds. What a service checks
  (its kind) cannot change; add a new one instead.
- **Check now** runs all checks of the host.
- **Pause** or **Disable** stops only this check. **Turn on** starts it again.
- **New push URL** (push checks) replaces the address if it was lost or
  leaked.
- **Delete** removes it with its graphs.

Editing needs the **Edit inventory** permission, Check now needs **Work on
problems**. See also [Services](services.md).
