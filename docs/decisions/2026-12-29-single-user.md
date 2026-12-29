# One user, no household

> 2026-12-29

## Context

Balthazar is personal finance for one person, yet carried a household: a roster of members, sharing,
a shared dashboard, activation links and an administrator who could browse another member's profile.
None of it had a user on the maintained install, and all of it had to be kept true at every change.

## Decision

The application has one user ([issue #54](https://github.com/Gomerinho/balthazar/issues/54), option C).

- **Removed:** the Family dashboard and sharing, adding, editing and deleting members, activation links
  for new members, password and two-factor resets of another member, the profile switcher
  (`?memberId=`), the `get_family_dashboard` MCP tool and the `family:read` scope.
- **Kept:** `member_id` and its filter in every query; ownership shares, since someone outside the
  application can own the rest of a property; first launch, profile, password, two-factor;
  [administrator recovery](../features/admin-recovery.md), whose `/activate/{token}` page now serves
  nothing else.
- **Data:** `V36__drop_sharing.sql` drops `sharing_settings` and `shared_resource`, nothing else.
  `family_member`, `app_user` and every financial row stay. Older archives still import: their sharing
  rows have no table to go to and are left out.

## Trade-offs

- A database that already holds several members keeps them all. One with its own login still signs in
  and sees only its own data. A profile without a login can no longer be reached from the application.
- Only an administrator can get a lost password back. Recovery leaves two-factor on: without the
  authenticator, a recovery code is needed.
- A split naming another member keeps it and it stays editable, but no new member can be added to one.
- A key or OAuth grant that had `family:read` keeps the string, which now opens nothing and is not shown.
- Keeping `member_id` costs a filter per query. It is what a second user would need, and removing it
  would touch every table for no gain today.
