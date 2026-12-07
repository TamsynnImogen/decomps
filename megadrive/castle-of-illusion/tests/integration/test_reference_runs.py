"""Reference runs (docs/build-and-verify.md, "Reference runs"): the
recordings of the original game that the native engine is compared with.
Re-records a few scenarios and checks they match the committed digests
(the full set: `make reference-check`)."""

import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "trace_analyser"))


@pytest.fixture(scope="module")
def host(rom):
    import libretro_host
    try:
        libretro_host.find_core()
    except FileNotFoundError as e:
        pytest.skip(str(e))
    import reference_runs
    return reference_runs.host()


def test_every_scenario_has_a_digest():
    import reference_runs
    names = {sc["name"] for sc in reference_runs.scenarios()}
    hashes = json.loads(reference_runs.HASHES.read_text())
    assert names == set(hashes)


@pytest.mark.parametrize("name", ["forest_moves", "stage_00_idle", "boss_0_5"])
def test_recording_matches_digest(host, name):
    import reference_runs
    sc = next(s for s in reference_runs.scenarios() if s["name"] == name)
    text = reference_runs.record(host, sc)
    assert reference_runs.digest(text) == json.loads(reference_runs.HASHES.read_text())[name]


def test_diff_finds_first_difference(host, tmp_path):
    import reference_diff
    import reference_runs
    sc = next(s for s in reference_runs.scenarios() if s["name"] == "forest_moves")
    lines = reference_runs.record(host, sc).splitlines()
    frames = [json.loads(x) for x in lines[1:]]
    changed = [dict(f) for f in frames]
    changed[200] = dict(changed[200], player=list(changed[200]["player"]))
    changed[200]["player"][4] += 1
    res, n = reference_diff.compare(frames, changed, ["player.x", "player.y"])
    assert res["player.x"] == (200, 1) and res["player.y"] == (None, 0) and n == sc["frames"]
