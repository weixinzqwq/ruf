"""Serializable singles model. All defaults below describe synthetic fixtures."""
from __future__ import annotations

from dataclasses import dataclass, field

GRADES = ("attack", "defense", "sp_attack", "sp_defense", "speed", "accuracy", "evasion", "crit")


@dataclass(frozen=True, slots=True)
class Command:
    kind: str
    index: int = 0


@dataclass(frozen=True, slots=True)
class Decision:
    id: int
    kind: str
    sides: tuple[int, ...]
    source: str


@dataclass
class Rules:
    max_rounds: int = 50  # explicit simulation truncation, never a game's win rule
    switch_priority: int = 30
    item_priority: int = 15
    skip_priority: int = 0
    allow_skip: bool = True
    item_heal: int = 40
    item_count: int = 1
    event_budget: int = 4096
    chain_limit: int = 64
    version: str = "singles.synthetic.v1"
    content: str = "example.v1"
    compact: bool = False
    rolls: tuple[int, ...] = (255,)


@dataclass
class Effect:
    id: str
    turns: int
    kind: str = "buff"
    chance: int = 0  # percent for controls
    retain: bool = False
    priority: int = 0
    speed: int = 0
    tick_hp: int = 0
    removable: bool = True
    source: str = ""
    first_tick: int = 0
    trigger: str = ""
    trigger_heal: int = 0
    trigger_energy: int = 0
    charges: int | None = None
    order: int = 0
    amount: int = 0
    tick_hp_pct: int = 0  # signed percent of current HP when this effect ticks

    def __post_init__(self):
        if not self.id or self.turns <= 0 or not 0 <= self.chance <= 100:
            raise ValueError("invalid effect")
        if self.trigger not in ("", "use", "hit", "first_hit", "miss", "damage",
                                "received", "break", "heal", "entry", "end", "end_loss"):
            raise ValueError("unknown reaction")
        if self.charges is not None and self.charges < 1:
            raise ValueError("invalid charges")


@dataclass
class Skill:
    id: int
    name: str
    priority: int
    pp: int | None
    max_pp: int | None = None
    cd: int = 0
    damage: int = 0  # synthetic fixed per-hit fixture; power selects the real formula
    energy: int = 0
    power: int = 0
    special: bool = False
    hits: int = 1
    accuracy: int = 100
    critical: int = 0
    cooldown: int = 0
    bench_cd: bool = False
    cd_on: tuple[str, ...] = ("hit", "miss", "blocked", "used")
    hp_cost: int = 0
    hp_on_hit: bool = False
    sacrifice: bool = False
    no_repeat: bool = False
    extra: bool = False
    combo: int = 0
    combo_on_hit: bool = False
    recoil: int = 0
    heal: int = 0
    shield: int = 0
    buff: Effect | None = None
    debuff: Effect | None = None
    dispel: str = ""
    dispel_turns: int | None = None
    dispel_count: int | None = None
    self_grade: dict[str, int] = field(default_factory=dict)
    hit_grade: dict[str, int] = field(default_factory=dict)
    drain_energy: int = 0
    hit_energy: int = 0
    drain_pp: int = 0
    fixed: int = 0
    convert_to_shield: bool = False
    shield_cap: int = 0
    lifesteal_pct: int = 0
    uses_left: int | None = None
    uses: int = 0
    transform: bool = False
    grade_action: str = ""
    target_attack_grade: int | None = None
    multipliers: dict = field(default_factory=dict)
    passive: bool = False
    element: int | None = None
    universal: bool = False
    hp_cost_pct: int = 0
    grade_bonus: int = 0
    hp_scaling: bool = False
    extra_if_healthier: bool = False
    overflow_limit: int = 0

    def __post_init__(self):
        if self.max_pp is None:
            self.max_pp = self.pp
        if self.hits < 1 or self.combo < 0 or any(x < 0 for x in (
                self.energy, self.hp_cost, self.cd, self.cooldown, self.damage, self.power,
                self.fixed, self.shield, self.heal, self.lifesteal_pct, self.recoil,
                self.drain_energy, self.drain_pp, self.shield_cap)):
            raise ValueError("negative cost, damage or invalid hit count")
        if self.uses_left is not None and self.uses_left < 0:
            raise ValueError("negative uses left")
        if self.grade_action not in ("", "invert", "steal", "clear"):
            raise ValueError("invalid grade action")
        if not (self.hit_grade.keys() | self.self_grade.keys()) <= set(GRADES) | {"all"}:
            raise ValueError("invalid grade")
        if self.pp is not None and not 0 <= self.pp <= self.max_pp:
            raise ValueError("invalid PP")
        if self.power and self.damage:
            raise ValueError("specify power or fixture damage, not both")
        if not 0 <= self.hp_cost_pct <= 100 or self.overflow_limit < 0:
            raise ValueError("invalid HP cost or overflow limit")
        if not 0 <= self.accuracy <= 100 or not 0 <= self.critical <= 100:
            raise ValueError("expected resolved probability in percent")


@dataclass
class Unit:
    uid: str
    name: str
    hp: int
    max_hp: int
    speed: int
    skills: list[Skill]
    energy: int = 2
    shield: int = 0
    shield_max: int = 0
    grades: dict[str, int] = field(default_factory=lambda: dict.fromkeys(GRADES, 0))
    effects: dict[str, Effect] = field(default_factory=dict)
    equipment: tuple[str, ...] = ()
    cards: tuple[str, ...] = ()
    form: int = 0
    level: int = 100
    attack: int = 100
    defense: int = 100
    sp_attack: int = 100
    sp_defense: int = 100
    entry_energy: int = 0
    end_energy: int = 0
    end_effect: Effect | None = None
    end_effect_once: bool = True
    energy_max: int | None = None
    entry_grades: dict[str, int] = field(default_factory=dict)
    end_grades: dict[str, int] = field(default_factory=dict)
    entry_cd: int = 0
    entry_cooldown: int = 0
    extra_entry: bool = False
    entries: int = 0
    counter: int | None = None
    counter_limit: int | None = None
    last_skill: int | None = None
    prevention: int = 0
    revive: int = 0
    block: int = 0
    skill_cap: int | None = None
    hit_cap: int | None = None
    on_use_energy: int = 0
    heal_on_hits: dict[int, int] = field(default_factory=dict)
    transformation: Unit | None = None
    gear_state: dict = field(default_factory=dict)
    passive_id: int = 0
    element: int | None = None
    light: bool = False
    boss: bool = False
    ability_pct: dict[str, int] = field(default_factory=dict)
    ability_flat: dict[str, int] = field(default_factory=dict)
    cannot_switch: bool = False
    bonuses: dict = field(default_factory=dict)
    exile_turns: int = 0

    def __post_init__(self):
        if not self.uid or self.max_hp <= 0 or not 0 <= self.hp <= self.max_hp:
            raise ValueError("invalid unit identity or HP")
        if any(v is not None and v < 0 for v in (
                self.prevention, self.revive, self.block, self.entry_cd, self.entry_cooldown,
                self.counter_limit, self.skill_cap, self.hit_cap, self.speed)):
            raise ValueError("invalid counter, limit or speed")
        if self.energy_max is not None and self.energy_max < self.energy:
            raise ValueError("energy above configured maximum")
        if any(k != v.id for k, v in self.effects.items()):
            raise ValueError("effect key mismatch")
        if len({s.id for s in self.skills}) != len(self.skills):
            raise ValueError("duplicate skill ID on unit")
        if self.counter is not None and not 0 <= self.counter < len(self.skills):
            raise ValueError("counter references invalid skill")
        if self.shield and not self.shield_max:
            self.shield_max = self.shield
        if not 0 <= self.shield <= self.shield_max or self.energy < 0:
            raise ValueError("invalid resource")
        if not self.grades.keys() <= set(GRADES) or any(abs(v) > 6 for v in self.grades.values()):
            raise ValueError("invalid grade")
        self.grades = {**dict.fromkeys(GRADES, 0), **self.grades}


@dataclass
class Action:
    side: int
    uid: str
    command: Command
    source: str = "normal"
    parent: int | None = None
    depth: int = 0
    order: int = 0
