package {
    import flash.display.Sprite;
    import probe.GameEffects;
    import probe.external.ExternalInterface;
    public class MyProEffectsProbe extends Sprite {
        public function MyProEffectsProbe() {
            var p:GameEffects = new GameEffects();
            var layer:Sprite = new Sprite();
            p.petMCList[p._locaId] = layer.addChild(new Sprite());
            function sample(label:String):void {
                p.events = [];
                p._petContainer.scaleX = 0.25;
                p._petContainer.scaleY = 0.5;
                p.hit(); p.heal();
                for each (var v:int in [-2, 0, 2]) { p._hpInc = v; p.multi(); }
                p.appear(); p.change(11); p.transform();
                p.onPetChange(0, p.petMCList[p._locaId]);
                p.events.push("scale=" + p._petContainer.scaleX + "/" + p._petContainer.scaleY);
                p.critical(); p.skill(); p.next();
                trace(label + " " + p.events.join(",") + " delay=" + p.delay());
            }
            sample("default");
            ExternalInterface.flags.aolaHideBattleDamage = true; sample("damage");
            ExternalInterface.flags.aolaHideBattleDamage = false;
            ExternalInterface.flags.aolaHideBattleHealing = true; sample("healing");
            ExternalInterface.flags.aolaHideBattleHealing = false;
            ExternalInterface.flags.aolaSkipBattleAnimations = true; sample("attack-only");
            ExternalInterface.flags.aolaSkipBattleAnimations = false;
            ExternalInterface.flags.aolaSkipPetSwitchAnimations = true; sample("replacement-only");
            ExternalInterface.flags.aolaSkipBattleAnimations = true; sample("both");
            ExternalInterface.flags.aolaHideBattleDamage = true;
            ExternalInterface.flags.aolaHideBattleHealing = true; sample("all");
            ExternalInterface.available = false; sample("host-absent");
            ExternalInterface.available = true; ExternalInterface.fail = true; sample("host-error");
        }
    }
}
package probe.external {
    public class ExternalInterface {
        public static var available:Boolean = true;
        public static var fail:Boolean = false;
        public static var flags:Object = {};
        public static function call(name:String):* {
            if (fail) throw new Error("fixture host error");
            return flags[name];
        }
    }
}
package probe {
    import flash.display.Sprite;
    public class GameEffects {
        public var events:Array = [];
        public var _hpInc:int;
        public var skillBS:int = 1, _bus:int = 2, _skillParams:int = 3;
        public var fightPanel:GameEffects = this;
        public var locaId:int = 3, _locaId:int = 3;
        public var petMCList:Array = [];
        public var _petContainer:Sprite = new Sprite();
        public function hit():void { events.push("d"); }
        public function heal():void { events.push("h"); }
        public function multi():void { events.push("m" + _hpInc); }
        public function appear():void { events.push("appearMovie"); }
        public function change(slot:int):void { events.push("switchMovie"); }
        public function transform(event:Object = null, previous:Sprite = null):void { events.push("transformMovie"); }
        public function onPetChange(index:int, previous:Sprite):void { events.push("transformTween"); }
        public function critical():void { events.push("criticalMovie"); }
        public function skill():void { events.push("skillMovie"); }
        public function next():void { events.push("turnMovie"); }
        public function delay():int { return 16; }
        public function dispatchGotPet(slot:int):void { events.push("gotPet" + slot); }
        public function onSwitchEnd(slot:int):void { events.push("switchEnd" + slot); }
        public function onEffectMoviePlayed():void { events.push("transformEnd"); }
        public function refreshInfos():void { events.push("refresh"); }
        public function setBS(n:int):void { events.push("bs" + n); }
        public function setBackGroundUp(n:int):void { events.push("bg" + n); }
        public function setPetUp(n:int):void { events.push("up" + n); }
        public function handleSkillEnd():void { events.push("skillEnd"); }
        public function handle():void { events.push("turnEnd"); }
    }
}
package mmo.petfightnew.common.manager {
    public class FightFrameRateManager {
        public static var instance:FightFrameRateManager = new FightFrameRateManager();
        public function correctFrameRate():void { trace("correct-rate"); }
    }
}
