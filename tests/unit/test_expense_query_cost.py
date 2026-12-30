"""Check measurement validation without launching the expense CLI."""
import json
import unittest

from scripts.verification import expense_query_cost as cost


class QueryCostTest(unittest.TestCase):
    def test_both_paths_match_the_manual_projection(self):
        rows, wire = cost.oracle()
        expected = json.loads(rows)
        self.assertEqual(expected[0], [64, "RN-032", "cancel", 32175, 63])
        self.assertEqual(expected[-1], [1, "RN-001", "post", -1175, None])
        self.assertEqual([row[0] for row in expected], list(range(64, 0, -1)))
        self.assertEqual(len(json.loads(wire["register"])["movements"]), 2048)
        for path, raw in wire.items():
            cost.consume(path, raw, raw, rows)
            with self.assertRaises(ValueError):
                cost.consume(path, raw, raw, cost.encode(expected[::-1]))

    def test_bad_wire_never_counts_as_a_match(self):
        rows, wire = cost.oracle()
        for path, before, after in (
            ("query", b'"after":0', b'"after":false'),
            ("query", b'"through":64', b'"through":64.0'),
            ("query", b'"after":0', b'"after":0,"after":0'),
            ("query", b'32175,63', b'32175,61'),
            ("register", b'"delta_milli":-1015', b'"delta_milli":-1016'),
        ):
            raw = wire[path].replace(before, after, 1)
            with self.assertRaises(ValueError):
                cost.consume(path, raw, wire[path], rows)

    def test_peak_requires_a_single_positive_gnu_time_record(self):
        self.assertEqual(cost.peak(b"rss_kib=4096\n"), 4096)
        for stderr in (b"", b"rss_kib=0\n", b"rss_kib=-1\n", b"rss_kib=1.5\n",
                       b"rss_kib=18446744073709551615\n", b"warning\nrss_kib=4096\n"):
            with self.assertRaises(ValueError):
                cost.peak(stderr)

    def test_pair_deltas_preserve_ties_and_do_not_subtract_independent_medians(self):
        def sample(n):
            return dict(process_wall_ns=n, consumer_wall_ns=1, wall_ns=n + 1,
                        peak_rss_kib=4096, stdout_bytes=4096)

        pairs = [dict(order=cost.order(i), register=sample(10 * (i + 1)), query=sample(n))
                 for i, n in enumerate([20, 20, 22, 39, 40, 80])]
        medians, paired = cost.summarize(pairs)
        self.assertEqual(medians["register"]["process_wall_ns"], 35)
        self.assertEqual(medians["query"]["process_wall_ns"], 30.5)
        self.assertEqual(paired["process_wall_ns"], dict(
            median_query_minus_register=-0.5, query_lower=3, equal=1, query_higher=2))
        for field, bad in (("peak_rss_kib", 0), ("consumer_wall_ns", True), ("wall_ns", 10),
                           ("stdout_bytes", 42)):
            changed = [*pairs[:-1], {**pairs[-1], "query": {**pairs[-1]["query"], field: bad}}]
            with self.assertRaises(ValueError):
                cost.summarize(changed)
        with self.assertRaises(ValueError):
            cost.summarize(pairs[::-1])
        with self.assertRaises(ValueError):
            cost.summarize(pairs[:-1])
