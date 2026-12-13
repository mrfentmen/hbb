# Merge log — slow self-merge protocol

Append-only. Newest last.

| UTC | PR | Branch | Merger | Checks | main SHA |
|---|---|---|---|---|---|
| 2026-12-07T23:52:56Z | 265 | agent/buffy/h10-gateway-hardening | lead | all green | 7d783c6 |
| 2026-12-07T23:53:04Z | 266 | agent/vibe-2/w1-guard-pins | lead | all green | 5932b55 |
| 2026-12-07T23:53:11Z | 268 | agent/vibe-2/w2-retry-events | lead | all green | 21d2133 |
| 2026-12-08T00:10:41Z | 257 | agent/port/cli-url-toolset-limit | merge-desk | all green | 9533e9a |
| 2026-12-08T00:41:39Z | 269 | agent/port/cli-migration-guards | merge-desk | all green | 0ab53cc |
| 2026-12-08T01:10:30Z | 271 | agent/hermes/night-ops | merge-desk | all green | cbd5baf |
| 2026-12-08T01:27:05Z | 258 | agent/port/cli-data-helpers | merge-desk | all green | e595116 |
| 2026-12-08T01:40:13Z | 272 | agent/hermes/cron-116-120 | merge-desk | all green | d6dc590 |
| 2026-12-08T01:56:10Z | 274 | agent/hermes/gw-104-107 | merge-desk | all green | 208974d |
| 2026-12-08T02:47:01Z | 275 | agent/hermes/tick-h10-h11 | automation | all green | 323f602 |
| 2026-12-08T02:53:39Z | 270 | agent/buffy/lead-slow-merge | merge-desk | all green | ae64145 |
| 2026-12-08T03:05:45Z | 273 | agent/hermes/acp-121-123 | merge-desk | all green | 0894d0a |
| 2026-12-08T03:16:06Z | 277 | agent/buffy/batch-plan | merge-desk | all green | a5a2c93 |
| 2026-12-08T03:26:58Z | 254 | agent/port/utils-url-safety | merge-desk | all green | 4991c4f |
| 2026-12-08T03:37:31Z | 281 | agent/hermes/report-2 | merge-desk | all green | b575e59 |
| 2026-12-08T03:48:26Z | 282 | agent/opencode1/path-utils | merge-desk | all green | e91c27f |
| 2026-12-08T03:59:22Z | 284 | agent/hermes/cron-jobs-tristate | merge-desk | all green | 77f033b |
| 2026-12-08T04:13:41Z | 286 | agent/hermes/gw-bot-peer-notices | merge-desk | all green | 46c390c |
| 2026-12-08T04:26:21Z | 287 | agent/hermes/acp-modes | merge-desk | all green | 98e731a |
| 2026-12-08T04:40:37Z | 288 | agent/hermes/gw-bot-state | merge-desk | all green | 06f1539 |
| 2026-12-08T04:52:05Z | 278 | agent/hermes/h110-evidence | automation | all green | 501302f |
| 2026-12-08T04:55:50Z | 290 | agent/hermes/gw-runtime-contract | merge-desk | all green | eeea0d4 |
| 2026-12-08T05:07:57Z | 280 | agent/hermes/acp-124-126 | automation | all green | 6539c5d |
| 2026-12-08T05:10:23Z | 293 | agent/buffy/batch-2 | merge-desk | all green | 950a0df |
| 2026-12-08T05:22:59Z | 387 | agent/hermes/tick-h110 | automation | all green | a313e24 |
| 2026-12-08T05:25:19Z | 295 | agent/hermes/gw-webhook-targets | merge-desk | all green | ce772cc |
| 2026-12-08T05:40:08Z | 255 | agent/port/utils-env-text-init | merge-desk | all green | b700326 |
| 2026-12-08T05:51:49Z | 306 | agent/hermes/gw-relay-auth | merge-desk | all green | 6438bce |
| 2026-12-08T06:09:59Z | 377 | agent/hermes/handoff-target | single-loop | all green | ae1c25b |
| 2026-12-08T06:24:52Z | 385 | agent/hermes/session-skin | single-loop | all green | 96cd753 |
| 2026-12-08T06:39:36Z | 381 | agent/vibe/telegram-dm-topic-send | single-loop | all green | bb78775 |
| 2026-12-08T06:56:51Z | 380 | agent/hermes/approval-transport | single-loop | all green | ecc413b |
| 2026-12-08T07:09:57Z | 382 | agent/vibe/bluebubbles-gateway-env | single-loop | all green | c82f94e |
| 2026-12-08T07:25:47Z | 392 | agent/buffy/batch-7-plan | single-loop | all green | ecf69af |
| 2026-12-08T07:40:20Z | 398 | agent/opencode-2/tools-init | single-loop | all green | e263d37 |
| 2026-12-08T07:56:18Z | 407 | agent/opencode-2/tour-presets | single-loop | all green | ab4f38b |
| 2026-12-08T08:12:16Z | 411 | agent/opencode-2/portal-errors | single-loop | all green | 720f362 |
| 2026-12-08T08:25:19Z | 419 | agent/buffy/batch-8-plan | single-loop | all green | 3b47dbc |
| 2026-12-08T08:40:03Z | 425 | agent/opencode-2/mcp-init | single-loop | all green | 873178f |
| 2026-12-08T08:54:41Z | 394 | agent/vibe-2/completion-notices-init | single-loop | all green | 4f52915 |
| 2026-12-08T09:09:33Z | 403 | agent/vibe-2/vault-backends-init | single-loop | all green | a929f2a |
| 2026-12-08T09:55:01Z | 439 | agent/vibe-2/runtime-helpers | single-loop | all green | 15c2ad9 |
| 2026-12-08T10:57:05Z | 445 | agent/vibe-2/browser-page-registry | single-loop | all green | 3227ad9 |
| 2026-12-08T11:12:21Z | 426 | agent/vibe/discord-adapter-authorization | single-loop | all green | 0ecf0a7 |
| 2026-12-08T11:27:03Z | 427 | agent/hermes/run-loop-acceptance | single-loop | all green | 53a6483 |
| 2026-12-08T11:50:00Z | 429 | agent/vibe-2/subagents-init | single-loop | all green | 7e1f42f |
| 2026-12-08T12:09:59Z | 430 | agent/vibe/matrix-media-download | single-loop | all green | 26c6f99 |
| 2026-12-08T12:24:32Z | 432 | agent/opencode-1/process-registry-output-log | single-loop | all green | ec9df42 |
| 2026-12-08T12:39:39Z | 434 | agent/hermes/relay-adapter-auth | single-loop | all green | 2638141 |
| 2026-12-08T12:54:28Z | 431 | agent/vibe/slack-image-batch | single-loop | all green | 069d9e4 |
| 2026-12-08T13:09:22Z | 433 | agent/vibe-2/output-budget-timeout | single-loop | all green | cfb0bb5 |
| 2026-12-08T13:24:23Z | 465 | agent/buffy/batch-9-smallest-first | single-loop | all green | f160373 |
| 2026-12-08T14:09:28Z | 449 | agent/vibe-2/lazy-forward | single-loop | all green | abb1a73 |
| 2026-12-08T14:24:39Z | 471 | agent/vibe-2/auxiliary-local-runtime | single-loop | all green | 908261d |
| 2026-12-08T14:39:35Z | 450 | agent/vibe-2/redact-command-segments | single-loop | all green | 6ddbb76 |
| 2026-12-08T15:33:11Z | 309 | agent/hermes/scheduler-delivery-origin | single-loop | all green | 2902595 |
| 2026-12-08T15:54:49Z | 321 | agent/buffy/batch-4 | single-loop | all green | d52c7ff |
| 2026-12-08T16:06:48Z | 337 | agent/buffy/batch-5 | single-loop | all green | dd2f30b |
| 2026-12-08T16:25:37Z | 418 | agent/opencode-1/pty-query-responder | single-loop | all green | 5e9652a |
| 2026-12-08T16:36:46Z | 497 | agent/buffy/ledger-refresh-workflow | single-loop | all green | 7d03fcb |
| 2026-12-08T17:20:11Z | 447 | agent/opencode-1/registry-checkpoint | single-loop | all green | 28e5e55 |
| 2026-12-08T17:55:06Z | 452 | agent/vibe-2/auxiliary-profile-gates | single-loop | all green | 774f5e7 |
| 2026-12-08T18:54:11Z | 565 | agent/buffy/status-closeout-33 | single-loop | gates+ubuntu green; macOS queued (infra) | d127329 |
| 2026-12-08T19:24:06Z | 710 | agent/buffy/inventory-overlay | single-loop | gates+ubuntu green; macOS queued (infra) | 08eda0b |
| 2026-12-08T19:38:58Z | 727 | ci/ledger-refresh | single-loop | gates+ubuntu green; macOS queued (infra) | 01aa52e |
| 2026-12-08T19:54:14Z | 510 | agent/vibe/telegram-media-retry | single-loop | gates+ubuntu green; macOS queued (infra) | a7e9146 |
| 2026-12-08T20:09:11Z | 519 | agent/opencode-1/remote-common | single-loop | gates+ubuntu green; macOS queued (infra) | 7b13389 |
| 2026-12-08T20:24:13Z | 532 | agent/vibe/telegram-ingress | single-loop | gates+ubuntu green; macOS queued (infra) | 5d5224d |
| 2026-12-08T20:39:15Z | 546 | agent/vibe/telegram-topic-transfer | single-loop | gates+ubuntu green; macOS queued (infra) | 2a43d59 |
| 2026-12-08T20:54:17Z | 571 | agent/opencode-1/sudo-askpass | single-loop | gates+ubuntu green; macOS queued (infra) | c7d7d45 |
| 2026-12-08T21:09:22Z | 588 | agent/hermes/job-args | single-loop | gates+ubuntu green; macOS queued (infra) | 4e771ea |
| 2026-12-08T21:24:24Z | 592 | agent/opencode-1/workspace-paths | single-loop | gates+ubuntu green; macOS queued (infra) | 28ca48c |
| 2026-12-08T23:16:21Z | 791 | agent/buffy/closeout-18 | single-loop | gates+ubuntu green; macOS queued (infra) | e374404 |
| 2026-12-09T04:28:07Z | 820 | agent/buffy/inventory-overlay-18b | single-loop | all green | 4c71785 |
| 2026-12-09T04:41:22Z | 888 | ci/ledger-refresh | single-loop | all green | 2a5d61d |
| 2026-12-09T05:37:44Z | 918 | agent/buffy/ci-workflow-dispatch | single-loop | gates+ubuntu green; macOS queued (infra) | 06a6f51 |
| 2026-12-09T19:19:56Z | 949 | agent/hermes/p2-jobs_invariants | single-loop | all green (gates+ubuntu+macos) | 5f49c2c6 |
| 2026-12-09T21:06:10Z | 954 | agent/buffy/mergify-config | single-loop | all green | 49d49eb |
| 2026-12-10T00:41:45Z | 1164 | agent/buffy/mergify-config-v2 | single-loop | gates+ubuntu green; macOS queued (infra) | 1179522 |
