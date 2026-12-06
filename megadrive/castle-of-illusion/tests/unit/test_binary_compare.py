from compare import compare, diff_regions, RegionMap


def test_identical():
    r = compare(b"abcd", b"abcd")
    assert r["identical"] and r["first_difference"] is None
    assert r["matching_percent"] == 100.0


def test_regions_and_first_difference():
    ref = bytes(range(16))
    cand = bytearray(ref)
    cand[3] ^= 1
    cand[4] ^= 1
    cand[10] ^= 1
    r = compare(ref, bytes(cand))
    assert r["regions"] == [(3, 5), (10, 11)]
    assert r["first_difference"] == 3
    assert r["differing_bytes"] == 3
    assert abs(r["matching_percent"] - 100 * 13 / 16) < 1e-9


def test_size_mismatch_reports_tail():
    r = compare(b"abcdef", b"abc")
    assert not r["size_match"]
    assert r["regions"] == [(3, 6)]


def test_merge_gap():
    assert diff_regions(b"aaaaa", b"baaab", merge_gap=3) == [(0, 5)]


def test_region_map_lookup():
    m = RegionMap([{"start": 0, "end": 4, "name": "a", "kind": "code"},
                   {"start": 4, "end": 10, "name": "b", "kind": "data"}])
    assert m.lookup(5)["name"] == "b"
    assert [e["name"] for e in m.overlapping(3, 6)] == ["a", "b"]
    assert m.lookup(10) is None
