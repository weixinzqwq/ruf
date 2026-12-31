package {
    import flash.display.MovieClip;
    import flash.events.MouseEvent;
    import flash.utils.getDefinitionByName;
    import mmo.interfaces.uicomponent.mutex.MutexAry;
    import mmo.interfaces.uicomponent.UIComponentEvent;

    public class WxTraitBagProbe extends MovieClip {
        private var panel:Object;
        private function click(target:Object):void {
            target.dispatchEvent(new MouseEvent(MouseEvent.CLICK, true));
        }
        private function check(label:String, index:int):void {
            var ct:Object=panel.ct;
            trace(label,panel.txtValue.text,ct.numChildren-60);
            var item:Object=ct.getChildAt(60+index);
            var slot:Object=ct.getChildByName("s"+index);
            trace("item",item.getCardInfo().serial,item.x==slot.x && item.y==slot.y);
            click(item);
            var menu:Object=item.getChildAt(item.numChildren-1).getChildAt(0);
            click(menu.mclevleup.getChildByName("btnlevleup"));
        }
        public function WxTraitBagProbe() {
            var cls:Class=getDefinitionByName("mmo.pet.petcard2package.Petcard2Package") as Class;
            panel=new cls();
            addChild(panel);
            var ct:Object=panel.ct;
            var ok:Boolean=true;
            for(var i:int=0;i<60;i++){
                var s:Object=ct.getChildByName("s"+i);
                if(i%10 && s.x<=ct.getChildByName("s"+(i-1)).x) ok=false;
                if(i>=10 && s.y<=ct.getChildByName("s"+(i-10)).y) ok=false;
            }
            trace("layout",ok,panel.width>650 && panel.width<720,panel.height>490 && panel.height<535,
                  ct.getBounds(panel).bottom<panel.btnDec.y);
            check("first",59);
            click(panel.btnAdd);
            check("second",0);
            click(panel.btnDec);
            check("back",0);
            panel.tmc_1.setSelected(1);
            MutexAry.current.setSelected(1);
            check("purple",1);
            panel.tmc_1.setSelected(4);
            panel.tmc_1.dispatchEvent(new UIComponentEvent(UIComponentEvent.COMBO_CLICK));
            trace("empty",ct.numChildren-60);
            MutexAry.current.setSelected(2);
            check("fruit",0);
            panel.dispose();
            trace("disposed",ct.numChildren-60);
        }
    }
}
package mmo.interfaces {
    import flash.events.EventDispatcher;
    import mmo.interfaces.material.petcard2.*;
    import mmo.interfaces.pet.petpackage.IPetcard2PackageService;
    public interface IShowDataPanel {}
    public interface IDispose {}
    public class ServiceContainer {
        private static var bag:Bag;
        public static function getService(t:Object):Object {return bag || (bag=new Bag());}
        public static function getMaterialService(t:int):Object {return getService(t);}
    }
    public class Bag extends EventDispatcher implements IPetCard2Service, IPetcard2PackageService {
        public function getMyPetCard2s(up:int):Array {
            var cards:Array=[];
            for(var i:int=1;i<=63;i++) cards.push(new UserPetCard2(i));
            return cards;
        }
        public function getMypetCard2ByLevel(level:int,up:int):Array {
            if(level==5) return [new UserPetCard2(17),new UserPetCard2(62)];
            if(level==6) return [new UserPetCard2(33)];
            return [];
        }
        public function loadView(id:int,callback:Function,owner:Object):void {}
        public function showLevelup(serial:int):void {trace("upgrade",serial);}
    }
}
package mmo.interfaces.pet.petpackage {
    public interface IPetcard2PackageService {function showLevelup(serial:int):void;}
}
package mmo.interfaces.pet.data {public interface IPetDataService {} public class PetDetailedInfo {}}
package mmo.interfaces.secondpwd {public interface ISecondPwdService {function verify(f:Object):void;}}
package mmo.interfaces.callback {public class FunCallInfo {public function FunCallInfo(...args) {}}}
package mmo.interfaces.material {
    public class MaterialTypes {public static const PET_CARD2:int=14;}
    public class MaterialServiceEvent extends flash.events.Event {public static const EVENT_MATERIAL_UPDATE:String="update";}
}
package mmo.interfaces.material.petcard2 {
    public interface IPetCard2Service extends flash.events.IEventDispatcher {
        function getMyPetCard2s(up:int):Array;
        function getMypetCard2ByLevel(level:int,up:int):Array;
        function loadView(id:int,callback:Function,owner:Object):void;
    }
    public class PetCard2 {
        public var name:String="超光明之印",color:uint=0x9327dc,isGold:Boolean=false,canLevelUp:Boolean=true,applyId:int=1;
    }
    public class UserPetCard2 {
        public var serial:int,materialId:int=1,isExperienceLevelMax:Boolean=false;
        public var material:PetCard2=new PetCard2(),petcard2Material:PetCard2=material;
        public function UserPetCard2(n:int){serial=n;}
    }
    public class PetCard2Levels {public static const LEVEL_5:int=5, LEVEL_6:int=6, LEVEL_7:int=7;}
    public class PetCard2SortHelper {public static function compare(a:Object,b:Object):int{return a.serial-b.serial;}}
    public class PetCard2ApplyType {
        public static function isRubbish(id:int):Boolean{return false;}
        public static function isExpFruit(id:int):Boolean{return false;}
    }
    public class PetCard2GoldFilter {public function PetCard2GoldFilter(...args){} public function select(i:int):void{}}
    public class PetCard2TipsMaker {
        public static function getCommonPetCard2Title(c:Object):String{return "";}
        public static function getCommonPetCard2HTMLContent(c:Object):String{return "";}
    }
}
package mmo.interfaces.uicomponent {
    public class UIComponentEvent extends flash.events.Event {
        public static const MUTEX_CHANGE:String="change",COMBO_CLICK:String="select";
        public function UIComponentEvent(s:String,p:Object=null){super(s);}
    }
}
package mmo.interfaces.uicomponent.combo {
    public class ComboComponent extends flash.display.MovieClip {
        public function selectedIndex():int{return 0;}
        public function setSelected(i:int):void{}
        public function dispose():void{}
    }
}
package mmo.interfaces.uicomponent.mutex {
    import mmo.interfaces.uicomponent.UIComponentEvent;
    public class SelectableMovieClip {public function SelectableMovieClip(v:Object){}}
    public class MutexAry extends flash.events.EventDispatcher {
        public static var current:MutexAry;
        private var index:int;
        public function MutexAry(...args){current=this;}
        public function setSelected(i:int):void{index=i;dispatchEvent(new UIComponentEvent(UIComponentEvent.MUTEX_CHANGE));}
        public function getSelectedIndex():int{return index;}
        public function dispose():void{}
    }
}
package mmo.util.component.page {
    import flash.events.MouseEvent;
    public class PageComponentEvent extends flash.events.Event {
        public static const ON_PAGE_CHANGE:String="page";
        public function PageComponentEvent(){super(ON_PAGE_CHANGE);}
    }
    public class PageComponent extends flash.events.EventDispatcher {
        private var cards:Array, size:int, page:int, text:Object;
        public function PageComponent(a:Array,n:int,prev:Object,next:Object,t:Object) {
            size=n; text=t;
            prev.addEventListener("click",function(e:MouseEvent):void{page--;dispatchEvent(new PageComponentEvent());});
            next.addEventListener("click",function(e:MouseEvent):void{page++;dispatchEvent(new PageComponentEvent());});
        }
        public function updateData(a:Array,reset:Boolean):void{cards=a;page=0;}
        public function getCurrentPageData():Array{
            text.text=(page+1)+"/"+Math.ceil(cards.length/size);
            return cards.slice(page*size,(page+1)*size);
        }
        public function disposeComponent():void{}
    }
}
package mmo.common {
    public class DisplayUtil {public static function stopAndRemove(c:Object):void{if(c && c.parent)c.parent.removeChild(c);}}
}
package mmo.common.display {
    public class DisplayIndexManager {public function registerSome(a:Array):void{} public function dispose():void{}}
}
package mmo.common.eventdispatcher {
    public class CommonEvent extends flash.events.Event {
        public var params:Object;
        public function CommonEvent(t:String,p:Object){super(t);params=p;}
    }
}
package mmo.common.utils.tips {
    public class TipsType {public static const HTML:int=1;}
    public class TipsManager {
        public static function getInstance():TipsManager{return new TipsManager();}
        public function removeTips(...args):void{}
        public function addComplexTips(...args):void{}
    }
}
package mmo.common.dialog {public class DialogBase extends flash.display.Sprite {public function DialogBase(s:String){}}}
