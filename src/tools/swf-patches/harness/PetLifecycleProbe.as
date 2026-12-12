package {
    import flash.display.*;
    import flash.events.*;
    import flash.utils.getDefinitionByName;
    import mmo.loader.scheduler.ResScheduler;
    import mmo.play.actthings.data.ActClientSender;
    import mmo.interfaces.pet.data.PetBriefInfo;

    public class PetLifecycleProbe extends Sprite {
        public function PetLifecycleProbe() {
            var cls:Class = getDefinitionByName("mmo.interfaces.pet.peticon.loader.PetIconLoader_Movie_New") as Class;
            var main:Object = new cls(4400, 1, function(...a):void {throw new Error("cancelled");}, null);
            main.stopLoad();
            ResScheduler.stale();
            trace("main", ResScheduler.cancelled.join());
            ResScheduler.cancelled = [];
            var single:Object = new cls(4400, 1, function(...a):void {}, null, true);
            single.stopLoad();
            trace("single", ResScheduler.cancelled.join());

            cls = getDefinitionByName("mmo.interfaces.pet.peticon.loader.PetIconLoader_LargeBitmap") as Class;
            var big:Object = new cls(4400, 1, function(...a):void {}, null);
            var image:Loader = big.loader = new Loader();
            var info:LoaderInfo = image.contentLoaderInfo;
            info.addEventListener(Event.COMPLETE, big.onLoadedBitmap);
            info.addEventListener(IOErrorEvent.IO_ERROR, big.onIoError);
            big.stopLoad(); big.stopLoad();
            big.onLoadedBitmap(new Event(Event.COMPLETE));
            big.onIoError(new IOErrorEvent(IOErrorEvent.IO_ERROR));
            trace("bitmap", big.loader == null, info.hasEventListener(Event.COMPLETE), info.hasEventListener(IOErrorEvent.IO_ERROR));

            cls = getDefinitionByName("mmo.interfaces.pet.peticon.PetIconContainer") as Class;
            var icon:Object = new cls();
            var first:Sprite = new Sprite();
            icon._isLoading = true;
            icon.onLoadSuc(first);
            var attached:Boolean = icon.hasEventListener(Event.REMOVED_FROM_STAGE);
            icon.dispose();
            icon.onLoadSuc(new Sprite());
            trace("icon", attached, icon.hasEventListener(Event.REMOVED_FROM_STAGE), icon._icon === first);

            cls = getDefinitionByName("mmo.play.activity.peticon.PetIconHandler") as Class;
            var slot:Sprite = new Sprite();
            var handler:Object = new cls(slot);
            var before:Boolean = slot.hasEventListener(Event.REMOVED_FROM_STAGE);
            handler.dispose(); handler.dispose();
            trace("handler", before, slot.hasEventListener(Event.REMOVED_FROM_STAGE));

            cls = getDefinitionByName("mmo.play.activity.gq.gqpetinfotips.GQPetInfoTips") as Class;
            var host:MovieClip = new MovieClip();
            var tip:Object = new cls(host, 1, 2, 3, false);
            host.ActPetTips = tip;
            host.dispatchEvent(new MouseEvent(MouseEvent.CLICK));
            tip.dispose();
            ActClientSender.reply({r:1, pmList:[{}]});
            trace("tips", host.ActPetTips == null, host.hasEventListener(MouseEvent.CLICK), PetBriefInfo.parsed);
            var newer:Object = {};
            host.ActPetTips = newer;
            tip.dispose();
            trace("rebound", host.ActPetTips === newer);

            cls = getDefinitionByName("mmo.petwarehouse.panel.PetWareHousePanel") as Class;
            var panel:Object = new cls();
            panel.petList = {nowPetWareCard:{pmSView:{i:123}}};
            panel.onPetDetail({params:{pmId:456}});
            trace("warehouse stale", panel.x);
            panel.onPetDetail({params:{pmId:"123"}});
            panel.petList.nowPetWareCard = null;
            panel.onPetDetail({params:{pmId:123}});
            panel.petList = null;
            panel.onPetDetail({params:{pmId:123}});
            trace("warehouse current", panel.x);

            cls = getDefinitionByName("mmo.petpackage.panel.inclusion.HKTipsPanel") as Class;
            var hk:Object = new cls();
            hk._firstTab = 1; hk._showPetCard = false; hk._pbi = {raceId:1};
            hk.updatePanel(hk._pbi); hk.updatePanel(hk._pbi);
            trace("hk hidden", hk.visible, hk.x);
            hk._firstTab = 2; hk.refreshView(); hk.refreshView();
            trace("hk visible", hk.visible, hk.x);
            hk._firstTab = 0; hk.updatePanel(hk._pbi);
            hk._showPetCard = true; hk.refreshView();
            trace("hk cards", hk.visible, hk.x);

            cls = getDefinitionByName("mmo.petpackage.panel.inclusion.petdetailinfo.PetDetectInfo") as Class;
            var detect:Object = new cls();
            var skill:Sprite = new Sprite(); skill.addChild(detect);
            skill.visible = false; detect.refreshView(); detect.refreshView();
            trace("detect hidden", detect.x);
            skill.visible = true; detect.aolaFlushDetection(); detect.aolaFlushDetection();
            trace("detect visible", detect.x);
            detect.visible = false; detect.refreshView(); detect.aolaFlushDetection();
            detect.visible = true; detect.aolaFlushDetection();
            trace("detect reopened", detect.x);

            cls = getDefinitionByName("mmo.pet.totebag.item.ToteBag_PresetListContainer") as Class;
            var preset:Object = new cls();
            var disposed:int = 0;
            preset._LineUpTipsView = {dispose:function():void { disposed++; }};
            preset._toteInfo = {};
            preset._refreshFunc = function():void {};
            preset.dispose();
            preset.onGetLineUpInfo();
            trace("tote release", disposed, preset.detached, preset.closed, preset._LineUpTipsView == null,
                  preset._toteInfo == null, preset._refreshFunc == null);
            preset.dispose();
            cls = getDefinitionByName("mmo.pet.totebag.item.ToteBag_LineUpTipsView") as Class;
            var tip:Object = new cls();
            tip.onGetIconRes(new MovieClip());
            trace("tote stale", disposed);
        }
    }
}
package mmo.loader.scheduler {
    public class ResScheduler {
        public static var stale:Function;
        public static var cancelled:Array = [];
        public static function cancel(url:String, fn:Function):void { cancelled.push(url); stale = fn; }
        public static function cancelURL(url:String):void { cancelled.push(url); }
    }
    public class ResDomain {}
}
package mmo.interfaces.pet.peticon {
    public class PetIconConfig {
        public static const MOVIE_ICON_SPLIT_FILE_NUM:int = 4;
        public static function getMovieIconRes(id:int, type:int, index:int, action:int):String { return "f" + index; }
    }
    public class PetIconType {
        public static const FIGHT:int = 1, HALF:int = 2, LARGE:int = 3;
    }
}
package mmo.common.bitmapmovie {
    import flash.display.MovieClip;
    public class BitmapMovieClip extends MovieClip {}
}
package mmo.interfaces.pet.data {
    public class PetBriefInfo {
        public static var parsed:int = 0;
        public function parseInfo(data:Object):void { parsed++; }
    }
}
package mmo.common.utils.tips {
    public class TipsManager {
        public static function getInstance():TipsManager {return new TipsManager();}
        public function addTips(...args):void {}
        public function removeTips(...args):void {}
    }
}
package mmo.play.actthings.data {
    public class ActClientSender {
        public static var reply:Function;
        public static function sendMessage(a:String, b:String, c:Object, fn:Function, d:Boolean):void { reply = fn; }
    }
}
package mmo.play.activity.helper {
    public class Pet_Helper { public static function checkPetIsGQPet(id:int):Boolean { return id > 0; } }
}
