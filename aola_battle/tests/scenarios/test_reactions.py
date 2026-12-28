"""Single-slot reactions, replacement and immediate prevention vs. final death."""
from unittest import TestCase

from aola_battle import Battle, Command, Skill, Rules, Unit, Effect, ResolutionError
from aola_battle.replay import record, replay

A = Command("skill")
WAIT = Command("skip")


def attack(b, first=A, second=WAIT):
    b.step({s:(first,second)[s] for s in b.request.sides},b.request.id)


def unit(uid, dmg=1, **opts):
    values = dict(hp=100,max_hp=100,speed=60,skills=[Skill(1,"a",5,3,damage=dmg)])
    return Unit(uid,uid,**(values | opts))


def log(b, kind):
    return [e for e in b.events if e["kind"]==kind]


class Reactions(TestCase):
    def test_s02_g05_damage_even_when_shielded(self):
        a = unit("a",effects={"gain":Effect("gain",2,trigger="damage",trigger_energy=1)},
                 skills=[Skill(1,"a",9,3,damage=5,hits=3)])
        t = unit("t",counter=0,shield=10,effects={"break":Effect("break",2,trigger="break",trigger_energy=3)})
        b = Battle([[a],[t]],Rules())
        attack(b)
        self.assertEqual((b.current(0).energy,b.current(1).energy),(5,5))
        self.assertEqual([e["hp"] for e in log(b,"hit")],[100,100,95,99])
        self.assertEqual([e["source"] for e in log(b,"action")],["normal","counter","normal"])
        replay(record(b))

    def test_s06_once_before_reentrant_heal(self):
        def build(charges):
            actor = unit("a",hp=1,skills=[Skill(1,"a",8,2,heal=5)],
                         effects={"hot":Effect("hot",1,trigger="heal",trigger_heal=3,charges=charges)})
            return Battle([[actor],[unit("b")]],Rules(chain_limit=3))
        b = build(1)
        attack(b)
        self.assertEqual(b.current(0).hp,9)
        self.assertEqual(len(log(b,"trigger")),1)
        with self.assertRaises(ResolutionError):
            attack(build(None))

    def test_d01_d02_m03_m09_m10(self):
        for hits, start, save, heal, hp in [(1,10,0,{},0),(2,10,0,{2:5},5),
                                             (3,10,0,{2:5},0),(3,10,1,{},0)]:
            u = unit("a",skills=[Skill(1,"a",9,2,hits=hits,damage=10)])
            v = unit("b",hp=start,prevention=save,heal_on_hits=heal)
            b = Battle([[u],[v]],Rules())
            attack(b)
            self.assertEqual(b.teams[1][0].hp,hp)
            self.assertEqual(len(log(b,"hit")),hits)
            self.assertEqual(sum(d["prevented"] for d in log(b,"damage")),save)
            self.assertEqual(len(log(b,"faint")),int(hp==0))
            replay(record(b))
        b = Battle([[unit("a",150,speed=90)],[unit("b",revive=1,counter=0)]],Rules())
        attack(b,A,A)
        self.assertEqual([e["uid"] for e in log(b,"use")],["a","b","b"])
        self.assertEqual(len(log(b,"revive")),1)
        self.assertEqual(b.current(1).skills[0].pp,2)

    def test_m06_m07_m12_mid_round_clone(self):
        # Combo finishes its previous target, then both queued counters retarget the same slot.
        a = unit("a",hp=8,speed=100,skills=[Skill(1,"double",10,2,damage=2,combo=1)])
        v = unit("t",10,counter=0,speed=10)
        b = Battle([[a,unit("alt"),unit("third")],[v]],Rules())
        attack(b)
        self.assertEqual((b.request.kind,b.request.sides,b.completed),("replace",(0,),0))
        self.assertEqual([e["source"] for e in log(b,"use")],["normal","combo","counter"])
        for i in [1,2]:
            c = b.clone()
            attack(c,Command("switch",i))
            self.assertEqual(c.current(0).hp,90)
            self.assertEqual(log(c,"hit")[-1]["target"],c.current(0).uid)
            self.assertEqual(c.completed,1)
            replay(record(c))
        self.assertEqual(b.active[0],-1)
        b = Battle([[unit("x",150,speed=100)],[unit("y",counter=0),unit("z")]],Rules())
        attack(b,A,A)
        self.assertEqual(len(log(b,"cancel")),2)
        attack(b,WAIT,Command("switch",1))
        self.assertEqual([e["uid"] for e in log(b,"use")],["x"])
        self.assertEqual(b.current(1).uid,"z")

    def test_d04_d05_d06_d07_d09(self):
        for reserves,revive,expected in [(False,0,(-1,-1)),(False,1,(1,-1)),(True,0,None)]:
            x = unit("x",revive=revive,skills=[Skill(1,"s",11,1,recoil=100,damage=100)])
            teams = [[x],[unit("y")]]
            if reserves:
                teams[0].append(unit("x1"))
                teams[1].append(unit("y1"))
            b = Battle(teams,Rules())
            attack(b)
            self.assertEqual(b.result,expected)
            if reserves:
                self.assertEqual(b.request.sides,(0,1))
                order = b.entry_order
                b.step({1:Command("switch",1),0:Command("switch",1)},b.request.id)
                self.assertEqual([e["side"] for e in log(b,"switch")],list(order)*2)
                self.assertEqual([e["uid"] for e in log(b,"end_passive")],
                                 [b.current(i).uid for i in order])
                self.assertEqual(b.draws,1)
            replay(record(b))

    def test_d08_revive_passive_cd(self):
        for cd,expected in [(0,2),(3,1)]:
            b = Battle([[unit("a",100)],[unit("b",entry_energy=1,entry_cooldown=cd,revive=1)]],Rules())
            attack(b)
            self.assertEqual(b.current(1).energy,2+expected)

    def test_replacement_at_end_does_not_tick_again(self):
        u = unit("a",effects={"dot":Effect("dot",1,tick_hp=-100)})
        b = Battle([[u,unit("alt",end_energy=2)],[unit("y")]],Rules())
        attack(b,WAIT)
        self.assertEqual((b.request.kind,b.completed),("replace",1))
        attack(b,Command("switch",1))
        self.assertEqual(b.current(0).energy,2)
        self.assertEqual((b.round,len(log(b,"round_end"))),(2,1))
        replay(record(b))
