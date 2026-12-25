# Comparing with Sentinel 1 (developer notes, phase 3 J2)

`sentinel-server compare-v1 [DAYS]` (default 7) reads the network devices of a
running Sentinel 1 out of its database, finds the same devices here, and lists
every difference. It changes nothing on either side
(`crates/sentinel-server/src/compare_v1.rs`). Once Sentinel 1 is gone, the command,
its test and `SENTINEL_V1_DATABASE_URL` go too.

## Running it

1. Both servers read the same devices for a week. The devices need SNMP access for
   both addresses.
2. In Sentinel 1's database, a user that can only read:

   ```sql
   CREATE USER compare PASSWORD '...';
   GRANT USAGE ON SCHEMA public, metrics TO compare;
   GRANT SELECT ON devices, device_interfaces TO compare;
   GRANT SELECT ON metrics.series, metrics.samples_1h TO compare;
   ```

3. Its database listens on its own machine only. When both run in Docker on one
   machine, `docker network connect sentinel_default sentinel-postgres` lets Sentinel 2
   reach it; otherwise an SSH tunnel does. Do not open the port to the network.
4. The address holds a password, so give it for the one command, not in the Compose
   file:

   ```
   docker compose exec -e SENTINEL_V1_DATABASE_URL sentinel /usr/bin/sentinel-server compare-v1
   ```

   with `SENTINEL_V1_DATABASE_URL=postgres://compare:...@sentinel-postgres:5432/sentinel`
   set in the shell (`read -rs`), or `SENTINEL_V1_DATABASE_URL_FILE`.

The report holds names and descriptions of real devices: it does not belong into a
public issue.

## What is compared

- **Devices** by address or DNS name, else by name. Paused ones of Sentinel 1 are left
  out. Model and serial number, where Sentinel 1 knows them.
- **Ports** by `ifIndex`: speed, description, up or down right now, and ports only one
  of them has.
- **Values** as averages by the hour: traffic, errors and discards of both directions
  together (by the minute there, by the second here), the UPS values, CPU, memory and
  temperatures. The table `SAME` says which is which and how near is near enough. Two
  hours agree within a tenth, or within that value's fixed amount; a value agrees when
  at most a tenth of its hours do not, since one burst can fall between two polls. It
  takes three hours in both.

Not compared: how busy a port is, which is its traffic by its speed; battery status,
which is a word here; fans and power supplies, which are checks here and no graph.
Those are looked at by hand. Values without a twin are listed under "Not compared" with
their number, such as those of a port or sensor that only Sentinel 1 has.

The test (`tests/compare_v1.rs`) makes a database with Sentinel 1's own migrations, so a
change of its tables is noticed.
