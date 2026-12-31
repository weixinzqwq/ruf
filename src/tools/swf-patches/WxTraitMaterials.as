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

        // The original canFeed list spans the whole bag. Use fruit before green and blue cards.
        public static function choose(cards:Array, target:Object, selected:Array):void {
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
            for each (var group:Array in [fruit, green, blue]) {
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
            }
            button.count.text = "跨页选材 · " + selected.length + "张";
            button.mouseEnabled = !busy;
            button.alpha = busy ? 0.55 : 1;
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
            count = label("", 1, 14, 0xFFFFFF);
            label("果子优先 · 留紫金", 20, 12, 0xFFF394);
            addEventListener(MouseEvent.CLICK, clicked);
        }

        private function label(text:String, top:int, size:int, color:uint):TextField {
            var t:TextField = new TextField();
            t.defaultTextFormat = new TextFormat("Microsoft YaHei", size, color, true, null, null, null, null, "center");
            t.width = 130;
            t.height = 20;
            t.y = top;
            t.selectable = false;
            t.text = text;
            addChild(t);
            return t;
        }

        private function clicked(event:MouseEvent):void {
            event.stopImmediatePropagation();
            action();
        }
    }
}
