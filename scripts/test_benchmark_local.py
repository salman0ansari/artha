import csv
import datetime as dt
import tempfile
import unittest
from pathlib import Path

from benchmark_local import HEADER, SOURCE, budget, fixture, money, weekdays


class BenchmarkFixtureTests(unittest.TestCase):
    def test_dataset_shape_order_and_provenance(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "invented.csv"
            fixture(path, 3, 7)
            with path.open(newline="", encoding="utf-8") as handle:
                rows = list(csv.reader(handle))
            self.assertEqual(tuple(rows[0]), HEADER)
            self.assertEqual(len(rows), 22)
            self.assertEqual(rows[1][0], "NSE:ARTHAFIX00001")
            self.assertEqual(rows[-1][0], "NSE:ARTHAFIX00003")
            self.assertTrue(all(row[-1] == SOURCE for row in rows[1:]))
            for row in rows[1:]:
                self.assertTrue(row[4] <= row[2] <= row[3])
                self.assertTrue(row[4] <= row[5] <= row[3])
            with self.assertRaises(FileExistsError):
                fixture(path, 1, 1)

    def test_bounds_and_formatting(self):
        for symbols, sessions in [(0, 1), (1, 0), (5_001, 1), (500, 2_001)]:
            with self.subTest(symbols=symbols, sessions=sessions):
                with self.assertRaises(ValueError):
                    budget(symbols, sessions)
        budget(2_000, 500)
        self.assertEqual(money(60102), "601.02")
        dates = [dt.date.fromisoformat(day) for day in weekdays(20)]
        self.assertEqual(len(set(dates)), 20)
        self.assertTrue(all(date.weekday() < 5 for date in dates))


if __name__ == "__main__":
    unittest.main()
