# NixOS module

Exported as `nixosModules.default`; options under `services.x2rss`. The module renders the TOML config from these options.

## Options

| Option | Default | Description |
| --- | --- | --- |
| `enable` | `false` | Enable the service. |
| `package` | flake package | x2rss package. |
| `topics` | the five initial topics | Attrset `name -> { description }`. |
| `sources` | the initial source list | List of source attrsets as in [sources.md](sources.md). |
| `proxy` | `null` | Proxy URL for all sources; sources may override with `proxy`. |
| `fetchSchedule` | `"*-*-* 00/3:00:00"` | systemd `OnCalendar` for fetching. |
| `digestSchedule` | `"*-*-* 05:00:00"` | systemd `OnCalendar` for the digest. |
| `digest.postsPerDigest` | `10` | Items per daily digest item. |
| `classify.limit` | `40` | Items classified per fetch run. |
| `classify.minInterest` | `4` | Minimum interest for publication. |
| `digest.feedDays` | `30` | Days kept in each feed. |
| `digest.misc` | `false` | Publish unclassified items to a `misc` feed. |
| `llm.package` | `pkgs.llama-cpp` | llama.cpp build. |
| `llm.model` | Qwen3.5-4B Q4_K_M GGUF from a non-flake input | Model file. |
| `llm.threads` | `2` | CPU threads. |
| `nginx.enable` | `true` | Serve feeds with nginx. |
| `nginx.hostName` | `null` | If set, a virtual host with ACME and forced HTTPS; otherwise the default server on plain HTTP. |
| `openFirewall` | `false` | Open TCP 80, and 443 when `hostName` is set. |

## Units

| Unit | Type | Notes |
| --- | --- | --- |
| `x2rss-fetch.service` / `.timer` | oneshot | `x2rss fetch`, then `x2rss classify`; `Persistent=true`. |
| `x2rss-digest.service` / `.timer` | oneshot | `x2rss digest`; `Persistent=true`. |

Common service settings:

- `DynamicUser=true`, `StateDirectory=x2rss`, `StateDirectoryMode=0750`.
- Hardening: `ProtectSystem=strict`, `ProtectHome=true`, `PrivateTmp=true`, `NoNewPrivileges=true`, `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `SystemCallFilter=@system-service`.
- `MemoryMax=3G` and `Nice=10` on both units (they start `llama-server`); `CPUWeight` lowered so other services stay responsive.
- Digest and fetch do not run concurrently (`Conflicts` + SQLite busy timeout).

nginx serves `/var/lib/x2rss/feeds` read-only; its user is added to the state directory's group via `SupplementaryGroups` on the nginx unit.

No secrets are required.
