# Exact commands for the wave-eight scale fixtures

Run the wave-eight scale tests (crate hermes-batch):

```bash
cargo test -p hermes-batch --test wave8_scale
```

Fixtures:

- `scale1_manifest.json` — the deterministic scale-1 corpus manifest
  (format version 1): 10,000 items (exactly the crate's batch cap), page
  size 500, id prefix `scale-` zero-padded to five digits, prompt prefix
  `work item `, 10,000 trajectory events, and a page-boundary checkpoint
  stride of 500. The 10k-job corpus itself is generated at test time from
  this manifest into a scratch directory and loaded through the real
  loader by path and by directory; a committed 10k-line file would add
  repository weight with zero information over the manifest, so the
  manifest and this document are the committed corpus.
- `scale1_commands.md` — this document.

Replay runs without any service: the corpus is generated locally from the
manifest, recorded once with a deterministic local executor, the
page-boundary sample is checkpointed to disk through the real atomic
writer, and the replays read only those checkpoint files and the captured
documents. No network, no environment reads, no live credentials.
