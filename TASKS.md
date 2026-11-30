# Tasks

Progress snapshot at the end of the 2026-11-30/12-01 session. Design lives in [spec/](spec/README.md); this file tracks state and next steps.

## Done

1. **Sources** (`x2rss-sources`): Hacker News, Lobsters, Bluesky search, Mastodon hashtags, RSS/Atom with conditional GET. Shared HTTP client with proxy support, per-host spacing and one retry.
2. **Storage** (`x2rss-core`): SQLite with three migrations, URL canonicalization, per-source run history, HTTP cache validators.
3. **Classification**: `llama-server` started on demand with Qwen3.5-4B, JSON-schema constrained output, at most two topics (primary first), cheap pre-filter, ranking relative to each source's average score.
4. **Digest**: normalized scores, per-topic selection with duplicate-title collapsing, LLM summaries, Atom feeds and OPML. Topics have display titles.
5. **CLI** (`x2rss`): `probe`, `fetch`, `classify`, `digest`, `render`, `sources`, `serve`. Config files are layered over `config/default.toml`; unknown top-level and section options are rejected.
6. **Serving**: `x2rss serve` (poem) on port 7337 with `/healthz`, an index page, feeds and OPML, and `ETag` / `304` support.
7. **Nix**: package builds on aarch64-darwin and x86_64-linux (system AWS-LC and SQLite via `pkg-config`), pinned Qwen GGUF package, `nixosModules.default` with fetch/classify, digest and serve units, and a module evaluation check.

## Verified

- 38 unit tests pass (`cargo test --workspace`); `nix flake check` passes on the Mac.
- Real runs: fetch and classify on `cloud` (about 13 s per item, 80 s model load); full fetch, classify, digest and feed rendering on the Mac (84 s for 103 items with Metal).
- Not verified: the NixOS units running for real, the dynamic user sharing the state directory across units, `x2rss serve` in a feed reader, a multi-day run, LLM failure handling.

## In progress

NixOS VM test, parked in `nix/_nixos-vm-test.nix`. The leading underscore makes `import-tree` ignore it, so it is not part of `nix flake check` yet. Rename it to `nix/nixos-vm-test.nix` once it passes. The WSL builder has KVM and the `nixos-test` feature. A first cold build compiles the whole VM closure and takes a long time.

Known problems with the draft:

1. It clears the `classify` step, so no item is ever classified and the feed stays empty. It needs a stub `llama-server` (answers `/health` and `/v1/chat/completions` on the `--port` it is given) passed through `services.x2rss.llm.package`.
2. The digest unit must keep summaries enabled in production; use the stub for summaries too instead of `--no-summary`.
3. Add checks for the repeat request (`304`) and for the index page.

## Next steps

1. **Fix the digest window.** The spec says 48 h, the code uses 24 h (`FIRST_WINDOW` in `src/x2rss/src/digest.rs`).
2. **Fix same-date re-runs.** Candidates exclude every item that is in any digest, including today's, so re-running the same date can replace a digest with fewer items. Exclude only items published on other dates.
3. **Index page:** only link `index.opml` when the file exists (`FeedDir::path` only validates the name).
4. **Source option typos:** unknown options inside `[[sources]]` are still ignored, because `SourceConfig` flattens its kind enum, which `deny_unknown_fields` does not support. Validate per kind, or document the limitation.
5. **Finish the VM test** (see above), then make it part of `nix flake check`.
6. **Docs:** rewrite `README.md` (overview, quick start, local testing) and bring `spec/` in line with the code: `nixos-module.md`, `deployment.md`, `storage.md`, `cli.md`, `testing.md` still describe nginx, port 80, options and tables that do not exist.
7. **Deploy to `cloud`** through `ftdpkgs`: add the flake input, import `nixosModules.default`, set `services.x2rss.publicUrl = "http://<cloud-ip>:7337"` and `openFirewall = true`. Expect a 2.7 GB model download during the build and about 10 minutes per classification run.
8. **Optional refactors:** split `src/x2rss-core/src/store.rs` (740 lines), move the `fetch` command body out of `main.rs`, simplify `merge_toml`.

Planned features kept in the spec but not built: a `misc` feed for unclassified items, 60-day retention pruning, a note in the digest when a source keeps failing, an `x2rss preview` command.

## Notes

- Commit `9109b45` is titled "reject unknown source and config fields" but mainly contains the `serve` rewrite (feed route with `ETag`); `7ff342b` then removed the source-level strictness again. Both are pushed, so the history stays as it is.
- The serve endpoint only supports `ETag`. poem's static-files endpoint was tried and dropped: it returns `text/xml` instead of the Atom media type and could not be combined with the custom index route.
- The Mac network often times out on Lobsters and hachyderm.io; both work from `cloud`.
- nixpkgs updates are welcome; adapt the code instead of pinning old versions.

## Machines and cleanup

- **`cloud`** (`ssh cloud`): x86_64, 2 vCPU, 3.8 GB RAM, systemd 262, located in Russia. Leftovers from testing: `~/x2rss-models` (about 4 GB), `/tmp/tmp.F8yVHlykRz` (test database and build output).
- **WSL builder** (`ssh wsl`): 23 GB RAM, KVM available. Leftover: `/tmp/x2rss-test` (clone).
- **Mac**: model at `~/.cache/x2rss/models/Qwen3.5-4B-Q4_K_M.gguf`; the Metal `llama-server` comes from `nix build nixpkgs#llama-cpp`.

## Local testing

```sh
nix develop
cargo test --workspace
cargo run --release -- probe --since 24h
cargo run --release -- --state-dir /tmp/x2rss-state fetch
cargo run --release -- --state-dir /tmp/x2rss-state classify --model <gguf> --llama-server <path>
cargo run --release -- --state-dir /tmp/x2rss-state digest --model <gguf> --llama-server <path>
cargo run --release -- --state-dir /tmp/x2rss-state serve --listen 127.0.0.1:7337
```
