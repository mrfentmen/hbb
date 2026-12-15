# reliability-1 fixture commands (V66, tasks 661-670)

Offline replay, no services, no network beyond 127.0.0.1, no environment
reads:

    cargo test -p hermes-batch --test wave8_reliability

The corpus is three files in this directory:

- `wave8_reliability_jobs.jsonl` — the six-item batch input, loaded through
  the real `Batch::load` / `Batch::load_dir` API.
- `wave8_reliability_recovery.json` — the versioned crash/recovery record
  (format version 1): the interrupted run's durable shape and the resume
  policy the restarted worker follows.
- this commands file.

Nothing here names a vendor, a credential, or a live host. The only hosts
the suite touches are 127.0.0.1 ports it binds itself, plus the unroutable
127.0.0.1:1 seam (connect refused, locally, immediately — nothing listens
there). The adapter crate has no reconnect surface; the pins come from its
sources over the fs channel, and the storm pacing is caller-side.
