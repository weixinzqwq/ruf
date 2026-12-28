from unittest import TestCase
from aola_battle import Battle, Command, Skill, Rules, Unit, Effect
from aola_battle.content.catalog import holy_sacrifice, boss_strike
from aola_battle.replay import record, replay


class ContentTests(TestCase):
    def test_h01_h04_h16_h17_h19_h20_h21_h22_h25_h26(self):
        for hp,maximum,result in [(300,400,(360,400)),(30,80,(90,180)),(380,400,(400,400))]:
            new = Unit("next","星神之躯",1,1,200,[
                Skill(330083,"test",1,6,damage=5),Skill(9,"same",2,6)],
                form=5673,effects={"equip":Effect("equip",999)})
            u = Unit("a","凡世之躯",60,100,100,[
                Skill(9,"same",2,1,max_pp=6,cd=2),holy_sacrifice(10,1)],
                grades={"attack":2},energy=3,form=5672,transformation=new,
                effects={"equip":Effect("equip",998),"x":Effect("x",2),"long":Effect("long",11)})
            ally = Unit("ally","ally",hp,maximum,5,[],grades={"attack":3},revive=1,
                        effects={"x":Effect("x",5),"y":Effect("y",10),"z":Effect("z",11)})
            bench = [Unit("ko","ko",0,1,1,[]),ally,Unit("reserve","late",500,500,8,[])]
            b = Battle([[u,*bench],[Unit("t","t",100,100,70,[])]],Rules())
            b.step({0:Command("skill",1),1:Command("skip")},1)
            x = b.current(0)
            self.assertEqual((x.hp,x.max_hp),result)
            self.assertEqual(x.form,5673)
            self.assertEqual([y.hp for y in b.teams[0][1:]],[0,0,500])
            self.assertEqual(x.energy,3)
            self.assertEqual(x.grades["attack"],5)
            self.assertEqual({k:v.turns for k,v in x.effects.items()},{"equip":999,"x":2,"y":10})
            self.assertEqual([(s.pp,s.cd) for s in x.skills],[(6,0),(1,2)])
            self.assertEqual((b.request.kind,b.request.sides),("extra",(0,)))
            replay(record(b))
            b.step({0:Command("skill")},2)
            self.assertEqual(x.skills[0].pp,5)
            self.assertEqual(b.current(1).hp,95)
            replay(record(b))

    def test_h03_once_even_on_failure(self):
        x = Unit("a","a",100,100,100,[holy_sacrifice(1,2,energy=2)])
        b = Battle([[x],[Unit("b","b",1,1,1,[])]],Rules())
        b.step({0:Command("skill"),1:Command("skip")},1)
        self.assertEqual(b.current(0).skills[0].uses_left,0)
        self.assertEqual(b.current(0).energy,0)
        self.assertNotIn(Command("skill"),b.legal(0))
        replay(record(b))

    def test_400019_integrated_direct_fixed_shield(self):
        mult = dict(attack_factor=1.06, defense_factor=.85, before_grade=2317,
                    heaven_sword=True, R=2.8,cd=2.1,X=1.5,Y=.74,Z=1.06,resistance=.2)
        skill = boss_strike(1,3,3,multipliers=mult,critical=100,accuracy=100)
        u = Unit("a","a",100,100,1,[skill],sp_attack=16593,grades={"sp_attack":6},
                 shield=19950,shield_max=20000)
        t = Unit("t","t",100000,100000,1,[],sp_defense=24522,grades={"sp_defense":-6})
        b = Battle([[u],[t]],Rules(rolls=(236,)))
        b.step({0:Command("skill"),1:Command("skip")},1)
        self.assertEqual(b.current(0).shield,20000)
        self.assertEqual(b.current(1).hp,100000-3*(21266+100))
        replay(record(b))
