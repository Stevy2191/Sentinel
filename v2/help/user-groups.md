# User groups

A **user group** is a set of people that alerts go to together, such as
"Network team". Alert rules name the group, so when someone joins or
leaves the team you change the group, not every rule.

Open **Users and roles**, then **User groups**.

- Someone can be in several groups.
- A group gives **no permissions**. What people may do comes from their
  [roles](users-and-roles.md).
- Groups in [Active Directory](active-directory.md) can put their people in a user
  group, and take them out again. People you added yourself stay.
- People whose account is turned off stay in the group, but nothing is
  sent to them.

Everyone still gets alerts in their own way and at their own hours.

You need the **Manage users** permission to change groups. A group that an
alert rule uses cannot be deleted.

For scripts: `/api/v2/user-groups`, see [the API](api.md).
