//! Parity oracles for HX013 wall-clock sleep.
//!
//! Mirrors `tests/scripts/test_code_health_sleep_rule.py` @ `a6d60ed`.
//! Covers the sleep shapes, the clock-only condition rule, and the
//! loop-interval ownership rule. Path scoping (`rule_applies`), the
//! grandfathered-verdict suite, and the `tests.waiting` helper behaviour
//! live in the engine and config layers; checks deferred to CI (RULES §0.1).

use hermes_tools::code_health_py_rules_sleep::wall_clock_sleep;

fn hits(src: &str) -> Vec<usize> {
    wall_clock_sleep(src)
}

fn check(src: &str, flagged: bool) {
    let found = hits(src);
    assert_eq!(
        !found.is_empty(),
        flagged,
        "wrong verdict for src:\n{}",
        src
    );
}

#[test]
fn wall_clock_sleep_shapes() {
    let cases: &[(&str, bool)] = &[
        ("import time\ntime.sleep(0.5)\n", true),
        ("import time as t\nt.sleep(0.01)\n", true),
        ("from time import sleep\nsleep(1)\n", true),
        ("from time import sleep as nap\nnap(secs=2)\n", true),
        (
            "import asyncio\nasync def f():\n    await asyncio.sleep(0.05)\n",
            true,
        ),
        (
            "from asyncio import sleep\nasync def f():\n    await sleep(3600)\n",
            true,
        ),
        (
            "import asyncio\ntask = asyncio.create_task(asyncio.sleep(60))\n",
            true,
        ),
        (
            "import time\ndef f(interval):\n    time.sleep(interval)\n",
            true,
        ),
        (
            "import time\nend = time.monotonic() + 2\nwhile time.monotonic() < end:\n    time.sleep(0.1)\n",
            true,
        ),
        (
            "import time\nwhile not done():\n    time.sleep(0.01)\n",
            true,
        ),
        (
            "import time\nend = time.monotonic() + 2\nwhile True:\n    time.sleep(1)\n    if time.monotonic() > end:\n        break\n",
            true,
        ),
        (
            "import time\nend = time.monotonic() + 5\nwhile not done() and time.monotonic() < end:\n    time.sleep(0.05)\n",
            false,
        ),
        (
            "import time\ndef w(p):\n    end = time.monotonic() + 5\n    while time.monotonic() < end:\n        if p():\n            return True\n        time.sleep(0.5)\n",
            false,
        ),
        (
            "import asyncio\nasync def w(p):\n    loop = asyncio.get_running_loop()\n    end = loop.time() + 5\n    while not p():\n        assert loop.time() < end\n        await asyncio.sleep(0.01)\n",
            false,
        ),
        (
            "import asyncio\nasync def settle(r):\n    for _ in range(200):\n        await asyncio.sleep(0.01)\n        if not r.busy:\n            return\n",
            false,
        ),
        (
            "import time\nfor _ in range(5):\n    time.sleep(0.1)\n    tick()\n",
            true,
        ),
        (
            "import time\nfor x in items:\n    time.sleep(0.1)\n    if x.done:\n        break\n",
            true,
        ),
        (
            "import time\nend = time.monotonic() + 5\nwhile not done() and time.monotonic() < end:\n    def cb():\n        time.sleep(1)\n",
            true,
        ),
        ("import threading\nthreading.Event().wait(0.2)\n", true),
        ("import time\ntime.sleep(0)\n", false),
        (
            "import asyncio\nasync def f():\n    await asyncio.sleep(0.0)\n",
            false,
        ),
        (
            "import threading\nev = threading.Event()\nev.wait(1)\n",
            false,
        ),
        ("import threading\nthreading.Event().wait()\n", false),
        ("def sleep(x):\n    return x\nsleep(5)\n", false),
    ];
    for (src, flagged) in cases {
        check(src, *flagged);
    }
}

#[test]
fn condition_must_read_more_than_the_clock() {
    let deadline = "import time\nend = time.monotonic() + 5\n";
    let owned = |tail: &str| format!("{}{}", deadline, tail);
    let cases: Vec<(String, bool)> = vec![
        (
            owned(
                "other = time.monotonic() + 9\nwhile time.monotonic() < end and time.monotonic() < other:\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            owned("while time.monotonic() < end or False:\n    time.sleep(0.1)\n"),
            true,
        ),
        (
            owned("while not time.monotonic() >= end:\n    time.sleep(0.1)\n"),
            true,
        ),
        (
            owned(
                "now = time.monotonic()\nwhile now < end:\n    time.sleep(0.1)\n    now = time.monotonic()\n",
            ),
            true,
        ),
        (
            owned(
                "while True:\n    if time.monotonic() > end and True:\n        break\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            owned("while not done() or time.monotonic() < end:\n    time.sleep(0.1)\n"),
            true,
        ),
        (
            owned("while time.monotonic() < end and not done():\n    time.sleep(0.05)\n"),
            false,
        ),
        (
            owned(
                "now = time.monotonic()\nwhile now < end and not done():\n    time.sleep(0.05)\n    now = time.monotonic()\n",
            ),
            false,
        ),
        (
            owned(
                "while time.monotonic() < end:\n    if done() or time.monotonic() > end:\n        break\n    time.sleep(0.05)\n",
            ),
            false,
        ),
        (
            owned(
                "while time.monotonic() < end:\n    if not r.busy:\n        break\n    else:\n        time.sleep(0.05)\n",
            ),
            false,
        ),
        (
            owned(
                "while True:\n    left = alive()\n    if not left or time.monotonic() >= end:\n        return left\n    time.sleep(0.1)\n",
            ),
            false,
        ),
        (
            "import time\nt = {'at': time.time()}\nwhile time.time() - t['at'] < 0.5:\n    time.sleep(0.005)\n"
                .to_string(),
            true,
        ),
        (
            owned(
                "while time.monotonic() < self.end and time.monotonic() < end:\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            "import asyncio\nasync def drain():\n    end = asyncio.get_event_loop().time() + 0.15\n    while asyncio.get_event_loop().time() < end:\n        await asyncio.sleep(0.01)\n"
                .to_string(),
            true,
        ),
        (
            owned(
                "while True:\n    age = time.time() - path.stat().st_mtime\n    if age > 5:\n        return\n    assert time.monotonic() < end\n    time.sleep(0.02)\n",
            ),
            false,
        ),
        (
            "import time\nnonce = time.time_ns()\npid = spawn(f'x{nonce}')\nend = time.monotonic() + 5\nwhile time.monotonic() < end:\n    if not alive(pid):\n        break\n    time.sleep(0.05)\n"
                .to_string(),
            false,
        ),
        (
            "import time\nfor _ in range(10):\n    try:\n        time.sleep(0.5)\n        break\n    except OSError:\n        pass\n"
                .to_string(),
            true,
        ),
        (
            owned(
                "while time.monotonic() < end:\n    try:\n        return probe()\n    except OSError:\n        time.sleep(0.1)\n",
            ),
            false,
        ),
        (
            "import time\nstart = time.monotonic()\nend = start + 5\nnow = start\nwhile now < end:\n    time.sleep(0.1)\n    now = time.monotonic()\n"
                .to_string(),
            true,
        ),
    ];
    for (src, flagged) in &cases {
        check(src, *flagged);
    }
}

#[test]
fn exit_belongs_to_the_loop_and_interval_to_its_body() {
    let deadline = "import time\nend = time.monotonic() + 5\n";
    let owned = |tail: &str| format!("{}{}", deadline, tail);
    let cases: Vec<(String, bool)> = vec![
        (
            owned(
                "while time.monotonic() < end:\n    for x in items:\n        if x.done:\n            break\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            owned(
                "while time.monotonic() < end:\n    while busy():\n        if ready():\n            break\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            "import time\nfor _ in range(5):\n    for x in items:\n        if x.done:\n            break\n    time.sleep(0.1)\n"
                .to_string(),
            true,
        ),
        (
            owned(
                "while time.monotonic() < end:\n    def check():\n        if done():\n            return True\n    time.sleep(0.1)\n",
            ),
            true,
        ),
        (
            "import time\nfor _ in range(3):\n    if ready():\n        break\nelse:\n    time.sleep(1)\n"
                .to_string(),
            true,
        ),
        (
            owned("while not done() and time.monotonic() < end:\n    pass\nelse:\n    time.sleep(1)\n"),
            true,
        ),
        (
            owned(
                "while not done() and time.monotonic() < end and time.sleep(1) is None:\n    pass\n",
            ),
            true,
        ),
        (
            "import time\nfor i in range(n):\n    if i == 0:\n        for _ in range(400):\n            if ready():\n                break\n            time.sleep(0.005)\n    else:\n        time.sleep(0.05)\n"
                .to_string(),
            true,
        ),
        (
            "import time\nfor _ in range(50):\n    try:\n        if ready():\n            break\n    except OSError:\n        pass\n    time.sleep(0.05)\n"
                .to_string(),
            false,
        ),
        (
            "import time\nfor _ in range(50):\n    with lock:\n        if ready():\n            break\n    time.sleep(0.05)\n"
                .to_string(),
            false,
        ),
        (
            "import time\ndef w():\n    for _ in range(50):\n        for x in items:\n            if x.done:\n                return x\n        time.sleep(0.05)\n"
                .to_string(),
            false,
        ),
        (
            "import time\nfor _ in range(50):\n    for x in items:\n        pass\n    else:\n        if ready():\n            break\n    time.sleep(0.05)\n"
                .to_string(),
            false,
        ),
        (
            owned(
                "while not done() and time.monotonic() < end:\n    for x in items:\n        x.poke()\n    time.sleep(0.05)\n",
            ),
            false,
        ),
    ];
    for (src, flagged) in &cases {
        check(src, *flagged);
    }
}
