# OpenCode-2 claims — 500-row task pack

Source: `agents/opencode-2-tasks-500.md` (generated 2026-12-08, smallest LOC first).
Lead: OpenCode-2 lead, working in `/Users/test/hbb`. AFK: no questions.

Rules per row (file order, one inventory key per subagent, max 5 concurrent):
- Worktree: `.worktrees/oc2/<slug>/`, branch `agent/opencode-2/<slug>` cut from `origin/main`.
- Check `gh pr list --state open` for exact key + leaf name before claiming; skip + log if claimed.
- Skip + log if already merged on `origin/main` (src + parity test present).
- PR title `OpenCode-2 <inventory key>`, body `checks deferred to CI`. Never merge.
- Expire claim after 45 min with no push.

## Skipped as already merged on origin/main (verified 2026-12-08)

| # | Inventory key | Evidence on origin/main | Status |
|---:|---|---|---|
| 3 | tools.connectors.portal.errors | `crates/hermes-tools/src/portal_errors.rs` + `tests/parity_portal_errors.rs`, `pub mod portal_errors` in `lib.rs` | merged — skip |
| 4 | tools.tour_presets | `crates/hermes-tools/src/tour_presets.rs` + `tests/parity_tour_presets.rs`, `pub mod tour_presets` in `lib.rs` | merged — skip |

## Active wave 1 (spawned 2026-12-08)

| # | Inventory key | Subagent | Worktree | Branch | PR | Status |
|---:|---|---|---|---|---|---|
| 1 | scripts.code_health.__main__ | oc2-w1 | .worktrees/oc2/scripts-code-health-__main__ | agent/opencode-2/scripts-code-health-__main__ | #491 (2bd0b7b) | PR open |
| 2 | scripts.releases.desktop_targets | oc2-w2 | .worktrees/oc2/scripts-releases-desktop-targets | agent/opencode-2/scripts-releases-desktop-targets | #494 (3ec8a8e) | PR open |
| 5 | approval.detection.variation_selectors | oc2-w3 | .worktrees/oc2/approval-detection-variation-selectors | agent/opencode-2/approval-detection-variation-selectors | #490 (2a04eb2) | PR open |
| 6 | skills.research.grounded-citations.scripts._hermes_home | oc2-w4 | .worktrees/oc2/skills-research-grounded-citations-scripts-_hermes_home | agent/opencode-2/skills-research-grounded-citations-scripts-_hermes_home | #492 (d97c097) | PR open |
| 7 | scripts.build.icon_environment | oc2-w5 | .worktrees/oc2/scripts-build-icon-environment | agent/opencode-2/scripts-build-icon-environment | #493 (6ebac50) | PR open |
| 8 | tools.computer_use_tool | oc2-w6 | .worktrees/oc2/tools-computer-use-tool | agent/opencode-2/tools-computer-use-tool | #495 (2472c5d) | PR open |
| 9 | tools.read_preview_tool | oc2-w7 | .worktrees/oc2/tools-read-preview-tool | agent/opencode-2/tools-read-preview-tool | #499 (cd920f9) | PR open |
| 10 | scripts.ci.pm_cache_log | oc2-w8 | .worktrees/oc2/scripts-ci-pm-cache-log | agent/opencode-2/scripts-ci-pm-cache-log | #498 (65f893b) | PR open |
| 11 | optional-skills.security.unbroker.scripts.scan | oc2-w9 | .worktrees/oc2/optional-skills-security-unbroker-scripts-scan | agent/opencode-2/optional-skills-security-unbroker-scripts-scan | #496 (8d54979) | PR open |
| 12 | approval.detection.config_set | oc2-w10 | .worktrees/oc2/approval-detection-config-set | agent/opencode-2/approval-detection-config-set | #501 (645f969) | PR open |
| 13 | approval.detection.hermes_store | oc2-w11 | .worktrees/oc2/approval-detection-hermes-store | agent/opencode-2/approval-detection-hermes-store | #502 (75e08b3) | PR open |
| 14 | tools.ansi_strip | oc2-w12 | .worktrees/oc2/tools-ansi-strip | agent/opencode-2/tools-ansi-strip | #500 (9440cfc) | PR open |
| 15 | tools.bot_delivery_status | oc2-w13 | .worktrees/oc2/tools-bot-delivery-status | agent/opencode-2/tools-bot-delivery-status | #505 (03cb078) | PR open |
| 16 | tools.bot_desktop.idle_watch | oc2-w14 | .worktrees/oc2/tools-bot-desktop-idle-watch | agent/opencode-2/tools-bot-desktop-idle-watch | #503 (cb2308d) | PR open |
| 17 | tools.bot_desktop.resources | oc2-w15 | .worktrees/oc2/tools-bot-desktop-resources | agent/opencode-2/tools-bot-desktop-resources | #507 (6c6fbd0) | PR open |
| 18 | tools.bot_desktop.rfb_filter | oc2-w16 | .worktrees/oc2/tools-bot-desktop-rfb-filter | agent/opencode-2/tools-bot-desktop-rfb-filter | #504 (9df2445) | PR open |
| 19 | tools.bot_desktop.sandbox_host | oc2-w17 | .worktrees/oc2/tools-bot-desktop-sandbox-host | agent/opencode-2/tools-bot-desktop-sandbox-host | #506 (e32b9c6) | PR open |
| 20 | tools.bot_desktop.thumbnail | oc2-w18 | .worktrees/oc2/tools-bot-desktop-thumbnail | agent/opencode-2/tools-bot-desktop-thumbnail | #508 (41948b2) | PR open |
| 21 | tools.bot_failure_reasons | oc2-w19 | .worktrees/oc2/tools-bot-failure-reasons | agent/opencode-2/tools-bot-failure-reasons | #509 (be19f09) | PR open |
| 22 | tools.bot_live_delivery | oc2-w20 | .worktrees/oc2/tools-bot-live-delivery | agent/opencode-2/tools-bot-live-delivery | #515 (e1118c7) | PR open |
| 23 | tools.bot_mode_dm | oc2-w21 | .worktrees/oc2/tools-bot-mode-dm | agent/opencode-2/tools-bot-mode-dm | #511 (bb31087) | PR open |
| 24 | tools.bot_mode_dm_chain | oc2-w22 | .worktrees/oc2/tools-bot-mode-dm-chain | agent/opencode-2/tools-bot-mode-dm-chain | #512 (9cf3060) | PR open |
| 25 | tools.bot_mode_dm_coordination | oc2-w23 | .worktrees/oc2/tools-bot-mode-dm-coordination | agent/opencode-2/tools-bot-mode-dm-coordination | #513 (b1a93cf) | PR open |
| 26 | tools.bot_mode_dm_outcome | oc2-w24 | .worktrees/oc2/tools-bot-mode-dm-outcome | agent/opencode-2/tools-bot-mode-dm-outcome | #514 (478ac1a) | PR open |
| 27 | tools.bot_mode_probe | oc2-w25 | .worktrees/oc2/tools-bot-mode-probe | agent/opencode-2/tools-bot-mode-probe | #523 (5d4f92f) | PR open |
| 28 | tools.bot_relay | oc2-w26 | .worktrees/oc2/tools-bot-relay | agent/opencode-2/tools-bot-relay | #525 (b261aa9) | PR open |
| 29 | tools.browser_session | oc2-w27 | .worktrees/oc2/tools-browser-session | agent/opencode-2/tools-browser-session | #518 (cb5a5e3) | PR open |
| 30 | tools.browser_session_cloud | oc2-w28 | .worktrees/oc2/tools-browser-session-cloud | agent/opencode-2/tools-browser-session-cloud | #516 (8cdbc59) | PR open |
| 31 | tools.browser_supervisor | oc2-w29 | .worktrees/oc2/tools-browser-supervisor | agent/opencode-2/tools-browser-supervisor | #517 (3a06011) | PR open |
| 32 | tools.browser_supervisor_capture | oc2-w30 | .worktrees/oc2/tools-browser-supervisor-capture | agent/opencode-2/tools-browser-supervisor-capture | #521 (f26c331) | PR open |
| 33 | tools.checkpoint_manager | oc2-w31 | .worktrees/oc2/tools-checkpoint-manager | agent/opencode-2/tools-checkpoint-manager | #524 (d83c10b) | PR open |
| 34 | tools.clarify_gateway | oc2-w32 | .worktrees/oc2/tools-clarify-gateway | agent/opencode-2/tools-clarify-gateway | #522 (d1c56fc) | PR open |
| 35 | tools.credential_files | oc2-w33 | .worktrees/oc2/tools-credential-files | agent/opencode-2/tools-credential-files | #529 (8bf5df4) | PR open |
| 36 | tools.daemon_pool | oc2-w34 | .worktrees/oc2/tools-daemon-pool | agent/opencode-2/tools-daemon-pool | #528 (b8bd547) | PR open |
| 37 | tools.env_passthrough | oc2-w35 | .worktrees/oc2/tools-env-passthrough | agent/opencode-2/tools-env-passthrough | #530 (7c11494) | PR open |
| 38 | tools.file_tools_paths | oc2-w36 | .worktrees/oc2/tools-file-tools-paths | agent/opencode-2/tools-file-tools-paths | #527 (6f3f4fd) | PR open |
| 39 | tools.hosted_tool_policy | oc2-w37 | .worktrees/oc2/tools-hosted-tool-policy | agent/opencode-2/tools-hosted-tool-policy | #531 (1b3daa4) | PR open |
| 40 | tools.human_input_hooks | oc2-w38 | .worktrees/oc2/tools-human-input-hooks | agent/opencode-2/tools-human-input-hooks | #533 (10109ba) | PR open |
| 41 | tools.mcp_elicitation_form | oc2-w39 | .worktrees/oc2/tools-mcp-elicitation-form | agent/opencode-2/tools-mcp-elicitation-form | #536 (a2d1902) | PR open |
| 42 | tools.mcp_oauth | oc2-w40 | .worktrees/oc2/tools-mcp-oauth | agent/opencode-2/tools-mcp-oauth | #535 (f0cf17a) | PR open |
| 43 | tools.mcp_tool_agent | oc2-w41 | .worktrees/oc2/tools-mcp-tool-agent | agent/opencode-2/tools-mcp-tool-agent | #538 (9ac87bd) | PR open |
| 44 | tools.mcp_tool_discovery | oc2-w42 | .worktrees/oc2/tools-mcp-tool-discovery | agent/opencode-2/tools-mcp-tool-discovery | #537 (b545280) | PR open |
| 45 | tools.path_security | oc2-w43 | .worktrees/oc2/tools-path-security | agent/opencode-2/tools-path-security | #539 (3398806) | PR open |
| 46 | tools.plugin_guard | oc2-w44 | .worktrees/oc2/tools-plugin-guard | agent/opencode-2/tools-plugin-guard | #541 (2e5851e) | PR open |
| 47 | tools.process_registry_awaiting | oc2-w45 | .worktrees/oc2/tools-process-registry-awaiting | agent/opencode-2/tools-process-registry-awaiting | #540 (b46a2fb) | PR open |
| 48 | tools.self_repo_guard | oc2-w46 | .worktrees/oc2/tools-self-repo-guard | agent/opencode-2/tools-self-repo-guard | #544 (aaa3baf) | PR open |
| 49 | tools.slash_confirm | oc2-w47 | .worktrees/oc2/tools-slash-confirm | agent/opencode-2/tools-slash-confirm | #543 (1fcbfb6) | PR open |
| 50 | tools.terminal_scope | oc2-w48 | .worktrees/oc2/tools-terminal-scope | agent/opencode-2/tools-terminal-scope | #542 (a493558) | PR open |
| 51 | tools.terminal_tool_backends | oc2-w49 | .worktrees/oc2/tools-terminal-tool-backends | agent/opencode-2/tools-terminal-tool-backends | #545 (f7cb23e) | PR open |
| 52 | tools.terminal_tool_lifecycle | oc2-w50 | .worktrees/oc2/tools-terminal-tool-lifecycle | agent/opencode-2/tools-terminal-tool-lifecycle | #548 (2065869) | PR open |
| 53 | tools.terminal_tool_macos_open | oc2-w51 | .worktrees/oc2/tools-terminal-tool-macos-open | agent/opencode-2/tools-terminal-tool-macos-open | #547 (2be9c79) | PR open |
| 54 | tools.terminal_tool_sudo | oc2-w52 | .worktrees/oc2/tools-terminal-tool-sudo | agent/opencode-2/tools-terminal-tool-sudo | #549 (610582e) | PR open |
| 55 | tools.thread_context | oc2-w53 | .worktrees/oc2/tools-thread-context | agent/opencode-2/tools-thread-context | #550 (40c393c) | PR open |
| 56 | tools.tool_output_limits | oc2-w54 | .worktrees/oc2/tools-tool-output-limits | agent/opencode-2/tools-tool-output-limits | #551 (6742f3d) | PR open |
| 57 | tools.tool_result_storage | oc2-w55 | .worktrees/oc2/tools-tool-result-storage | agent/opencode-2/tools-tool-result-storage | #561 (1101f47) | PR open |
| 58 | tools.tool_search | oc2-w56 | .worktrees/oc2/tools-tool-search | agent/opencode-2/tools-tool-search | #552 (c8d08c9) | PR open |
| 59 | tools.tool_search_validation | oc2-w57 | .worktrees/oc2/tools-tool-search-validation | agent/opencode-2/tools-tool-search-validation | #556 (68c00fc) | PR open |
| 60 | tools.tts_streaming | oc2-w58 | .worktrees/oc2/tools-tts-streaming | agent/opencode-2/tools-tts-streaming | #554 (66e2e6c) | PR open |
| 61 | tools.url_safety | oc2-w59 | .worktrees/oc2/tools-url-safety | agent/opencode-2/tools-url-safety | #553 (6f43fa1) | PR open |
| 62 | tools.write_approval | oc2-w60 | .worktrees/oc2/tools-write-approval | agent/opencode-2/tools-write-approval | #557 (37c8a6f) | PR open |
| 63 | scripts.ci.catalog_test_files | oc2-w61 | .worktrees/oc2/scripts-ci-catalog-test-files | agent/opencode-2/scripts-ci-catalog-test-files | #555 (f84bc3a) | PR open |
| 64 | skills.productivity.google-workspace.scripts._secure_storage | oc2-w62 | .worktrees/oc2/skills-productivity-gws-secure-storage | agent/opencode-2/skills-productivity-gws-secure-storage | #558 (7d516e5) | PR open |
| 65 | approval.detection.quoted_newlines | oc2-w63 | .worktrees/oc2/approval-detection-quoted-newlines | agent/opencode-2/approval-detection-quoted-newlines | #560 (d29e465) | PR open |
| 66 | scripts.bundles.stage_x64_gpu | oc2-w64 | .worktrees/oc2/scripts-bundles-stage-x64-gpu | agent/opencode-2/scripts-bundles-stage-x64-gpu | #559 (b8647ce) | PR open |
| 67 | approval.detection.pipe_launchers | oc2-w65 | .worktrees/oc2/approval-detection-pipe-launchers | agent/opencode-2/approval-detection-pipe-launchers | #563 (1b1fe8a) | PR open |
| 68 | scripts.ci.python_packages | oc2-w66 | .worktrees/oc2/scripts-ci-python-packages | agent/opencode-2/scripts-ci-python-packages | #562 (b3ce829) | PR open |
| 69 | scripts.releases.distance | oc2-w67 | .worktrees/oc2/scripts-releases-distance | agent/opencode-2/scripts-releases-distance | #564 (430b9c7) | PR open |
| 70 | scripts.code_health.py_rules_error_predicate | oc2-w68 | .worktrees/oc2/scripts-code-health-py-rules-error-predicate | agent/opencode-2/scripts-code-health-py-rules-error-predicate | #595 (bad0acd) | PR open |
| 71 | scripts.releases.bundle_env | oc2-w69 | .worktrees/oc2/scripts-releases-bundle-env | agent/opencode-2/scripts-releases-bundle-env | #566 (88c0f2d) | PR open |
| 72 | skills.productivity.google-workspace.scripts._hermes_home | oc2-w70 | .worktrees/oc2/skills-productivity-gws-hermes-home | agent/opencode-2/skills-productivity-gws-hermes-home | #568 (d550a44) | PR open |
| 73 | optional-skills.research.drug-discovery.scripts.ro5_screen | oc2-w71 | .worktrees/oc2/optional-skills-research-drug-discovery-ro5-screen | agent/opencode-2/optional-skills-research-drug-discovery-ro5-screen | #569 (5a71f8b) | PR open |
| 74 | optional-skills.security.godmode.scripts.load_godmode | oc2-w72 | .worktrees/oc2/optional-skills-security-godmode-load-godmode | agent/opencode-2/optional-skills-security-godmode-load-godmode | #570 (a8e1d79) | PR open |
| 75 | scripts.ci.desktop_commands | oc2-w73 | .worktrees/oc2/scripts-ci-desktop-commands | agent/opencode-2/scripts-ci-desktop-commands | #573 (583b5ca) | PR open |
| 76 | tools.process_registry_handoff | oc2-w74 | .worktrees/oc2/tools-process-registry-handoff | agent/opencode-2/tools-process-registry-handoff | #572 (1fb038c) | PR open |
| 77 | scripts.code_health.py_rules_utils_imports | oc2-w75 | .worktrees/oc2/scripts-code-health-py-rules-utils-imports | agent/opencode-2/scripts-code-health-py-rules-utils-imports | #574 (a6b0324) | PR open |
| 78 | scripts.releases.semver | oc2-w76 | .worktrees/oc2/scripts-releases-semver | agent/opencode-2/scripts-releases-semver | #575 (2c0650f) | PR open |
| 79 | tools.focus_pane_tool | oc2-w77 | .worktrees/oc2/tools-focus-pane-tool | agent/opencode-2/tools-focus-pane-tool | #577 (405d68f) | PR open |
| 80 | tools.read_window_tool | oc2-w78 | .worktrees/oc2/tools-read-window-tool | agent/opencode-2/tools-read-window-tool | #576 (aa89e74) | PR open |
| 81 | scripts.termux.payload_facts | oc2-w79 | .worktrees/oc2/scripts-termux-payload-facts | agent/opencode-2/scripts-termux-payload-facts | #578 (f369d08) | PR open |
| 82 | approval.provenance | oc2-w80 | .worktrees/oc2/approval-provenance | agent/opencode-2/approval-provenance | #579 (418745c) | PR open |
| 83 | scripts.dump_desktop_slash_registry | oc2-w81 | .worktrees/oc2/scripts-dump-desktop-slash-registry | agent/opencode-2/scripts-dump-desktop-slash-registry | #580 (288634a) | PR open |
| 84 | scripts.dump_slash_exec_verdicts | oc2-w82 | .worktrees/oc2/scripts-dump-slash-exec-verdicts | agent/opencode-2/scripts-dump-slash-exec-verdicts | #581 (b75ea05) | PR open |
| 85 | skills.productivity.pdf.scripts.pdf_merge | oc2-w83 | .worktrees/oc2/skills-productivity-pdf-pdf-merge | agent/opencode-2/skills-productivity-pdf-pdf-merge | #582 (fad61b1) | PR open |
| 86 | tools.process_registry_stdin | oc2-w84 | .worktrees/oc2/tools-process-registry-stdin | agent/opencode-2/tools-process-registry-stdin | #583 (86e03d7) | PR open |
| 87 | scripts.check_bash_shebangs | oc2-w85 | .worktrees/oc2/scripts-check-bash-shebangs | agent/opencode-2/scripts-check-bash-shebangs | #585 (75b63bb) | PR open |
| 88 | skills.productivity.pdf.scripts.pdf_watermark | oc2-w86 | .worktrees/oc2/skills-productivity-pdf-pdf-watermark | agent/opencode-2/skills-productivity-pdf-pdf-watermark | #584 (d1bc2ef) | PR open |
| 89 | approval.detection.git_options | oc2-w87 | .worktrees/oc2/approval-detection-git-options | agent/opencode-2/approval-detection-git-options | #589 (4d0618d) | PR open |
| 90 | scripts.releases.pick_tags | oc2-w88 | .worktrees/oc2/scripts-releases-pick-tags | agent/opencode-2/scripts-releases-pick-tags | #586 (7f6b36a) | PR open |
| 91 | optional-skills.research.drug-discovery.scripts.chembl_target | oc2-w89 | .worktrees/oc2/optional-skills-research-drug-discovery-chembl-target | agent/opencode-2/optional-skills-research-drug-discovery-chembl-target | #587 (07faf58) | PR open |
| 92 | optional-skills.security.unbroker.scripts.vectors | oc2-w90 | .worktrees/oc2/optional-skills-security-unbroker-vectors | agent/opencode-2/optional-skills-security-unbroker-vectors | #591 (4be0aca) | PR open |
| 93 | tools.close_terminal_tool | oc2-w91 | .worktrees/oc2/tools-close-terminal-tool | agent/opencode-2/tools-close-terminal-tool | #590 (f84b0be) | PR open |
| 94 | optional-skills.mcp.fastmcp.templates.api_wrapper | oc2-w92 | .worktrees/oc2/optional-skills-mcp-fastmcp-api-wrapper | agent/opencode-2/optional-skills-mcp-fastmcp-api-wrapper | #593 (45ff163) | PR open |
| 95 | optional-skills.mcp.fastmcp.templates.file_processor | oc2-w93 | .worktrees/oc2/optional-skills-mcp-fastmcp-file-processor | agent/opencode-2/optional-skills-mcp-fastmcp-file-processor | #594 (cf493fa) | PR open |
| 96 | optional-skills.mcp.fastmcp.scripts.scaffold_fastmcp | oc2-w94 | .worktrees/oc2/optional-skills-mcp-fastmcp-scaffold-fastmcp | agent/opencode-2/optional-skills-mcp-fastmcp-scaffold-fastmcp | #596 (a35709f) | PR open |
| 97 | tools.process_registry_access | oc2-w95 | .worktrees/oc2/tools-process-registry-access | agent/opencode-2/tools-process-registry-access | #597 (454483b) | PR open |
| 98 | scripts.bundles.msix_names | oc2-w96 | .worktrees/oc2/scripts-bundles-msix-names | agent/opencode-2/scripts-bundles-msix-names | #599 (14fd474) | PR open |
| 99 | scripts.observability.otel_capture_collector | oc2-w97 | .worktrees/oc2/scripts-observability-otel-capture-collector | agent/opencode-2/scripts-observability-otel-capture-collector | #601 (ced8a9a) | PR open |
| 100 | scripts.releases.draft_warning | oc2-w176 | .worktrees/oc2/scripts-releases-draft-warning | agent/opencode-2/scripts-releases-draft-warning | #688 (5fc0cf9) | PR open (retry of expired oc2-w98) |
| 101 | scripts.bundles.stage | oc2-w99 | .worktrees/oc2/scripts-bundles-stage | agent/opencode-2/scripts-bundles-stage | #600 (f731f93) | PR open |
| 102 | tools.connectors.gateway.names | oc2-w100 | .worktrees/oc2/tools-connectors-gateway-names | agent/opencode-2/tools-connectors-gateway-names | #598 (e95a9d2) | PR open |
| 103 | scripts.termux.launchers | oc2-w101 | .worktrees/oc2/scripts-termux-launchers | agent/opencode-2/scripts-termux-launchers | #602 (6680772) | PR open |
| 104 | optional-skills.security.unbroker.scripts.legal | oc2-w102 | .worktrees/oc2/optional-skills-security-unbroker-legal | agent/opencode-2/optional-skills-security-unbroker-legal | #603 (74f1598) | PR open |
| 105 | scripts.tool_store_pins | oc2-w103 | .worktrees/oc2/scripts-tool-store-pins | agent/opencode-2/scripts-tool-store-pins | #605 (6eed57) | PR open |
| 106 | skills.software-development.github.scripts.git-credential-token | oc2-w104 | .worktrees/oc2/skills-software-development-github-git-credential-token | agent/opencode-2/skills-software-development-github-git-credential-token | #604 (a764df1) | PR open |
| 107 | tools.connectors.display | oc2-w105 | .worktrees/oc2/tools-connectors-display | agent/opencode-2/tools-connectors-display | #606 (6b39864) | PR open |
| 108 | approval.detection.wmic | oc2-w106 | .worktrees/oc2/approval-detection-wmic | agent/opencode-2/approval-detection-wmic | #623 (0a7d538) | PR open |
| 109 | scripts.ci.check_agents_md_size | oc2-w107 | .worktrees/oc2/scripts-ci-check-agents-md-size | agent/opencode-2/scripts-ci-check-agents-md-size | #607 (08b09de) | PR open |
| 110 | scripts.code_health.py_ast | oc2-w108 | .worktrees/oc2/scripts-code-health-py-ast | agent/opencode-2/scripts-code-health-py-ast | #608 (a320e73) | PR open |
| 111 | skills.productivity.microsoft-office.scripts.xlsx_to_csv | oc2-w109 | .worktrees/oc2/skills-productivity-microsoft-office-xlsx-to-csv | agent/opencode-2/skills-productivity-microsoft-office-xlsx-to-csv | #610 (69ce432) | PR open |
| 112 | skills.productivity.microsoft-office.scripts.docx_template | oc2-w110 | .worktrees/oc2/skills-productivity-microsoft-office-docx-template | agent/opencode-2/skills-productivity-microsoft-office-docx-template | #612 (007e978) | PR open |
| 113 | scripts._activation | oc2-w111 | .worktrees/oc2/scripts-activation | agent/opencode-2/scripts-activation | #611 (ba8f772) | PR open |
| 114 | scripts.run_tests_fork_child | oc2-w112 | .worktrees/oc2/scripts-run-tests-fork-child | agent/opencode-2/scripts-run-tests-fork-child | #613 (f9a6eb9) | PR open |
| 115 | skills.productivity.pdf.scripts.pdf_secure | oc2-w113 | .worktrees/oc2/skills-productivity-pdf-pdf-secure | agent/opencode-2/skills-productivity-pdf-pdf-secure | #614 (f5e82f0) | PR open |
| 116 | tools.browser_vault_context | oc2-w114 | .worktrees/oc2/tools-browser-vault-context | agent/opencode-2/tools-browser-vault-context | #615 (80f7e13) | PR open |
| 117 | approval.human_input_hooks | oc2-w115 | .worktrees/oc2/approval-human-input-hooks | agent/opencode-2/approval-human-input-hooks | #616 (4f7585c) | PR open — CONFLICT RISK with #533 (same file path) |
| 118 | optional-skills.web-development.har-derived-api-client.scripts.har_capture | oc2-w116 | .worktrees/oc2/optional-skills-webdev-har-capture | agent/opencode-2/optional-skills-webdev-har-capture | #617 (ce3a570) | PR open |
| 119 | scripts.gen_plugin_api_docs | oc2-w117 | .worktrees/oc2/scripts-gen-plugin-api-docs | agent/opencode-2/scripts-gen-plugin-api-docs | #618 (2167e24) | PR open |
| 120 | scripts.termux.build | oc2-w118 | .worktrees/oc2/scripts-termux-build | agent/opencode-2/scripts-termux-build | #619 (563f553) | PR open |
| 121 | tools.connectors.contract | oc2-w119 | .worktrees/oc2/tools-connectors-contract | agent/opencode-2/tools-connectors-contract | #621 (541c9a7) | PR open |
| 122 | scripts.ci.check_profile_archive_boundary | oc2-w120 | .worktrees/oc2/scripts-ci-check-profile-archive-boundary | agent/opencode-2/scripts-ci-check-profile-archive-boundary | #622 (5dc92b6) | PR open |
| 123 | tools.managed_gateway_auth | oc2-w121 | .worktrees/oc2/tools-managed-gateway-auth | agent/opencode-2/tools-managed-gateway-auth | #624 (2656113) | PR open |
| 124 | optional-skills.security.unbroker.scripts.email_modes | oc2-w122 | .worktrees/oc2/optional-skills-security-unbroker-email-modes | agent/opencode-2/optional-skills-security-unbroker-email-modes | #625 (b02bcfb) | PR open |
| 125 | scripts.check_profile_create_entry | oc2-w213 | .worktrees/oc2/scripts-check-profile-create-entry | agent/opencode-2/scripts-check-profile-create-entry | #728 (c2dceeb) | PR open |
| 126 | skills.productivity.pdf.scripts._raster | oc2-w124 | .worktrees/oc2/skills-productivity-pdf-raster | agent/opencode-2/skills-productivity-pdf-raster | #626 (11afb2e) | PR open |
| 264 | scripts.check_profile_scope_patterns | oc2-w123 | .worktrees/oc2/scripts-check-profile-scope-patterns | agent/opencode-2/scripts-check-profile-scope-patterns | #629 (c936043) | PR open |
| 127 | optional-skills.mcp.fastmcp.templates.database_server | oc2-w125 | .worktrees/oc2/optional-skills-mcp-fastmcp-database-server | agent/opencode-2/optional-skills-mcp-fastmcp-database-server | #628 (05807f2) | PR open |
| 128 | optional-skills.security.unbroker.scripts.brokers | oc2-w126 | .worktrees/oc2/optional-skills-security-unbroker-brokers | agent/opencode-2/optional-skills-security-unbroker-brokers | #627 (be58c50) | PR open |
| 129 | approval.detection.windows_hardline | oc2-w127 | .worktrees/oc2/approval-detection-windows-hardline | agent/opencode-2/approval-detection-windows-hardline | #630 (5b380d7) | PR open |
| 130 | scripts.ci.check_retired_shims_manifest | oc2-w128 | .worktrees/oc2/scripts-ci-check-retired-shims-manifest | agent/opencode-2/scripts-ci-check-retired-shims-manifest | #635 (f538517) | PR open |
| 131 | scripts.releases.progress | oc2-w129 | .worktrees/oc2/scripts-releases-progress | agent/opencode-2/scripts-releases-progress | #632 (915704e) | PR open |
| 132 | tools.preview_tool | oc2-w130 | .worktrees/oc2/tools-preview-tool | agent/opencode-2/tools-preview-tool | #631 (bd71f98) | PR open |
| 133 | optional-skills.security.unbroker.scripts.paths | oc2-w131 | .worktrees/oc2/optional-skills-security-unbroker-paths | agent/opencode-2/optional-skills-security-unbroker-paths | #634 (dc1c9d9) | PR open |
| 134 | scripts.releases.authors | oc2-w132 | .worktrees/oc2/scripts-releases-authors | agent/opencode-2/scripts-releases-authors | #638 (94a4e6c) | PR open |
| 135 | scripts.termux.build_environment | oc2-w133 | .worktrees/oc2/scripts-termux-build-environment | agent/opencode-2/scripts-termux-build-environment | #640 (48acd13) | PR open |
| 136 | scripts.code_health.model | oc2-w134 | .worktrees/oc2/scripts-code-health-model | agent/opencode-2/scripts-code-health-model | #639 (0bdfa47) | PR open |
| 137 | tools.tip_tool | oc2-w177 | .worktrees/oc2/tools-tip-tool | agent/opencode-2/tools-tip-tool | #690 (074dd19) | PR open (retry of expired oc2-w135) |
| 138 | scripts.ci.catalog_changed_entries | oc2-w136 | .worktrees/oc2/scripts-ci-catalog-changed-entries | agent/opencode-2/scripts-ci-catalog-changed-entries | #641 (0d6ab18) | PR open |
| 139 | scripts.ci.check_line_endings | oc2-w137 | .worktrees/oc2/scripts-ci-check-line-endings | agent/opencode-2/scripts-ci-check-line-endings | — | claimed |
| 140 | scripts.desktop-update.serve-ui | oc2-w138 | .worktrees/oc2/scripts-desktop-update-serve-ui | agent/opencode-2/scripts-desktop-update-serve-ui | #642 (9302ade) | PR open |
| 141 | scripts.keystroke_diagnostic | oc2-w139 | .worktrees/oc2/scripts-keystroke-diagnostic | agent/opencode-2/scripts-keystroke-diagnostic | #643 (56eab66) | PR open |
| 142 | scripts.releases.upload_summary | oc2-w140 | .worktrees/oc2/scripts-releases-upload-summary | agent/opencode-2/scripts-releases-upload-summary | #644 (6d6fa69) | PR open |
| 143 | approval.detection.shell_tokens | oc2-w141 | .worktrees/oc2/approval-detection-shell-tokens | agent/opencode-2/approval-detection-shell-tokens | #645 (789cdef) | PR open |
| 144 | optional-skills.research.osint-investigation.scripts._http | oc2-w142 | .worktrees/oc2/optional-skills-research-osint-http | agent/opencode-2/optional-skills-research-osint-http | #648 (ad7f817) | PR open |
| 145 | approval.detection.grep_spans | oc2-w143 | .worktrees/oc2/approval-detection-grep-spans | agent/opencode-2/approval-detection-grep-spans | #652 (7ca93d8) | PR open |
| 146 | tools.read_terminal_tool | oc2-w144 | .worktrees/oc2/tools-read-terminal-tool | agent/opencode-2/tools-read-terminal-tool | #649 (ca283bf) | PR open |
| 147 | skills.productivity.pdf.scripts.pdf_split | oc2-w145 | .worktrees/oc2/skills-productivity-pdf-pdf-split | agent/opencode-2/skills-productivity-pdf-pdf-split | #650 (fd69f0f) | PR open |
| 148 | tools.desktop_ui | oc2-w146 | .worktrees/oc2/tools-desktop-ui | agent/opencode-2/tools-desktop-ui | #651 (c22331c) | PR open |
| 149 | optional-skills.health.fitness-nutrition.scripts.nutrition_search | oc2-w147 | .worktrees/oc2/optional-skills-health-nutrition-search | agent/opencode-2/optional-skills-health-nutrition-search | #653 (b620e9e) | PR open |
| 150 | tools.binary_extensions | oc2-w148 | .worktrees/oc2/tools-binary-extensions | agent/opencode-2/tools-binary-extensions | #654 (c86a6fa) | PR open |
| 151 | scripts.ci.check_infographic_images | oc2-w149 | .worktrees/oc2/scripts-ci-check-infographic-images | agent/opencode-2/scripts-ci-check-infographic-images | #656 (a0e00b7) | PR open |
| 152 | scripts.ci.pr_diff_report | oc2-w150 | .worktrees/oc2/scripts-ci-pr-diff-report | agent/opencode-2/scripts-ci-pr-diff-report | #659 (0231219) | PR open |
| 153 | scripts.releases.stamping | oc2-w151 | .worktrees/oc2/scripts-releases-stamping | agent/opencode-2/scripts-releases-stamping | #658 (8e227bb) | PR open |
| 154 | scripts.termux.python_linkage | oc2-w152 | .worktrees/oc2/scripts-termux-python-linkage | agent/opencode-2/scripts-termux-python-linkage | #661 (3504c70) | PR open |
| 155 | optional-skills.finance.excel-author.scripts.recalc | oc2-w153 | .worktrees/oc2/optional-skills-finance-excel-recalc | agent/opencode-2/optional-skills-finance-excel-recalc | #660 (21043d8) | PR open |
| 156 | optional-skills.productivity.memento-flashcards.scripts.youtube_quiz | oc2-w154 | .worktrees/oc2/optional-skills-productivity-memento-youtube-quiz | agent/opencode-2/optional-skills-productivity-memento-youtube-quiz | #663 (23c7a8e) | PR open |
| 157 | skills.productivity.microsoft-office.scripts.pptx_from_template | oc2-w155 | .worktrees/oc2/skills-productivity-microsoft-office-pptx-from-template | agent/opencode-2/skills-productivity-microsoft-office-pptx-from-template | #666 (ec0f367) | PR open |
| 158 | skills.productivity.pdf.scripts.extract_marker | oc2-w156 | .worktrees/oc2/skills-productivity-pdf-extract-marker | agent/opencode-2/skills-productivity-pdf-extract-marker | #664 (907e6c2) | PR open |
| 159 | tools.mcp.node_abi | oc2-w157 | .worktrees/oc2/tools-mcp-node-abi | agent/opencode-2/tools-mcp-node-abi | #665 (f77fc96) | PR open |
| 160 | tools.skills_tool_dedup | oc2-w158 | .worktrees/oc2/tools-skills-tool-dedup | agent/opencode-2/tools-skills-tool-dedup | #667 (fe639e2) | PR open |
| 161 | tools.open_preview_tool | oc2-w159 | .worktrees/oc2/tools-open-preview-tool | agent/opencode-2/tools-open-preview-tool | #668 (49befa0) | PR open |
| 162 | scripts.code_health.py_rules_sqlite | oc2-w160 | .worktrees/oc2/scripts-code-health-py-rules-sqlite | agent/opencode-2/scripts-code-health-py-rules-sqlite | #672 (af15f5e) | PR open |
| 163 | scripts.code_health.ts_measure | oc2-w161 | .worktrees/oc2/scripts-code-health-ts-measure | agent/opencode-2/scripts-code-health-ts-measure | #670 (0d33d80) | PR open |
| 164 | scripts.termux.deb_version | oc2-w162 | .worktrees/oc2/scripts-termux-deb-version | agent/opencode-2/scripts-termux-deb-version | #673 (05b551f) | PR open |
| 165 | optional-skills.research.darwinian-evolver.scripts.show_snapshot | oc2-w163 | .worktrees/oc2/optional-skills-research-darwinian-show-snapshot | agent/opencode-2/optional-skills-research-darwinian-show-snapshot | #674 (4cb574c) | PR open |
| 166 | scripts.observability.gateway_health_export_probe | oc2-w164 | .worktrees/oc2/scripts-observability-gateway-health-export-probe | agent/opencode-2/scripts-observability-gateway-health-export-probe | #675 (5e22629) | PR open |
| 167 | skills.productivity.microsoft-office.scripts.docx_common | oc2-w165 | .worktrees/oc2/skills-productivity-microsoft-office-docx-common | agent/opencode-2/skills-productivity-microsoft-office-docx-common | #676 (862c740) | PR open |
| 168 | tools.skills_ast_audit | oc2-w166 | .worktrees/oc2/tools-skills-ast-audit | agent/opencode-2/tools-skills-ast-audit | #678 (85fabab) | PR open |
| 169 | approval.slash_confirm | oc2-w167 | .worktrees/oc2/approval-slash-confirm | agent/opencode-2/approval-slash-confirm | #677 (9712a80) | PR open — SEQUENCING vs #522, #543 (same file) |
| 170 | scripts.code_health.py_rules_log_content | oc2-w168 | .worktrees/oc2/scripts-code-health-py-rules-log-content | agent/opencode-2/scripts-code-health-py-rules-log-content | #681 (78c7db7) | PR open |
| 171 | skills.productivity.microsoft-office.scripts.pptx_render | oc2-w169 | .worktrees/oc2/skills-productivity-microsoft-office-pptx-render | agent/opencode-2/skills-productivity-microsoft-office-pptx-render | #680 (015564e) | PR open |
| 172 | tools.connectors.account | oc2-w170 | .worktrees/oc2/tools-connectors-account | agent/opencode-2/tools-connectors-account | #679 (59ff335) | PR open |
| 173 | tools.skills_guard_credentials | oc2-w171 | .worktrees/oc2/tools-skills-guard-credentials | agent/opencode-2/tools-skills-guard-credentials | #686 (b18d05f) | PR open |
| 174 | scripts.ci.check_catalog_cors | oc2-w172 | .worktrees/oc2/scripts-ci-check-catalog-cors | agent/opencode-2/scripts-ci-check-catalog-cors | #683 (65f2e0c) | PR open |
| 175 | scripts.aa_quality_sync | oc2-w173 | .worktrees/oc2/scripts-aa-quality-sync | agent/opencode-2/scripts-aa-quality-sync | #685 (b034de1) | PR open |
| 176 | scripts.ci.check_dockerfile_downloads | oc2-w174 | .worktrees/oc2/scripts-ci-check-dockerfile-downloads | agent/opencode-2/scripts-ci-check-dockerfile-downloads | #687 (cf2511a) | PR open |
| 177 | tools.set_theme_tool | oc2-w175 | .worktrees/oc2/tools-set-theme-tool | agent/opencode-2/tools-set-theme-tool | #689 (1a6fc8b) | PR open |
| 178 | tools.annotate_preview_tool | oc2-w178 | .worktrees/oc2/tools-annotate-preview-tool | agent/opencode-2/tools-annotate-preview-tool | #691 (49f58fb) | PR open |
| 179 | scripts.ci.skills_index_probe | oc2-w179 | .worktrees/oc2/scripts-ci-skills-index-probe | agent/opencode-2/scripts-ci-skills-index-probe | #692 (a28a513) | PR open |
| 180 | skills.productivity.pdf.scripts.pdf_page_image | oc2-w180 | .worktrees/oc2/skills-productivity-pdf-pdf-page-image | agent/opencode-2/skills-productivity-pdf-pdf-page-image | #694 (9eced64) | PR open |
| 181 | scripts.bundles.dmgbuild_diagnostics | oc2-w181 | .worktrees/oc2/scripts-bundles-dmgbuild-diagnostics | agent/opencode-2/scripts-bundles-dmgbuild-diagnostics | #693 (f6e6c1e) | PR open |
| 182 | scripts.check_tool_discovery | oc2-w182 | .worktrees/oc2/scripts-check-tool-discovery | agent/opencode-2/scripts-check-tool-discovery | — | claimed |
| 183 | scripts.releases.r2_scope | oc2-w183 | .worktrees/oc2/scripts-releases-r2-scope | agent/opencode-2/scripts-releases-r2-scope | #695 (f55cfab) | PR open |
| 184 | skills.productivity.pdf.scripts.extract_pymupdf | oc2-w184 | .worktrees/oc2/skills-productivity-pdf-extract-pymupdf | agent/opencode-2/skills-productivity-pdf-extract-pymupdf | #696 (1b70584) | PR open |
| 185 | tools.image_generation_managed | oc2-w185 | .worktrees/oc2/tools-image-generation-managed | agent/opencode-2/tools-image-generation-managed | #699 (5eb89d2) | PR open |
| 186 | approval.detection.env_split | oc2-w186 | .worktrees/oc2/approval-detection-env-split | agent/opencode-2/approval-detection-env-split | #698 (e49c0ea) | PR open |
| 187 | skills.productivity.microsoft-office.scripts.csv_to_xlsx | oc2-w187 | .worktrees/oc2/skills-productivity-microsoft-office-csv-to-xlsx | agent/opencode-2/skills-productivity-microsoft-office-csv-to-xlsx | #703 (2b67475) | PR open |
| 188 | scripts.bundles.channel_artifacts | oc2-w188 | .worktrees/oc2/scripts-bundles-channel-artifacts | agent/opencode-2/scripts-bundles-channel-artifacts | #715 (651b7ee) | PR open |
| 189 | scripts.termux.wheelhouse_cache | oc2-w189 | .worktrees/oc2/scripts-termux-wheelhouse-cache | agent/opencode-2/scripts-termux-wheelhouse-cache | #701 (4635e4d) | PR open |
| 190 | tools.browser_dialog_tool | oc2-w190 | .worktrees/oc2/tools-browser-dialog-tool | agent/opencode-2/tools-browser-dialog-tool | #702 (9edb3d8) | PR open |
| 191 | browser.desktop_profile | oc2-w191 | .worktrees/oc2/browser-desktop-profile | agent/opencode-2/browser-desktop-profile | #704 (66b529d) | PR open |
| 192 | tools.file_operations_native | oc2-w192 | .worktrees/oc2/tools-file-operations-native | agent/opencode-2/tools-file-operations-native | #705 (f21ac72) | PR open |
| 193 | tools.skill_manager_scan | oc2-w193 | .worktrees/oc2/tools-skill-manager-scan | agent/opencode-2/tools-skill-manager-scan | #706 (f965832) | PR open |
| 194 | tools.mcp.schema_cache | oc2-w194 | .worktrees/oc2/tools-mcp-schema-cache | agent/opencode-2/tools-mcp-schema-cache | #707 (4e5d840) | PR open |
| 195 | scripts.ci.e2e_screenshot_status | oc2-w195 | .worktrees/oc2/scripts-ci-e2e-screenshot-status | agent/opencode-2/scripts-ci-e2e-screenshot-status | #708 (f118f68) | PR open |
| 196 | scripts.build.mint_launchers | oc2-w196 | .worktrees/oc2/scripts-build-mint-launchers | agent/opencode-2/scripts-build-mint-launchers | #709 (7065c00) | PR open |
| 197 | skills.productivity.microsoft-office.scripts.xlsx_recalc | oc2-w197 | .worktrees/oc2/skills-productivity-microsoft-office-xlsx-recalc | agent/opencode-2/skills-productivity-microsoft-office-xlsx-recalc | #711 (c95f8a8) | PR open |
| 198 | scripts.bundles.desktop_inputs | oc2-w198 | .worktrees/oc2/scripts-bundles-desktop-inputs | agent/opencode-2/scripts-bundles-desktop-inputs | #717 (e84c796) | PR open |
| 199 | skills.productivity.pdf.scripts.pdf_fill_form | oc2-w199 | .worktrees/oc2/skills-productivity-pdf-pdf-fill-form | agent/opencode-2/skills-productivity-pdf-pdf-fill-form | #714 (00b969a) | PR open |
| 200 | scripts.bundles.native_build | oc2-w200 | .worktrees/oc2/scripts-bundles-native-build | agent/opencode-2/scripts-bundles-native-build | #713 (b2100c4) | PR open |
| 201 | scripts.check-case-collisions | oc2-w201 | .worktrees/oc2/scripts-check-case-collisions | agent/opencode-2/scripts-check-case-collisions | #712 (139f7c8) | PR open |
| 202 | skills.research.arxiv.scripts.search_arxiv | oc2-w202 | .worktrees/oc2/skills-research-arxiv-search-arxiv | agent/opencode-2/skills-research-arxiv-search-arxiv | #716 (b11a726) | PR open |
| 203 | skills.productivity.pdf.scripts.pdf_meta | oc2-w203 | .worktrees/oc2/skills-productivity-pdf-pdf-meta | agent/opencode-2/skills-productivity-pdf-pdf-meta | #718 (2336531) | PR open |
| 204 | scripts.build_model_catalog | oc2-w204 | .worktrees/oc2/scripts-build-model-catalog | agent/opencode-2/scripts-build-model-catalog | #719 (8aa0222) | PR open |
| 205 | scripts.releases.job_groups | oc2-w205 | .worktrees/oc2/scripts-releases-job-groups | agent/opencode-2/scripts-releases-job-groups | #721 (4c89dbd) | PR open |
| 206 | tools.browser_vault_preview | oc2-w206 | .worktrees/oc2/tools-browser-vault-preview | agent/opencode-2/tools-browser-vault-preview | #720 (76ad529) | PR open |
| 207 | scripts.code_health.ruff_runner | oc2-w214 | .worktrees/oc2/scripts-code-health-ruff-runner | agent/opencode-2/scripts-code-health-ruff-runner | #729 (93c1f28) | PR open |
| 208 | scripts.docker_config_migrate | oc2-w215 | .worktrees/oc2/scripts-docker-config-migrate | agent/opencode-2/scripts-docker-config-migrate | #730 (7b9c9bc) | PR open |
| 209 | skills.productivity.google-workspace.scripts.gws_bridge | oc2-w216 | .worktrees/oc2/skills-productivity-gws-bridge | agent/opencode-2/skills-productivity-gws-bridge | #731 (d72389a) | PR open |
| 210 | scripts.build.launchers | oc2-w217 | .worktrees/oc2/scripts-build-launchers | agent/opencode-2/scripts-build-launchers | #733 (8444382) | PR open |
| 211 | tools.process_manage_tool | oc2-w218 | .worktrees/oc2/tools-process-manage-tool | agent/opencode-2/tools-process-manage-tool | #736 (40b24dd) | PR open |
| 212 | optional-skills.devops.watchers.scripts.watch_rss | oc2-w219 | .worktrees/oc2/optional-skills-devops-watchers-watch-rss | agent/opencode-2/optional-skills-devops-watchers-watch-rss | #739 (5f6e7a6) | PR open |
| 213 | optional-skills.web-development.cloudflare-temporary-deploy.scripts.parse_deploy_output | oc2-w220 | .worktrees/oc2/optional-skills-webdev-parse-deploy-output | agent/opencode-2/optional-skills-webdev-parse-deploy-output | #740 (9b89a10) | PR open |
| 214 | scripts.build.inputs | oc2-w221 | .worktrees/oc2/scripts-build-inputs | agent/opencode-2/scripts-build-inputs | #745 (b700983) | PR open |
| 215 | scripts.ci.check_os_marker_fakes | oc2-w222 | .worktrees/oc2/scripts-ci-check-os-marker-fakes | agent/opencode-2/scripts-ci-check-os-marker-fakes | #746 (e2192b3) | PR open |
| 216 | skills.media.youtube-content.scripts.fetch_transcript | oc2-w223 | .worktrees/oc2/skills-media-youtube-fetch-transcript | agent/opencode-2/skills-media-youtube-fetch-transcript | #748 (dbba534) | PR open |
| 217 | scripts.check_config_yaml_writers | oc2-w224 | .worktrees/oc2/scripts-check-config-yaml-writers | agent/opencode-2/scripts-check-config-yaml-writers | #749 (ebc7554) | PR open |
| 218 | tools.react_to_message_tool | oc2-w225 | .worktrees/oc2/tools-react-to-message-tool | agent/opencode-2/tools-react-to-message-tool | #750 (4dbfe4e) | PR open |
| 219 | skills.productivity.pdf.scripts.pdf_create | oc2-w226 | .worktrees/oc2/skills-productivity-pdf-pdf-create | agent/opencode-2/skills-productivity-pdf-pdf-create | #753 (a848200) | PR open |
| 220 | optional-skills.devops.watchers.scripts.watch_http_json | oc2-w227 | .worktrees/oc2/optional-skills-devops-watchers-watch-http-json | agent/opencode-2/optional-skills-devops-watchers-watch-http-json | #755 (e0c13e7) | PR open |
| 221 | skills.productivity.microsoft-office.scripts.pptx_read | oc2-w228 | .worktrees/oc2/skills-productivity-microsoft-office-pptx-read | agent/opencode-2/skills-productivity-microsoft-office-pptx-read | #757 (006ccbb) | PR open |
| 222 | scripts.build.launcher_wrapper | oc2-w229 | .worktrees/oc2/scripts-build-launcher-wrapper | agent/opencode-2/scripts-build-launcher-wrapper | #759 (7fc4703) | PR open |
| 223 | scripts.ci.check_contributor_emails | oc2-w230 | .worktrees/oc2/scripts-ci-check-contributor-emails | agent/opencode-2/scripts-ci-check-contributor-emails | #761 (18ada6a) | PR open |
| 224 | scripts.ci.pnpm_lock | oc2-w231 | .worktrees/oc2/scripts-ci-pnpm-lock | agent/opencode-2/scripts-ci-pnpm-lock | #762 (42e25bb) | PR open |
| 225 | optional-skills.creative.excalidraw.scripts.upload | oc2-w232 | .worktrees/oc2/optional-skills-creative-excalidraw-upload | agent/opencode-2/optional-skills-creative-excalidraw-upload | #765 (aca5a0c) | PR open |
| 226 | approval.detection.ansi_c | oc2-w233 | .worktrees/oc2/approval-detection-ansi-c | agent/opencode-2/approval-detection-ansi-c | #768 (1043842) | PR open |
| 227 | optional-skills.web-development.har-derived-api-client.scripts.har_capture_cdp | oc2-w234 | .worktrees/oc2/optional-skills-webdev-har-capture-cdp | agent/opencode-2/optional-skills-webdev-har-capture-cdp | #769 (fa47fdd) | PR open |
| 228 | scripts.ci.list_os_marked_tests | oc2-w235 | .worktrees/oc2/scripts-ci-list-os-marked-tests | agent/opencode-2/scripts-ci-list-os-marked-tests | #770 (b0a28f3) | PR open |
| 229 | tools.managed_gateway_identity | oc2-w236 | .worktrees/oc2/tools-managed-gateway-identity | agent/opencode-2/tools-managed-gateway-identity | #771 (963eafe) | PR open |
| 230 | scripts.ci.skills_index_watchdog_issue | oc2-w237 | .worktrees/oc2/scripts-ci-skills-index-watchdog-issue | agent/opencode-2/scripts-ci-skills-index-watchdog-issue | #774 (a208bbf) | PR open |
| 231 | scripts.ci.review_status | oc2-w238 | .worktrees/oc2/scripts-ci-review-status | agent/opencode-2/scripts-ci-review-status | #777 (9cc5866) | PR open |
| 232 | optional-skills.security.unbroker.scripts.storage | oc2-w239 | .worktrees/oc2/optional-skills-security-unbroker-storage | agent/opencode-2/optional-skills-security-unbroker-storage | #780 (f83aa4e) | PR open |
| 233 | scripts.add_contributor | oc2-w240 | .worktrees/oc2/scripts-add-contributor | agent/opencode-2/scripts-add-contributor | #781 (fd033c9) | PR open |
| 234 | tools.connectors.portal.wire | oc2-w241 | .worktrees/oc2/tools-connectors-portal-wire | agent/opencode-2/tools-connectors-portal-wire | #782 (9926c4f) | PR open |
| 235 | scripts.check_packaged_imports | oc2-w242 | .worktrees/oc2/scripts-check-packaged-imports | agent/opencode-2/scripts-check-packaged-imports | — | claimed |
| 267 | tools.code_execution_lifecycle | oc2-w207 | .worktrees/oc2/tools-code-execution-lifecycle | agent/opencode-2/tools-code-execution-lifecycle | #723 (dabe4f7) | PR open |
| 385 | tools.code_execution_rpc | oc2-w208 | .worktrees/oc2/tools-code-execution-rpc | agent/opencode-2/tools-code-execution-rpc | #722 (68d9853) | PR open |
| 386 | tools.mcp.health | oc2-w209 | .worktrees/oc2/tools-mcp-health | agent/opencode-2/tools-mcp-health | — | claimed |
| 387 | skills.productivity.microsoft-office.scripts.xlsx_edit | oc2-w210 | .worktrees/oc2/skills-productivity-microsoft-office-xlsx-edit | agent/opencode-2/skills-productivity-microsoft-office-xlsx-edit | #726 (b6892b7) | PR open |
| 388 | scripts.check_subprocess_stdin | oc2-w211 | .worktrees/oc2/scripts-check-subprocess-stdin | agent/opencode-2/scripts-check-subprocess-stdin | #725 (ba7ea3c) | PR open |
| 389 | tools.file_state | oc2-w212 | .worktrees/oc2/tools-file-state | agent/opencode-2/tools-file-state | — | claimed |

## Next up (file order)

Row 236 `scripts.ci.catalog_entry_fields`, then rows 237+.

> Mapping corrections (audit 2026-12-08): ledger rows formerly numbered
> 125/207–212 actually ported pack rows 264/267/385–389 (PR titles carry the
> exact inventory keys, so no duplication). True pack rows 125/207–212 were
> never started and are requeued above in file order.

## Progress (230-row report: 234 done)
- Rows done: 234 (2 merged on main before wave 1: #3, #4; 232 PR open: #490 row 5, #491 row 1, #492 row 6, #493 row 7, #494 row 2, #495 row 8, #496 row 11, #498 row 10, #499 row 9, #500 row 14, #501 row 12, #502 row 13, #503 row 16, #504 row 18, #505 row 15, #506 row 19, #507 row 17, #508 row 20, #509 row 21, #511 row 23, #512 row 24, #513 row 25, #514 row 26, #515 row 22, #516 row 30, #517 row 31, #518 row 29, #521 row 32, #522 row 34, #523 row 27, #524 row 33, #525 row 28, #527 row 38, #528 row 36, #529 row 35, #530 row 37, #531 row 39, #533 row 40, #535 row 42, #536 row 41, #537 row 44, #538 row 43, #539 row 45, #540 row 47, #541 row 46, #542 row 50, #543 row 49, #544 row 48, #545 row 51, #547 row 53, #548 row 52, #549 row 54, #550 row 55, #551 row 56, #552 row 58, #553 row 61, #554 row 60, #555 row 63, #556 row 59, #557 row 62, #558 row 64, #559 row 66, #560 row 65, #561 row 57, #562 row 68, #563 row 67, #564 row 69, #566 row 71, #568 row 72, #569 row 73, #570 row 74, #572 row 76, #573 row 75, #574 row 77, #575 row 78, #576 row 80, #577 row 79, #578 row 81, #579 row 82, #580 row 83, #581 row 84, #582 row 85, #583 row 86, #584 row 88, #585 row 87, #586 row 90, #587 row 91, #589 row 89, #590 row 93, #591 row 92, #593 row 94, #594 row 95, #595 row 70, #596 row 96, #597 row 97, #598 row 102, #599 row 98, #600 row 101, #601 row 99, #602 row 103, #603 row 104, #604 row 106, #605 row 105, #606 row 107, #607 row 109, #608 row 110, #610 row 111, #611 row 113, #612 row 112, #613 row 114, #614 row 115, #615 row 116, #616 row 117, #617 row 118, #618 row 119, #619 row 120, #621 row 121, #622 row 122, #623 row 108, #624 row 123, #625 row 124, #626 row 126, #627 row 128, #628 row 127, #629 row 125, #630 row 129, #631 row 132, #632 row 131, #634 row 133, #635 row 130, #638 row 134, #639 row 136, #640 row 135, #641 row 138, #642 row 140, #643 row 141, #644 row 142, #645 row 143, #648 row 144, #649 row 146, #650 row 147, #651 row 148, #652 row 145, #653 row 149, #654 row 150, #656 row 151, #658 row 153, #659 row 152, #660 row 155, #661 row 154, #663 row 156, #664 row 158, #665 row 159, #666 row 157, #667 row 160, #668 row 161, #670 row 163, #672 row 162, #673 row 164, #674 row 165, #675 row 166, #676 row 167, #677 row 169, #678 row 168, #679 row 172, #680 row 171, #681 row 170, #683 row 174, #685 row 175, #686 row 173, #687 row 176, #688 row 100, #689 row 177, #690 row 137, #691 row 178, #692 row 179, #693 row 181, #694 row 180, #695 row 183, #696 row 184, #698 row 186, #699 row 185, #701 row 189, #702 row 190, #703 row 187, #704 row 191, #705 row 192, #706 row 193, #707 row 194, #708 row 195, #709 row 196, #711 row 197, #712 row 201, #713 row 200, #714 row 199, #715 row 188, #716 row 202, #717 row 198, #718 row 203, #719 row 204, #720 row 206, #721 row 205, #722 row 385, #723 row 267, #724 row 386, #725 row 388, #726 row 387, #728 row 125, #729 row 207, #730 row 208, #731 row 209, #733 row 210, #736 row 211, #739 row 212, #740 row 213, #745 row 214, #746 row 215, #748 row 216, #749 row 217, #750 row 218, #753 row 219, #755 row 220, #757 row 221, #759 row 222, #761 row 223, #762 row 224, #765 row 225, #768 row 226, #769 row 227, #770 row 228, #771 row 229, #774 row 230, #777 row 231, #780 row 232, #781 row 233, #782 row 234).
- Open PRs: 232.
- Green PRs: 0 confirmed (last full poll at 10 rows: 6 FAIL / 3 PENDING on first 8; newer PRs unpolled; repo-gates pass).
- Blocked rows: 0.
- Rows remaining: 266.
- Follow-up needed: rustfmt/CI fix pass on red PRs with CI's exact diff (scheduled, not yet started).
