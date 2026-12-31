package aola.tools {
    import flash.display.DisplayObjectContainer;
    import flash.display.MovieClip;
    import flash.display.Sprite;
    import flash.events.MouseEvent;
    import flash.text.TextField;
    import flash.text.TextFormat;

    public final class WxTraitMaterials extends Sprite {
        private static const KEY:String = "wxTraitMaterials";
        private var action:Function;
        private var count:TextField;
        private var priority:Sprite = new Sprite();
        private var mode:TextField;
        private var traitsFirst:Boolean = false;

        // Keep the choice local to this dialog, including when the user switches pages.
        public static function choose(cards:Array, target:Object, selected:Array, anchor:MovieClip):void {
            var button:WxTraitMaterials = anchor.parent.getChildByName(KEY) as WxTraitMaterials;
            var remaining:int = target.petcard2Material.fullELevelExperience - target.experience;
            selected.length = 0;
            var fruit:Array = [], green:Array = [], blue:Array = [];
            var card:Object;
            for each (card in cards) {
                if (card.serial == target.serial || card.usedUp != 0 || card.quantity <= 0) continue;
                var kind:Object = card.petcard2Material;
                if (kind.isGold || card.absorbedExp <= 0) continue;
                if (kind.level == 6) fruit.push(card);
                if (kind.level == 3) green.push(card);
                if (kind.level == 4) blue.push(card);
            }
            var groups:Array = button.traitsFirst ? [green, blue, fruit] : [fruit, green, blue];
            for each (var group:Array in groups) {
                group.sortOn("absorbedExp", Array.NUMERIC);
                for each (card in group) {
                    if (remaining <= 0) return;
                    selected.push(card.serial);
                    remaining -= card.absorbedExp;
                }
            }
        }

        public static function sync(anchor:MovieClip, chooseAction:Function, selected:Array, busy:Boolean):void {
            var host:DisplayObjectContainer = anchor.parent;
            var button:WxTraitMaterials = host.getChildByName(KEY) as WxTraitMaterials;
            if (!button) {
                button = new WxTraitMaterials(chooseAction);
                button.x = Math.round(anchor.getBounds(host).right - 130);
                button.y = Math.round(anchor.getBounds(host).bottom + 6);
                host.addChild(button);
                button.priority.x = Math.round(anchor.getBounds(host).left - 122);
                button.priority.y = Math.round(anchor.getBounds(host).top);
                host.addChild(button.priority);
            }
            button.count.text = "跨页选材 · " + selected.length + "张";
            button.mode.text = button.traitsFirst ? "特性优先" : "能量果优先";
            button.mouseEnabled = button.priority.mouseEnabled = !busy;
            button.alpha = button.priority.alpha = busy ? 0.55 : 1;
        }

        public function WxTraitMaterials(callback:Function) {
            action = callback;
            name = KEY;
            mouseChildren = false;
            buttonMode = true;
            graphics.lineStyle(2, 0x07366D);
            graphics.beginFill(0x0757A6);
            graphics.drawRoundRect(0, 0, 130, 40, 16);
            graphics.endFill();
            graphics.lineStyle(1, 0x86EFFF);
            graphics.beginFill(0x0982C5);
            graphics.drawRoundRect(2, 2, 126, 36, 14);
            graphics.endFill();
            count = label(this, "", 1, 14, 0xFFFFFF);
            label(this, "保留紫色和金色", 20, 12, 0xFFF394);
            addEventListener(MouseEvent.CLICK, clicked);

            priority.name = "wxTraitPriority";
            priority.mouseChildren = false;
            priority.buttonMode = true;
            var g:flash.display.Graphics = priority.graphics;
            g.lineStyle(1.5, 0x07366D);
            g.beginFill(0x0757A6);
            g.drawRoundRect(0, 0, 114, 25, 14);
            g.endFill();
            g.lineStyle(2, 0x86EFFF);
            g.moveTo(10, 10); g.lineTo(24, 10); g.lineTo(20, 6);
            g.moveTo(24, 15); g.lineTo(10, 15); g.lineTo(14, 19);
            mode = label(priority, "", 2, 14, 0xFFF394);
            mode.x = 27;
            mode.width = 82;
            priority.addEventListener(MouseEvent.CLICK, switchPriority);
        }

        private function label(parentSprite:Sprite, text:String, top:int, size:int, color:uint):TextField {
            var t:TextField = new TextField();
            t.defaultTextFormat = new TextFormat("Microsoft YaHei", size, color, true, null, null, null, null, "center");
            t.width = 130;
            t.height = 20;
            t.y = top;
            t.selectable = false;
            t.text = text;
            parentSprite.addChild(t);
            return t;
        }

        private function clicked(event:MouseEvent):void {
            event.stopImmediatePropagation();
            action();
        }

        private function switchPriority(event:MouseEvent):void {
            traitsFirst = !traitsFirst;
            clicked(event);
        }
    }
}
