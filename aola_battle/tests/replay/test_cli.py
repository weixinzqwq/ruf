from contextlib import redirect_stdout
from io import StringIO
from unittest import TestCase
from unittest.mock import patch

from aola_battle import demo
from aola_battle.__main__ import run
from aola_battle.replay import record


class ConsoleTests(TestCase):
    def test_play_shows_decisions_without_changing_the_match(self):
        out = StringIO()
        with patch("builtins.input", side_effect=["invalid", "0"] + ["1"] * 50), redirect_stdout(out):
            match = run(demo(7), play=True)
        self.assertEqual(record(match), record(run(demo(7))))
        for label in ("我方巡风", "对方巡风", "破阵", "选择替补", "护盾吸收", "反击", "我方获胜"):
            self.assertIn(label, out.getvalue())

    def test_truncation_has_no_winner(self):
        out = StringIO()
        with patch("builtins.input", return_value="1"), redirect_stdout(out):
            run(demo(7, max_rounds=1), play=True)
        self.assertIn("模拟回合上限", out.getvalue())
        self.assertNotIn("获胜", out.getvalue())
