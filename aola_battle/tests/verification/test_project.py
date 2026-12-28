from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit
from aola_battle.replay import record
from verification.project import recorded_damage, simulated_damage
from verification.differential import compare


class ProjectionTests(TestCase):
    def test_release_projection(self):
        skill = Skill(88,"test",8,1,damage=90,fixed=5,hits=2)
        game = Battle([[Unit("p1","A",500,500,1,[skill])],[Unit("p2","B",500,500,1,[])]], Rules())
        game.step({0:Command("skill"),1:Command("skip")},1)
        data = record(game)
        expected = recorded_damage([dict(kind="release",source_line=30,battle_id="demo",
            actor="p1",skill_id=88,segments=[
                dict(entity="p2",hpIncList=[-90,-5,-90,-5]),dict(entity="p1",hpIncList=[5])])])
        predicted = simulated_damage(data)
        result = compare(expected,predicted)
        self.assertEqual(result["field_match_rate"],1.0)
        self.assertIsNone(result["first"])
        expected[0]["losses"][2] += 1
        self.assertEqual(compare(expected,predicted)["first"]["field"],"losses[2]")
        data["events"][-1]["phase"]="changed"
        with self.assertRaises(ValueError):
            simulated_damage(data)
