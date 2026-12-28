import io
import json
import unittest

from extractors.config import convert, extract


class TestConfig(unittest.TestCase):
    def test_variant_tables_conflicts_and_failures(self):
        source = r'''public static const pmSkillMap:Object = {
"1":new PMSkill("1","","","a, \"b\""
,"old","","","-1"),
"1":new PMSkill("1","","","a, \"b\"","old","","","-1"),
};
public static const pmSkillMap1:Object = {
"1":new PMSkill("1","other"),
"2":new PMSkill("2"
};
public static const pmDataMap1:Object = {
"1":new PMData("1","pet")
};'''
        def run():
            stream = io.StringIO()
            summary = extract(source.splitlines(), stream)
            return summary, [json.loads(line) for line in stream.getvalue().splitlines()]
        summary, rows = run()
        self.assertEqual((summary, rows), run())
        self.assertEqual(summary["counts"], dict(input=5, skill=1, pet=1, duplicate=1, conflict=1, failed=1))
        self.assertEqual(summary["issues"][-1]["line"], 8)
        self.assertEqual(rows[0]["raw"][7], "-1")
        self.assertEqual(rows[0]["values"]["power"], -1)
        self.assertEqual(rows[0]["values"]["name"], 'a, "b"')
        self.assertIsNone(rows[0]["values"]["hitRate"])

    def test_runtime_indices(self):
        raw = [str(n) for n in range(43)]
        raw[29] = "-1"
        values = convert("pmSkillMap", '"0":new PMSkill('+json.dumps(raw)[1:-1]+')')[2]
        self.assertEqual([values[k] for k in ("singlePower", "doublePower", "cd")], [27, 28, 42])
        self.assertTrue(values["isPassiveSkill"])
