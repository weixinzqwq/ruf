package aola.tools {
    import flash.external.ExternalInterface;
    import flash.system.ApplicationDomain;
    import flash.display.DisplayObject;
    import flash.utils.getQualifiedClassName;

    public final class WxGameUi {
        private static var controlDomain:ApplicationDomain;
        public static function bindControl(domain:ApplicationDomain):void { controlDomain=domain; }
        public static function install():void {
            try {
                if (!ExternalInterface.available) return;
                ExternalInterface.addCallback("onAolaOpenPanel", openPanel);
                ExternalInterface.addCallback("onAolaNavigate", navigate);
                ExternalInterface.addCallback("onAolaThemeApply", applyTheme);
                ExternalInterface.addCallback("onAolaThemeRead", readTheme);
                ExternalInterface.addCallback("onAolaWorkshopReady", workshopReady);
                ExternalInterface.addCallback("onAolaWorkshopSend", sendWorkshopMessage);
            } catch (ignored:Error) {}
        }

        private static function definition(name:String):Object {
            var domain:ApplicationDomain = ApplicationDomain.currentDomain;
            if (controlDomain && controlDomain.hasDefinition(name)) return controlDomain.getDefinition(name);
            return domain.hasDefinition(name) ? domain.getDefinition(name) : null;
        }

        private static function workshopSocket():Object {
            try {
                var cls:Object = definition("mmo.framework.comm.SocketClient");
                var socket:Object = cls ? cls.instance : null;
                if (socket && socket.sendXtMsg is Function) return socket;
            } catch (ignored:Error) {}
            return null;
        }

        private static function workshopReady():Boolean {
            try {
                var socket:Object = workshopSocket();
                return socket != null && socket.isConnected === true;
            } catch (ignored:Error) { return false; }
        }

        private static function sendWorkshopMessage(rawJson:String):String {
            const invalid:String = '{"ok":false,"reason":"InvalidPayload"}';
            var packet:Object;
            try { packet = JSON.parse(rawJson); }
            catch (ignored:Error) { return invalid; }
            if (!packet || packet is Array || typeof packet != "object" ||
                typeof packet.id != "number" || packet.id < 0 || packet.id > 65535 || packet.id != uint(packet.id) ||
                typeof packet.cmd != "string" || !packet.cmd.length || packet.cmd.length > 256 || /^\s|\s$/.test(packet.cmd) ||
                typeof packet.param != "object" || packet.param is Array) return invalid;

            var socket:Object = workshopSocket();
            if (!socket) return '{"ok":false,"reason":"SocketUnavailable"}';
            var param:Object = packet.param === null ? {} : packet.param;
            delete param[":ext_seq;"];
            try {
                if (socket.isConnected !== true) return '{"ok":false,"reason":"NotConnected"}';
                // The public numeric-extension API assigns the normal connection's sequence.
                socket.sendXtMsg(int(packet.id), packet.cmd, param);
                return '{"ok":true}';
            } catch (error:Error) { return '{"ok":false,"reason":"SendFailed"}'; }
        }

        private static function navigate(key:String, file:String, cls:String, data:String):String {
            try {
                var services:Object = definition("mmo.interfaces.ServiceContainer");
                var fightClass:Object = definition("mmo.interfaces.pet.fight.IPetFight");
                if (!services || !fightClass) return "unavailable";
                var fight:Object = services.getService(fightClass);
                if (!fight) return "unavailable";
                if (fight.isFighting()) return "blocked";
                if (key) {
                    var scenes:Object = definition("mmo.play.scene.SceneManager");
                    if (!scenes) return "unavailable";
                    scenes.getInstance().loadScene(key);
                } else {
                    var helper:Object = definition("mmo.play.activity.helper.Panel_Helper");
                    if (!helper || !file || !cls) return "unavailable";
                    var params:Object = null;
                    if (data) {
                        params = {};
                        var fields:Array = data.split("_");
                        for (var i:int=0; i+1<fields.length; i+=2) params[fields[i]]=fields[i+1];
                    }
                    helper.loadResAndShow(file, cls, params);
                }
                return "requested";
            } catch (error:Error) { return "failed"; }
        }

        private static function openPanel(id:String):String {
            var resource:String;
            var cls:String;
            switch (id) {
                case "theme-settings":
                    resource = "activityres/activity240927/controlbarskinsetting/controlbarskinsetting_code";
                    cls = "mmo.activity240927.controlbarskinsetting.panel.CBSS_MainPl";
                    break;
                case "summoner":
                    resource = "activityres/activity250516/newzhaohuanshi/newzhaohuanshi_code";
                    cls = "mmo.activity250516.newzhaohuanshi.panel.NZHS_MainPl";
                    break;
                default:
                    return "blocked";
            }
            try {
                var helper:Object = definition("mmo.play.activity.helper.Panel_Helper");
                var services:Object = definition("mmo.interfaces.ServiceContainer");
                var fightClass:Object = definition("mmo.interfaces.pet.fight.IPetFight");
                if (!helper || !services || !fightClass) return "unavailable";
                var fight:Object = services.getService(fightClass);
                if (!fight) return "unavailable";
                if (fight.isFighting()) return "blocked";
                helper.loadResAndShow(resource,cls);
                return "requested";
            } catch (error:Error) { return "failed"; }
        }

        private static function applyTheme(id:int, request:int):String {
            var status:String = "NotReady";
            var reason:String = "";
            if (id < 0 || id > 10 || request < 1) status = "Failed";
            else {
                try {
                    var handler:Object = definition("mmo.controlv2.controlbarskin.ControlBarSkinHandler");
                    if (handler && handler["applyTheme"] is Function) return handler.applyTheme(id, request);
                } catch (error:Error) { status = "Failed"; reason = error.message; }
            }
            return JSON.stringify({themeId:id,requestId:request,status:status,message:reason});
        }

        private static function readTheme():int {
            try {
                var handler:Object = definition("mmo.controlv2.controlbarskin.ControlBarSkinHandler");
                var services:Object = definition("mmo.interfaces.ServiceContainer");
                var controlClass:Object = definition("mmo.interfaces.control.IControlService");
                if (!handler || !(handler["applyTheme"] is Function) || !services || !controlClass) return -1;
                var control:Object = services.getService(controlClass);
                var node:DisplayObject = control ? control.commonMapButton as DisplayObject : null;
                if (!node || !node.stage) return -1;
                while (node) {
                    var name:String = getQualifiedClassName(node);
                    for (var id:int=1; id<=10; id++) {
                        if (name == "aola.theme.t"+id+".mmo.controlv2.controlbarskin.skin::Skin"+id) return id;
                    }
                    node = node.parent;
                }
                return 0;
            } catch (ignored:Error) {}
            return -1;
        }
    }
}

aola.tools.WxGameUi.install();
