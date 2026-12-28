"""Known 400019 effects only. Event ordering belongs to the caller."""

from dataclasses import dataclass, replace

from .direct import HitInput
from .settlement import DamageTrace, Trace, UnresolvedRule, exact


def boss_400019(hit: HitInput) -> HitInput:
    """Apply the skill's boss modifiers to operands excluding those two effects."""
    if exact(hit.b):
        # With additive power present, doubling before/after addition is no longer equivalent.
        raise UnresolvedRule("R05", "400019 with additive power", "power order", "P,W")
    return replace(hit, a=2 * exact(hit.a), Y=1 + exact(hit.Y))


@dataclass(frozen=True, slots=True)
class TransferTrace(Trace):
    nominal: int
    shield_before: int
    gained: int
    shield_after: int


FIXED_400019 = 100


def transfer_400019(fixed: DamageTrace, shield: int) -> TransferTrace:
    """Called once per hit after independently settling the attached fixed debit."""
    if fixed.amount != FIXED_400019 or type(shield) is not int or shield < 0:
        raise ValueError("expected one 400019 fixed debit and current allied shield")
    if fixed.lost != FIXED_400019:
        raise UnresolvedRule("R05-14", "partial fixed HP loss", "400019 conversion",
                             "shield_after", "attacker")
    gained = min(fixed.lost, max(0, 20_000 - shield))
    return TransferTrace(fixed.amount, shield, gained, shield + gained)
