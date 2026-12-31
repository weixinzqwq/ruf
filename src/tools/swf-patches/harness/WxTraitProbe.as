package {
    import flash.display.MovieClip;
    import flash.events.MouseEvent;
    import flash.utils.getDefinitionByName;
    import mmo.common.eventdispatcher.CommonEvent;
    import mmo.interfaces.ServiceContainer;
    import mmo.interfaces.material.petcard2.UserPetCard2;
    public class WxTraitProbe extends MovieClip {
        public function WxTraitProbe() {
            var panelClass:Class = getDefinitionByName("mmo.petcard2levelup.Petcard2LevelupMain") as Class;
            var service:Object = ServiceContainer.getMaterialService(14);
            service.add(1,7,0);
            service.add(2,5,480);
            service.add(3,7,1680);
            service.add(4,3,80,1);
            service.add(5,4,160);
            for (var i:int=6; i<=25; i++) service.add(i,3,80);
            service.add(26,6,20);
            var panel:Object = new panelClass();
            panel.showPanelByData(1);
            var btn:Object = panel.getChildByName("wxTraitMaterials");
            var priority:Object = panel.getChildByName("wxTraitPriority");
            var bounds:Object = priority.getBounds(panel);
            trace("switch",bounds.left > panel.usenum.getBounds(panel).right,
                  bounds.right < panel.btngsa.getBounds(panel).left,priority.getChildAt(0).text);
            trace("layout",btn.y > panel.btngsa.getBounds(panel).bottom,btn.x > panel.btncancel.getBounds(panel).right);
            panel.btngsa.dispatchEvent(new MouseEvent("click"));
            trace("original",panel.txtabsorbedexp.text);
            panel.cb.dispatchEvent(new CommonEvent("mmo.petcard2levelup.component.ComboBox:EVENT_LEVEL_CHANGE",7));
            trace("filtered",panel.c.numChildren);
            function click():void { btn.dispatchEvent(new MouseEvent("click")); }
            click();
            trace("full",panel.txtabsorbedexp.text,panel.c.getChildAt(0).isSelected,panel.c.getChildAt(1).isSelected,panel.c.numChildren);
            click();
            trace("again",panel.txtabsorbedexp.text);
            function toggle():void { priority.dispatchEvent(new MouseEvent("click")); }
            toggle();
            trace("traits",priority.getChildAt(0).text,panel.txtabsorbedexp.text,btn.getChildAt(0).text);
            click();
            trace("repeat",panel.txtabsorbedexp.text);
            service.items[1].petcard2Material.fullELevelExperience = 1770;
            click();
            trace("fallback",panel.txtabsorbedexp.text);
            service.items[1].petcard2Material.fullELevelExperience = 18;
            toggle();
            trace("fruit",priority.getChildAt(0).text,panel.txtabsorbedexp.text);
            panel.btnok.dispatchEvent(new MouseEvent("click"));
            service.items[1].petcard2Material.fullELevelExperience = 5000;
            click();
            trace("all",panel.txtabsorbedexp.text);
            panel.dispose();
            click();
            trace("disposed",panel.txtabsorbedexp.text);
        }
    }
}
package mmo.interfaces {
    public interface IShowDataPanel {}
    public interface IShowPanel {}
    public interface IDispose {}
    public interface IClosePanel {}
    public class ServiceContainer {
        public static var bag:Bag;
        public static function getMaterialService(t:int):Object { return bag || (bag=new Bag()); }
    }
    import flash.events.EventDispatcher;
    import mmo.interfaces.material.petcard2.*;
    public class Bag extends EventDispatcher implements IPetCard2Service {
        public var items:Object = {};
        public var cards:Array = [];
        public function add(id:int, level:int, exp:int, used:int=0):void {
            var c:UserPetCard2 = new UserPetCard2();
            c.serial=id; c.usedUp=used; c.absorbedExp=exp;
            c.petcard2Material = {level:level, isGold:level==7, canLevelUp:true, id:id,
                name:"card",color:0, fullELevelExperience:100,canEat:function(x:Object):Boolean{return true;}};
            cards.push(c);
            items[id]=c;
        }
        public function getMyPetCard2BySerial(id:int):UserPetCard2 { return items[id]; }
        public function getMyPetCard2s(up:int):Array { return cards.concat(); }
        public function loadView(id:int,callback:Function,owner:Object):void {}
    }
}
package mmo.interfaces.material.petcard2 {
    import flash.events.IEventDispatcher;
    public interface IPetCard2Service extends IEventDispatcher {
        function getMyPetCard2BySerial(id:int):UserPetCard2;
        function getMyPetCard2s(up:int):Array;
        function loadView(id:int,callback:Function,owner:Object):void;
    }
    public class UserPetCard2 {
        public var serial:int, usedUp:int, absorbedExp:int, experience:int=0, quantity:int=1;
        public var petcard2Material:Object;
        public var experienceLevel:int=1,eLevelMaxExperience:int=100,eLevelExperience:int=0;
        public var isExperienceLevelMax:Boolean=false;
    }
    public class PetCard2Levels { public static const LEVEL_7:int=7; }
    public class PetCard2GoldFilter {
        public function PetCard2GoldFilter(a:Object,b:Object,c:int) {}
        public function select(v:int):void {}
    }
    public class PetCard2TipsMaker {
        public static function getCommonPetCard2Title(c:Object):String {return "";}
        public static function getCommonPetCard2HTMLContent(c:Object):String {return "";}
    }
}
package mmo.interfaces.material {
    public class MaterialTypes { public static const PET_CARD2:int=14; }
    public class MaterialServiceEvent extends flash.events.Event {
        public static const EVENT_MATERIAL_UPDATE:String="update";
        public function MaterialServiceEvent() {super("update");}
    }
}
package mmo.interfaces.uicomponent {
    import flash.events.EventDispatcher;
    public class UIComponentEvent extends flash.events.Event {
        public static const UPDATE:String="update";
        public function UIComponentEvent() {super("update");}
    }
    public class UseNumericComponent extends EventDispatcher {
        public var value:int=1;
        public function registerComponent(c:Object):void {}
        public function setLimit(a:int,b:int):void {}
        public function changeValue(v:int):void {value=v;}
        public function dispose():void {}
    }
}
package mmo.common.eventdispatcher {
    import flash.events.*;
    public class CommonEvent extends Event {
        public var params:Object;
        public function CommonEvent(t:String,p:Object=null){super(t);params=p;}
    }
    public class CommonEventDispatcher {public static var instance:EventDispatcher=new EventDispatcher();}
}
package mmo.common {
    public class ModalDialog {
        private var view:Object;
        public static function getCustomDialog(v:Object):ModalDialog {
            var m:ModalDialog=new ModalDialog();
            m.view=v;
            return m;
        }
        public function show():void {trace("confirm overflow",view.txtflood.text);}
    }
    public class DisplayUtil {
        public static function clearFilters(c:Object):void {}
        public static function applyGray(c:Object):void {}
        public static function stopAndRemove(c:Object):void {if(c && c.parent)c.parent.removeChild(c);}
    }
    public class AlignType { public static const NONE:int=0; }
}
package mmo.common.utils.tips {
    public class TipsType {public static const HTML:int=1;}
    public class TipsManager {
        public static function getInstance():TipsManager {return new TipsManager();}
        public function addTips(...args):void {}
        public function removeTips(...args):void {}
        public function addComplexTips(...args):void {}
    }
}
package mmo.common.utils.panel.modaldialog {
    public class ModalDialogManager {
        public static function getInstance():ModalDialogManager {return new ModalDialogManager();}
        public function addModalDialog(...args):void {}
    }
}
package mmo.common.dialog {
    import flash.display.Sprite;
    import flash.events.MouseEvent;
    public class DialogBase extends Sprite {
        public function DialogBase(s:String) {}
        protected function clickOK(event:MouseEvent):void {}
    }
}
package mmo.framework.comm {
    import flash.events.Event;
    public class SocketClientEvent extends Event { public function SocketClientEvent() {super("socket");} }
}
