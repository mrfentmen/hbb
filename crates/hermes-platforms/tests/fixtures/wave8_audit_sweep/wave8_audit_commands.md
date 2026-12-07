# wave8 audit-sweep commands (vibe.md V68, tasks 681-690)

The audit-sweep evidence file is `crates/hermes-platforms/tests/wave8_audit_sweep.rs`.
Its committed corpus is this directory: the sweep-target manifest
(`wave8_audit_manifest.json`) plus this commands note. Nothing here is
network-reachable: every live probe in the sweep binds its own ephemeral
`127.0.0.1` listener or points an adapter at the closed loopback port, and
the whole sweep runs offline.

## Run the sweep

```
cargo test -p hermes-platforms --test wave8_audit_sweep
```

That single command runs all ten sweep tests (681-690) offline. There is no
service to start, no environment variable to set and no credential to
provide; a proxied shell fails the probes loudly at the hit-count assertions
by design.

## Re-pin rules

- The manifest lists every audited directory and its exact file set. When a
  wave lands new fixtures or a crate gains a source file, update the
  manifest entry AND the pinning test in the same commit.
- Scan needles in the sweep file are assembled from two or more fragments,
  so the sweep's own source never carries a needle it scans for.
- Only `.json` corpus files are parsed as JSON by the sweeps; markdown
  command notes and `.jsonl` batch inputs are scanned as text only.
- The sweep adds no production code and no changelog entry: V68 has no
  changelog task, and the evidence lives in this directory and in the sweep
  file's docs.
