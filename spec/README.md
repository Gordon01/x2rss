# x2rss specification

Status: draft for review.

x2rss collects tech news from open sources, picks the most interesting items for each declared topic with a local LLM, and publishes a daily digest as one Atom feed per topic. It runs as a NixOS service on a small CPU-only host and needs no accounts, tokens, or paid APIs.

## Documents

| File | Content |
| --- | --- |
| [sources.md](sources.md) | Source kinds, access, and the initial source list. |
| [pipeline.md](pipeline.md) | Fetch, filter, rank, classify, summarize, render. |
| [storage.md](storage.md) | SQLite schema and retention. |
| [cli.md](cli.md) | Workspace crates and command-line interface. |
| [nixos-module.md](nixos-module.md) | `services.x2rss` options and systemd units. |
| [deployment.md](deployment.md) | Deployment to the `cloud` host. |
| [testing.md](testing.md) | Test strategy. |

## Goals

- Daily digest per topic, readable in any RSS reader.
- Prefer fresh, community-ranked items over volume.
- Zero running cost beyond the host; no secrets.
- Declarative configuration through a NixOS module.

## Non-goals

- X/Twitter (blocked in the host's region, private API only, account-ban risk).
- Real-time notifications.
- Non-English sources or digests.
- Feed authentication.
- Fetching and summarizing full article bodies (CPU budget).

## Decisions

| Area | Decision |
| --- | --- |
| Sources | Hacker News, Lobsters, Bluesky, Mastodon hashtags, RSS/Atom feeds, behind a common `Source` trait. |
| Topics | Natural-language descriptions in Nix. Initial: `it`, `computers`, `ai`, `rust`, `linux`. |
| Language | English only. |
| LLM | Local, CPU-only llama.cpp. Qwen3-1.7B (Q4) classifies, Qwen3-4B (Q4) summarizes. |
| Digest | One feed item per topic per day: summary, then the top items. |
| Network | Direct by default; optional HTTP/SOCKS proxy globally or per source. |
| Serving | nginx, plain HTTP on the public IP; optional hostname enables ACME/HTTPS. |
| Stack | Rust workspace, Nix flake with flake-parts, NixOS module. |

## Host constraints

The target host `cloud` is x86_64 NixOS with 2 vCPUs, 3.8 GB RAM, 4 GB swap, no GPU, about 9 GB free disk, located in Russia. All initial sources were verified reachable from it on 2026-11-30.

## Open questions

- Model choice and quantization are finalized after measuring speed on the host.
- Bluesky search relies on `api.bsky.app` accepting unauthenticated `searchPosts`; if that changes, Bluesky falls back to account feeds.
