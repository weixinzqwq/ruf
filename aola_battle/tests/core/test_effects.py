from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.replay import record, replay


def create(*fx, skill=None, **opts):
    u = Unit("a","a",50,100,200,[skill or Skill(11,"test",5,5)],effects={e.id:e for e in fx},**opts)
    v = Unit("b","b",100,100,100,[Skill(12,"test",3,5,damage=5)])
    return Battle([[u],[v]],Rules(),seed=5)


def use(b, action="skill", foe="skip"):
    b.step({0:Command(action),1:Command(foe)},b.request.id)


class Effects(TestCase):
    def test_b01_b02_b09(self):
        b = create(skill=Skill(1,"a",2,1,buff=Effect("hot",1,tick_hp=5)))
        use(b)
        self.assertEqual((b.current(0).hp,b.current(0).effects),(55,{}))
        for turns in (1,3):
            c = create(Effect("hot",1), end_effect=Effect("hot",turns,tick_hp=5))
            use(c)
            self.assertEqual(c.current(0).effects["hot"].turns, turns)
            d = c.clone()
            for _ in range(turns):
                use(d)
            self.assertEqual(d.current(0).hp,50+5*turns)
            self.assertFalse(d.current(0).effects)
            replay(record(d))

    def test_end_status_expiration_barrier(self):
        a, z = Effect("no_heal",1), Effect("hot",1,tick_hp=25)
        for order in [(a,z),(z,a)]:
            b = create(*order)
            use(b)
            self.assertEqual(b.current(0).hp,50)

    def test_b03_b04_replace_not_extend(self):
        for n in (2,5):
            b = create(Effect("x",n,source="b"),skill=Skill(1,"test",9,1,buff=Effect("x",3)))
            use(b)
            x = b.current(0).effects["x"]
            self.assertEqual((x.turns,x.source),(2,"a"))

    def test_b10_b11_b15_b19(self):
        for limit,left in [(3,{"4","999"}),(None,set())]:
            b = create(skill=Skill(1,"test",9,1,dispel="buff",dispel_turns=limit))
            t = b.current(1)
            for n in (2,3,4,999):
                b._effect(t,Effect(str(n),n),"b")
            b._effect(t,Effect("sleep",2,"control"),"b")
            use(b)
            self.assertEqual(set(t.effects),left | {"sleep"})
            self.assertEqual(t.effects["sleep"].turns,1)
        b = create(Effect("sleep",2,"control",0),Effect("slow",5,"debuff"),
                   skill=Skill(1,"test",9,1,dispel="debuff",dispel_turns=3))
        use(b)
        self.assertEqual(set(b.current(0).effects),{"slow"})

    def test_b12_b13_all_control_results_cached(self):
        for x in (0,100):
            for y in (0,100):
                b = create(Effect("a",3,"control",x),Effect("z",3,"control",y),counter=0)
                draws = b.draws
                for _ in range(4):
                    b.legal(0)
                self.assertEqual(draws,b.draws)
                use(b,foe="skill")
                self.assertEqual([e["cached"] for e in b.events if e["kind"]=="control"],
                                 [False,False,True,True])
                self.assertEqual(b.current(0).skills[0].pp,5 if x or y else 4)
                replay(record(b))

    def test_b14_b17_b18_same_id_reapply(self):
        b = create(Effect("sleep",2,"control",100))
        u = b.current(0)
        t = b.current(1)
        self.assertTrue(b._controlled(u))
        b._effect(t,Effect("sleep",2,"control",0),"b")
        self.assertFalse(b._controlled(t))
        del u.effects["sleep"]
        b._book(u,"test_cleanse")
        self.assertFalse(b._controlled(u))
        b._effect(u,Effect("sleep",2,"control",0),"b")
        self.assertTrue(b._controlled(u))
        b._effect(u,Effect("new",3,"control",0),"b")
        self.assertTrue(b._controlled(u))
        self.assertIn(("a","new"),b.control)
        use(b)
        self.assertFalse(b._controlled(u))

    def test_s03_steal_protect_lock_invert(self):
        for flag, operation, result in [("protect","steal",(0,3)),("lock","invert",(0,3)),
                                        ("","steal",(3,0)),("","invert",(0,-3))]:
            b = create(skill=Skill(1,"test",9,1,grade_action=operation))
            u,t = b.current(0),b.current(1)
            b._grades(t,{"speed":3},"fixture")
            if flag:
                b._effect(t,Effect(flag,2),"b")
            use(b)
            self.assertEqual((u.grades["speed"],t.grades["speed"]),result)

    def test_s04_healing(self):
        for key,expected in [("no_heal",50),("reverse_heal",1),("none",100)]:
            b = create(Effect(key,2),skill=Skill(1,"heal",9,2,heal=90),prevention=1)
            use(b)
            self.assertEqual(b.current(0).hp,expected)
            b.audit()
