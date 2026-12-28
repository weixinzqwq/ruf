"""Synthetic inputs. Local decoded logs are not required for tests."""

import unittest

from verification.conditional import compare, profile


class ConditionalTests(unittest.TestCase):
    def test_known_profile_and_missing_evidence(self):
        actor = dict(lv=100, ea3="10000#6593", t=39, t1=39, bal="#".join(["6"] * 8),
                     st="ctkbuff_13,suit_1156_4_1,xdwct_41,gqzs_9.0_9.0,"
                        "cbf_1161_999,cbf_1133_4_6,summonerBuffId_1:11", st2="Summoner_1")
        target = dict(ea4="24522", t=42, t1=42, bal="#".join(["-6"] * 8), st="cbf_1132_4")
        self.assertEqual([round(float(x), 2) for x in profile(actor, target, 20)],
                         [19554.25, 21266.38, 22978.50])
        with self.assertRaisesRegex(ValueError, "type matchup"):
            profile(actor, {**target, "t1": 1}, 20)
        with self.assertRaisesRegex(ValueError, "status profile"):
            profile({**actor, "st": ""}, target, 20)

    def test_mismatches_are_reported(self):
        row = compare(dict(hpType=[1, 2] * 3, hpIncList=[-10, -100, -21, -100, -9, -99],
                           hpInc=-340), [10, 15, 20])
        self.assertEqual((row["below"], row["above"], row["fixed_matches"]), (1, 1, 2))
        self.assertEqual(row["first_outside"], {"hit": 2, "observed": 21})
        self.assertFalse(row["hp_inc_matches"])

    def test_misalignment_and_noncritical_are_not_silently_dropped(self):
        for types in ([1], [2, 1], [0, 2]):
            with self.assertRaisesRegex(ValueError, "alternating"):
                compare(dict(hpType=types, hpIncList=[-20, -100], hpInc=-120), [10, 15, 20])
