#!/usr/bin/env python3
"""Capture oracle provider wire fixture (H0 task 4).

Builds the OpenAI chat request payload via the oracle's own transport
(ChatCompletionsTransport.build_kwargs) and captures the exact kwargs a
client.chat.completions.create() call would receive — intercepted with
unittest.mock, so zero HTTP happens. Also records the typed-error mapping
location for H2.

Writes verification/oracle/results/provider.json (unredacted dummy key
only in env, never in fixture). redact.py turns it into
verification/fixtures/provider.json.
"""
from __future__ import annotations

import json
import os
import sys
import tempfile
from unittest.mock import MagicMock, patch

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir() -> str:
    want = ""
    with open(os.path.join(REPO, "upstream", "PINNED")) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                want = line.split("=", 1)[1].strip()
                break
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


FIXED_MESSAGES = [{"role": "user", "content": "Reply with exactly: ok"}]


def main() -> int:
    os.environ["HERMES_HOME"] = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from agent.transports.chat_completions import ChatCompletionsTransport

    transport = ChatCompletionsTransport()
    kwargs = transport.build_kwargs("gpt-4o-mini", FIXED_MESSAGES, timeout=30.0)

    # Intercept the create() call shape without any HTTP.
    fake = MagicMock()
    with patch.object(fake.chat.completions, "create") as m:
        fake.chat.completions.create(**kwargs)
        captured_keys = sorted(m.call_args.kwargs.keys())

    # Typed-error mapping pointer for H2 (static import, no network).
    import agent.error_classifier as ec  # noqa: F401

    fixture = {
        "provenance": {
            "script": "verification/oracle/capture_provider.py",
            "transport": "agent/transports/chat_completions.py:499 build_kwargs",
            "create_sites": [
                "agent/chat_completion_headers.py:26,29",
                "agent/chat_completion_helpers.py:2875 (stream)",
                "agent/auxiliary_client.py:6879,6885,6901",
            ],
            "interception": "unittest.mock.patch on create(); no HTTP",
            "model": "gpt-4o-mini",
        },
        "request": {
            "url_shape": "{base_url}/chat/completions (client.base_url)",
            "headers_shape": "authorization: Bearer <REDACTED>, default_headers per profile",
            "body": kwargs,
            "captured_create_keys": captured_keys,
        },
        "messages": FIXED_MESSAGES,
        "typed_errors": {
            "classifier": "agent/error_classifier.py:1205 classify_api_error",
            "reasons": [r for r in dir(ec.FailoverReason) if not r.startswith("_")],
        },
        "streaming": "blocked: no live provider; stream shape comes from H3 live turn",
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "provider.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, default=str)
        f.write("\n")
    print(f"wrote {out} (body keys: {sorted(kwargs.keys())})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
