# Testing

- `x2rss-sources`: parser tests per source against recorded response fixtures in `tests/fixtures/`.
- `x2rss-core`: unit tests for URL canonicalization, ranking, selection, rendering, and migrations. The LLM is behind a trait with a deterministic stub.
- `nix flake check`:
  - package build with tests;
  - clippy with warnings denied;
  - treefmt;
  - NixOS VM test: a mock HTTP server serves fixture responses for every source kind; the test runs `x2rss-fetch` and `x2rss-digest` with the stub LLM, then fetches a topic feed and the OPML through nginx and validates them.
- Manual check on `cloud`: `x2rss preview --topic rust` with the real models to measure duration and quality.
