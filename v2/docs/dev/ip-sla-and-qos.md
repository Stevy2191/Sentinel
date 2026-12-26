# IP SLA and QoS

Task F8 of phase 4. Help: [IP SLA and QoS](../../help/ip-sla-and-qos.md).

| Part | Where |
| --- | --- |
| Reading | `devices/ip_sla.rs` and `devices/qos.rs` in `sentinel-server`; `built_in: cisco_ip_sla` and `cisco_qos` in the profile `cisco` |
| Store | `sentinel_store::ip_sla`: `operations`, `classes`, `left_out`, `day` |
| API | `GET /api/v2/hosts/{id}/ip-sla` and `/qos` (`api/ip_sla.rs`) |
| Tabs | `web/src/devices/IpSlaTab.tsx`, `QosTab.tsx`, `ip-sla.ts`; `watching.ts`, `AlertsButton.tsx` and `DayArea.tsx` are shared with the VPN tunnels |

Like the [VPN tunnels](vpn-tunnels.md), neither has a table of its own: all is in
`device_values` by `instance`, the numbers also as series of `@device`, and the checks are
ordinary ones of a device value that are offered, not recommended.

## IP SLA

CISCO-RTTMON-MIB (1.3.6.1.4.1.9.9.42), by the number of the operation. Names, targets and
how often it runs are read every 10 minutes or when the rows change; the last result at
every poll. A device without any is asked every 10 minutes.

| Metric | From |
| --- | --- |
| `sla_state` | `rttMonLatestRttOperSense` in words; `Not running` when `rttMonCtrlOperState` is not `active` |
| `sla_rtt` | `rttMonLatestRttOperCompletionTime`; for jitter operations `RTTSum / NumOfRTT` |
| `sla_jitter`, `sla_mos` | `rttMonLatestJitterOperAvgJitter`, `...MOS` / 100 (0 is none) |
| `sla_loss_pct` | Lost there, back and somewhere, of those and `NumOfRTT` together |
| `sla_kind`, `sla_target`, `sla_every` | Text, to show |

With `rttMonEchoAdminPrecision` at microseconds, times are divided by 1000. When an
operation fails there is no time, so the numbers stop; the API leaves out numbers that are
older than the state.

## QoS

CISCO-CLASS-BASED-QOS-MIB (1.3.6.1.4.1.9.9.166). A policy on a port has objects: policy
maps, classes, matches, actions. Each points at its parent and at a configuration that has
the name.

- Which classes there are is read every 10 minutes, policy by policy, those going out
  first, until there are 200 (`MOST`). `qos_left_out` says that there were more.
- The counters of just those classes are read with GET at every poll:
  `cbQosCMPrePolicyByte64` and `cbQosCMDropByte64`.
- `qos_offered` is in bits per second, `qos_dropped_pct` the part of it that was dropped.
  A counter that began again gives a gap.
- `qos_port` is the `ifName`, which is the `key` in `interfaces`.

## Not done

- It was written from the MIBs and tried with the test agent, not with a real Cisco device.
  Of `rttMonLatestJitterOperEntry`, the columns for lost packets, MOS and jitter there were
  checked against walks that people published; 29 (`PacketMIA`) and 46 (`AvgJitter`) follow
  from the order of the MIB.
- The bandwidth or police rate of a class is not read, so the list cannot say how full a
  class is.
