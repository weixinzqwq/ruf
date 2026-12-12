package {
    import flash.display.BlendMode;
    import flash.display.MovieClip;
    import flash.display.Sprite;
    import flash.events.Event;
    import flash.filters.BlurFilter;
    import flash.filters.DropShadowFilter;
    import flash.filters.GlowFilter;
    import flash.geom.Point;
    import flash.utils.getDefinitionByName;
    import mmo.loader.scheduler.SubDomain;
    import probe.ModelHost;
    import probe.ToteLoader;
    import mmo.petpackage.controller.event.PetPackageEventDispatcher;

    public class WxBackpackProbe extends Sprite {
        public function WxBackpackProbe() {
            var helper:Object = getDefinitionByName("aola.tools.WxBackpackMorph");
            var owner:Sprite = new Sprite();
            var panels:Array = [];
            var receive:Function = function(view:Object, domain:Object):void { panels.push(view); };
            var open:Function = function():void {
                helper.aolaLoadTote(owner, ToteLoader, "test", "Tote", 1, "", receive, ToteLoader);
            };
            open(); open();
            trace("tote pending", ToteLoader.calls);
            helper.aolaForgetTote(owner);
            ToteLoader.finish(true);
            trace("tote closed", panels.length, ToteLoader.disposed);
            open(); ToteLoader.finish(false);
            open(); ToteLoader.finish(true);
            open();
            trace("tote reopened", ToteLoader.calls, panels.length, panels[0] !== panels[1]);
            var sub:SubDomain = SubDomain.getInstance();
            var domain:Object = sub.getPetViewDomain();
            trace("initial", helper.refresh(), domain === sub.getPetViewDomain());

            ModelHost.revision = 1;
            trace("rule changed", helper.refresh(), domain !== sub.getPetViewDomain());
            domain = sub.getPetViewDomain();
            trace("same rule", helper.refresh(), domain === sub.getPetViewDomain());

            ModelHost.revision = 2;
            trace("restore", helper.refresh(), domain !== sub.getPetViewDomain());
            domain = sub.getPetViewDomain();
            ModelHost.revision = null;
            trace("missing result", helper.refresh(), domain === sub.getPetViewDomain());
            ModelHost.revision = 3;
            ModelHost.available = false;
            trace("missing host", helper.refresh(), domain === sub.getPetViewDomain());
            ModelHost.available = true;
            trace("host resumed", helper.refresh(), domain !== sub.getPetViewDomain());

            checkVisualSkin(helper);
            var pet:Object = {viewId:7,specialSkinId:11};
            var bg:Sprite = new Sprite();
            var button:PosterButton = new PosterButton();
            button.visible = false;
            ModelHost.externalPoster = "aoqi:7600@static";
            trace("poster buttons", helper.customPosterTarget(pet), helper.posterButton(null, pet, button), button.visible, button.recordedFrame);
            trace("poster open", helper.posterOpen(pet), helper.showPetModel(true,null,pet), helper.mountPoster(null, pet, bg), bg.getChildAt(0).name);
            var bitmap:Object = bg.getChildAt(0);
            var data:Object = bitmap.bitmapData;
            helper.beginBackground(bg);
            var disposed:Boolean = false;
            try { data.getPixel(0,0); } catch (error:Error) { disposed = true; }
            trace("poster pixels disposed", disposed);
            helper.clickPoster(pet,false);
            helper.posterButton(null, pet, button);
            trace("poster closed", button.recordedFrame, helper.mountPoster(null, pet, bg), bg.numChildren, bitmap.bitmapData == null, helper.showPetModel(false,null,pet));
            helper.clickPoster(pet,true);
            trace("poster reopened", helper.mountPoster(null, pet, bg), bg.numChildren,
                PetPackageEventDispatcher.events.join(","));
            var icon:Sprite = new Sprite();
            trace("poster hides model", helper.posterIconOpen(false,null,pet,icon), icon.visible,
                helper.useDIYBackground(32,null,pet), helper.posterIntroInfo({hasPreMovie:true},null,pet) == null);
            helper.clearPoster();
            ModelHost.externalPoster = "";
            trace("poster unmapped", helper.mountPoster(null, pet, bg), helper.posterButton(null, pet, button), bg.numChildren);
            checkStripSourceBackground(helper);
            checkInitializingHeads(helper, false);
            checkInitializingHeads(helper, true);
            checkVisualRefresh(helper, sub);
            checkRefilledHead(helper);
            checkBackgroundLifetime(helper);
            checkVoiceRouting(helper);
            checkRetiredEffects(helper);
            checkSlotEffects(helper);

            var config:Object = getDefinitionByName("mmo.interfaces.pet.peticon.PetIconConfig");
            var nativeHDGroups:Boolean = true;
            var id:int;
            for each (id in [5994, 5995, 6000, 6044]) {
                nativeHDGroups = nativeHDGroups && close(config.getPetMovieHDScale(id), 0.3);
            }
            for each (id in [5980, 5997, 5998, 6007]) {
                nativeHDGroups = nativeHDGroups && close(config.getPetMovieHDScale(id), 0.4);
            }
            trace("native scale groups", nativeHDGroups && close(config.getPetMovieHDScale(5336), 1));

            checkScale(helper, "normal to .3", 5336, 6044, 2, 0.3);
            checkScale(helper, "fresh attachment", 5336, 6044, 2, 0.3);
            checkScale(helper, ".3 to normal", 6044, 5336, 2, 1);
            checkScale(helper, ".3 to .4", 6044, 5997, 2, 0.4);
            checkScale(helper, ".4 to .3", 5980, 5994, 2, 0.3);
            checkScale(helper, "same scale group", 6044, 6000, 2, 0.3);
            checkScale(helper, "no mapping", 6044, 0, 2, 0.3);
            checkScale(helper, "bitmap ignores mapping", 5336, 6044, 4, 1);
            checkScale(helper, "unexpected hierarchy", 5336, 6044, 2, 1, false);
            ModelHost.available = false;
            checkScale(helper, "missing host keeps scale", 6044, 5336, 2, 0.3);
        }

        private function checkStripSourceBackground(helper:Object):void {
            var pet:Object = {viewId: 5512, specialSkinId: 0};
            var bg:Sprite = new Sprite();
            var icon:Sprite = new Sprite();
            var button:PosterButton = new PosterButton();
            button.visible = true;
            var service:Object = {
                getPetSkinInfoBySkinId: function(id:uint):Object {
                    return id == 5512 || id == 5997 || id == 6044 ? {skinId: id, showPet: false} : null;
                }
            };
            ModelHost.posterTarget = 0;
            ModelHost.backpackTarget = 0;
            ModelHost.hasBackpackMorph = true;
            var introCleared:Boolean = false;
            trace("strip external bg",
                helper.suppressSourceVisual(service, pet),
                helper.skinVisualId(5512, service, pet),
                helper.mountPoster(service, pet, bg),
                bg.numChildren,
                helper.posterButton(service, pet, button),
                button.visible,
                helper.posterIconOpen(true, service, pet, icon),
                helper.showPetModel(false, service, pet),
                helper.useDIYBackground(32, service, pet),
                helper.posterIntroInfo({hasPreMovie: true}, service, pet) == null,
                helper.skipPosterIntro(service, pet, function():void { introCleared = true; }),
                introCleared,
                helper.preMovieSkinId(5512, service, pet),
                helper.showTalkButton(true, service, pet));
            ModelHost.backpackTarget = 6044;
            trace("keep official skin bg", helper.suppressSourceVisual(service, pet), helper.skinVisualId(5512, service, pet));
            ModelHost.backpackTarget = 6000;
            trace("strip official plain bg", helper.suppressSourceVisual(service, pet), helper.skinVisualId(5512, service, pet));
            ModelHost.backpackTarget = 0;
            ModelHost.posterTarget = 5997;
            trace("keep explicit poster bg", helper.suppressSourceVisual(service, pet), helper.skinVisualId(5512, service, pet));
            ModelHost.posterTarget = 0;
            ModelHost.hasBackpackMorph = false;
            trace("keep unmapped bg", helper.suppressSourceVisual(service, pet), helper.skinVisualId(5512, service, pet));
        }

        private function checkVisualSkin(helper:Object):void {
            var sourceViewId:uint = 5336;
            var sourceSkinId:uint = 533601;
            var service:Object = {
                getPetSkinInfoBySkinId: function(id:uint):Object {
                    return id == 5997 || id == 6044 ? {skinId: id} : null;
                }
            };
            ModelHost.backpackTarget = 6044;
            ModelHost.posterTarget = 5997;
            ModelHost.visualQueries = [];
            trace("visual poster priority", helper.visualSkinId(service, sourceViewId, sourceSkinId),
                  ModelHost.visualQueries.join(";"));

            ModelHost.posterTarget = 6000;
            trace("visual invalid explicit poster", helper.visualSkinId(service, sourceViewId, sourceSkinId));

            ModelHost.posterTarget = 0;
            ModelHost.visualQueries = [];
            trace("visual backpack skin", helper.visualSkinId(service, sourceViewId, sourceSkinId),
                  ModelHost.visualQueries.join(";"));

            ModelHost.backpackTarget = 6000;
            ModelHost.visualQueries = [];
            trace("visual missing skin record", helper.visualSkinId(service, sourceViewId, sourceSkinId),
                  ModelHost.visualQueries.join(";"));

            ModelHost.backpackTarget = 6044;
            ModelHost.confirmedTarget = 6000;
            trace("visual confirmation changed", helper.visualSkinId(service, sourceViewId, sourceSkinId));
            ModelHost.confirmedTarget = 0;
            ModelHost.backpackTarget = 0;
            trace("visual rule restored", helper.visualSkinId(service, sourceViewId, sourceSkinId));
            ModelHost.available = false;
            ModelHost.visualQueries = [];
            trace("visual absent host", helper.visualSkinId(service, sourceViewId, sourceSkinId),
                  ModelHost.visualQueries.length);
            ModelHost.available = true;
        }

        private function checkInitializingHeads(helper:Object, mounted:Boolean):void {
            var panel:Sprite = new Sprite();
            var first:Sprite = new Sprite();
            var second:Sprite = new Sprite();
            var third:Sprite = new Sprite();
            var disposals:Array = [0, 0, 0];
            var update:Function = function():void {};
            if (mounted) addChild(panel);
            helper.registerView(panel, update);
            helper.registerHead(first, update, {dispose:function():void { disposals[0]++; }});
            helper.registerHead(second, update, {dispose:function():void { disposals[1]++; }});
            trace("initializing heads", mounted, disposals.join(","));
            panel.addChild(first);
            panel.addChild(second);
            if (!mounted) addChild(panel);
            var loader:Object = {dispose:function():void { disposals[2]++; }};
            panel.removeChild(first);
            helper.registerHead(third, update, loader);
            trace("detached head", mounted, disposals.join(","));
            helper.unregisterView(panel);
            trace("closed heads", mounted, disposals.join(","));
            removeChild(panel);
        }

        private function checkRefilledHead(helper:Object):void {
            var panel:Sprite = new Sprite();
            var slot:MovieClip = new MovieClip();
            addChild(panel);
            var loads:int = 0;
            var releases:int = 0;
            var previousViewId:uint = 0;
            var load:Function = function():void { loads++; };
            var loader:Object = {dispose:function():void { releases++; }};
            var setData:Function = function(viewId:uint):void {
                slot.visible = true;
                if (previousViewId != viewId) {
                    previousViewId = viewId;
                    load();
                    helper.registerHead(slot, load, loader);
                }
                helper.updateSlotEffects(slot);
            };
            helper.registerView(panel, function():void {});
            helper.registerIcon(function():void {}, function(event:Object):void {});
            setData(6044);
            ModelHost.callbacks.onAolaWxVisualRefresh();
            trace("refresh before first mount", loads, releases);
            setData(6044);
            trace("same head before mount", loads, releases);
            panel.addChild(slot);
            trace("first mount reload", loads, releases);
            setData(6044);
            trace("same head after mount", loads, releases);
            slot.visible = false; // nullPet keeps the previous viewId.
            ModelHost.callbacks.onAolaWxVisualRefresh();
            trace("hidden head after refresh", loads, releases);
            setData(6044);
            setData(6044);
            trace("refilled same head", loads, releases);
            var pending:Sprite = new Sprite();
            helper.registerHead(pending, load, loader);
            ModelHost.callbacks.onAolaWxVisualRefresh();
            helper.unregisterView(panel);
            panel.addChild(pending);
            trace("closed pending listener", pending.hasEventListener(Event.ADDED_TO_STAGE), loads, releases);
            removeChild(panel);
        }

        private function checkVisualRefresh(helper:Object, sub:SubDomain):void {
            var owner:Sprite = new Sprite();
            var head:Sprite = new Sprite();
            var offstage:Sprite = new Sprite();
            owner.addChild(head);
            addChild(owner);
            var refreshed:int = 0;
            var heads:int = 0;
            var headDisposals:int = 0;
            var controls:int = 0;
            var iconResets:int = 0;
            var iconUpdates:int = 0;
            var lateHeads:int = 0;
            var staleDisposals:int = 0;
            var replacedDisposals:int = 0;
            var order:Array = [];
            var updateControl:Function = function():void { controls++; };
            helper.registerView(owner, function():void { refreshed++; });
            helper.registerControls(updateControl, updateControl, updateControl);
            helper.registerIcon(function():void { iconResets++; order.push("reset"); }, function(event:Object):void {
                order.push("icon");
                if (event == null) iconUpdates++;
            });
            owner.addChild(offstage);
            helper.registerHead(offstage, function():void { lateHeads++; }, {
                dispose: function():void { staleDisposals++; }
            });
            owner.removeChild(offstage);
            helper.registerHead(head, function():void { lateHeads++; }, {
                dispose: function():void { replacedDisposals++; }
            });
            helper.registerHead(head, function():void { heads++; order.push("head"); }, {
                dispose: function():void { headDisposals++; order.push("release"); }
            });
            trace("pruned on registration", staleDisposals, replacedDisposals, lateHeads);
            helper.registerHead(offstage, function():void { lateHeads++; }, {
                dispose: function():void { staleDisposals++; }
            });
            var callback:Function = ModelHost.callbacks.onAolaWxVisualRefresh;
            trace("visual refresh callback registered", callback != null);
            if (callback == null) return;

            var domain:Object = sub.getPetViewDomain();
            sub.onDispose = function():void { order.push("domain"); trace("stale released before domain", staleDisposals); };
            ModelHost.revision = 4;
            callback();
            sub.onDispose = null;
            trace("visual refresh order", order.join(","));
            trace("visual refresh updates active view", refreshed, domain !== sub.getPetViewDomain());
            trace("visual refresh updates controls and icons", controls, iconResets, iconUpdates, heads, headDisposals,
                  lateHeads);

            helper.unregisterView(owner);
            ModelHost.revision = 5;
            callback();
            trace("visual refresh drops closed view", refreshed, controls, iconResets, iconUpdates, heads,
                  headDisposals, lateHeads, staleDisposals);
            removeChild(owner);
        }

        private function checkBackgroundLifetime(helper:Object):void {
            var background:Sprite = new Sprite();
            addChild(background);
            var generations:Array = [];
            var capture:Function = function(value:String):void { generations.push(value); };
            helper.beginBackground(background);
            var beforeSwitch:Function = helper.guardBackground(background, capture);
            beforeSwitch("current");
            helper.beginBackground(background);
            var beforeClose:Function = helper.guardBackground(background, capture);
            beforeSwitch("old selection");
            beforeClose("replacement");
            helper.forgetBackground(background);
            beforeClose("closing");
            removeChild(background);
            beforeClose("closed");
            trace("visual background guards stale loads", generations.join(","));
        }

        private function checkRetiredEffects(helper:Object):void {
            var container:Sprite = new Sprite();
            var old:RetiredClip = new RetiredClip();
            var nested:RetiredClip = new RetiredClip();
            var current:RetiredClip = new RetiredClip();
            old.addChild(nested);
            container.addChild(old);
            container.addChild(current);
            helper.stopRetiredChild(container, 0);
            trace("retired clips stop recursively", old.stops, nested.stops, current.stops,
                  container.numChildren);
        }

        private function checkSlotEffects(helper:Object):void {
            var owner:Sprite = new Sprite();
            addChild(owner);
            var slot:MovieClip = new MovieClip();
            owner.addChild(slot);
            var effect:MovieClip = new MovieClip();
            effect.name = "instance123";
            effect.blendMode = BlendMode.ADD;
            effect.filters = [new GlowFilter(), new BlurFilter(), new DropShadowFilter()];
            slot.addChild(effect);
            var content:MovieClip = new MovieClip();
            content.name = "petcontainer";
            content.blendMode = BlendMode.ADD;
            content.filters = [new GlowFilter()];
            slot.addChild(content);
            helper.registerView(owner, function():void {});
            helper.updateSlotEffects(slot);
            trace("slot effects remain by default", effect.blendMode, effect.filters.length);

            ModelHost.simplifyListEffects = true;
            var refresh:Function = ModelHost.callbacks.onAolaWxBackpackListEffectsRefresh;
            trace("slot effects refresh callback registered", refresh != null);
            refresh();
            trace("slot effects limited to decoration", effect.blendMode, effect.filters.length,
                  effect.filters[0] is DropShadowFilter, content.blendMode, content.filters.length, slot.numChildren);
            ModelHost.simplifyListEffects = false;
            refresh();
            trace("slot effects restored", effect.blendMode, effect.filters.length,
                  effect.filters[0] is GlowFilter, effect.filters[1] is BlurFilter);
            helper.unregisterView(owner);
            removeChild(owner);
        }

        private function checkVoiceRouting(helper:Object):void {
            var pet:Object = {viewId: 5336, specialSkinId: 533601};
            var queries:Array = [];
            var service:Object = {
                getPetSkinInfoBySkinId: function(id:uint):Object {
                    queries.push(id);
                    return {unlockTalkItemId: id == 5997 || id == 533601 ? 1 : 0, hasTalk: false};
                }
            };
            ModelHost.posterTarget = 6044;
            trace("visual normal voice handled locally", helper.handleTalk(service, pet, 533601), queries.join(","));
            ModelHost.posterTarget = 5997;
            queries.length = 0;
            trace("visual mapped unlock stays local", helper.handleTalk(service, pet, 533601), queries.join(","));
            ModelHost.posterTarget = 0;
            queries.length = 0;
            trace("visual official unlock retained", helper.handleTalk(service, pet, 533601), queries.join(","));
        }

        private function checkScale(helper:Object, label:String, source:int, target:int, type:int,
                                    expected:Number, expectedHierarchy:Boolean = true):void {
            var config:Object = getDefinitionByName("mmo.interfaces.pet.peticon.PetIconConfig");
            var outer:Sprite = new Sprite();
            outer.x = 112;
            outer.y = -48;
            outer.scaleX = 1.25;
            outer.scaleY = 0.8;
            var icon:Sprite = new Sprite();
            icon.x = 9;
            icon.y = 23;
            outer.addChild(icon);
            var model:MovieClip = new MovieClip();
            model.x = 17;
            model.y = -12;
            model.scaleX = model.scaleY = config.getPetMovieHDScale(source);
            icon.addChild(model);
            var art:Sprite = new Sprite();
            art.x = 3;
            art.y = 5;
            art.graphics.beginFill(0);
            art.graphics.drawRect(-80, -180, 160, 180);
            art.graphics.endFill();
            model.addChild(art);

            var originalScale:Number = model.scaleX;
            var origin:Point = model.localToGlobal(new Point());
            var width:Number = model.width;
            var height:Number = model.height;
            ModelHost.backpackTarget = target;
            ModelHost.queries = 0;
            ModelHost.lastSource = 0;
            var handler:Object = {iconRes: art, container: expectedHierarchy ? outer : icon};
            var loaded:Function = helper.scaleOnLoaded(handler, source, type);
            if (loaded != null) {
                loaded();
            }
            var scaleCorrect:Boolean = close(model.scaleX, expected) && close(model.scaleY, expected)
                && close(model.width, width * expected / originalScale)
                && close(model.height, height * expected / originalScale);
            var firstX:Number = model.scaleX;
            var firstY:Number = model.scaleY;
            if (loaded != null) {
                loaded();
            }
            var newOrigin:Point = model.localToGlobal(new Point());
            var positionCorrect:Boolean = model.x == 17 && model.y == -12 && art.x == 3 && art.y == 5
                && icon.x == 9 && icon.y == 23 && outer.x == 112 && outer.y == -48
                && close(newOrigin.x, origin.x) && close(newOrigin.y, origin.y);
            var sourceCorrect:Boolean = ModelHost.queries <= 1
                && (ModelHost.queries == 0 ? close(originalScale, expected) : ModelHost.lastSource == source);
            trace(label, scaleCorrect, close(model.scaleX, firstX) && close(model.scaleY, firstY),
                  positionCorrect, sourceCorrect);
        }

        private function close(value:Number, expected:Number):Boolean {
            return Math.abs(value - expected) < 0.00001;
        }
    }

    internal class PosterButton extends MovieClip {
        public var recordedFrame:int;
        override public function gotoAndStop(frame:Object, scene:String = null):void {
            recordedFrame = int(frame);
        }
    }

    internal class RetiredClip extends MovieClip {
        public var stops:int;

        override public function stop():void {
            super.stop();
            stops++;
        }
    }
}

package probe {
    public class ToteLoader {
        public static var calls:int, disposed:int;
        private static var receive:Function, settle:Function;
        public static function createDomain():Object { return ToteLoader; }
        public static function hasDefinition(name:String):Boolean { return name == "Tote"; }
        public static function getDefinition(name:String):Class { return ToteLoader; }
        public static function loadSingleResource(path:String, name:String, style:int, label:String,
                ready:Function, context:Object, end:Function, parent:Object, domain:Object):void {
            calls++; receive = ready; settle = end;
        }
        public static function finish(ok:Boolean):void {
            settle(ToteLoader);
            if (ok) receive(new ToteLoader(), ToteLoader);
        }
        public function dispose():void { disposed++; }
    }
    public class ModelHost {
        public static var available:Boolean = true;
        public static var simplifyListEffects:Boolean;
        public static var revision:* = 0;
        public static var backpackTarget:int = 0;
        public static var hasBackpackMorph:Boolean = false;
        public static var externalPoster:String = "";
        public static var posterTarget:int = 0;
        public static var confirmedTarget:int = 0;
        public static var visualQueries:Array = [];
        public static var callbacks:Object = {};
        public static var queries:int = 0;
        public static var lastSource:int = 0;

        public static function addCallback(name:String, callback:Function):void {
            callbacks[name] = callback;
        }

        public static function call(name:String, source:int = 0, skin:int = 0, confirmed:int = 0):* {
            if (name == "aolaWxBackpackListEffectsSimplified") return simplifyListEffects;
            if (name == "aolaWxHasBackpackMorph") return hasBackpackMorph;
            if (name == "aolaWxCustomPosterTarget") return source == 7 && skin == 11 ? externalPoster : "";
            if (name == "aolaWxMorphRevision") return revision;
            if (name == "aolaWxBackpackTarget") {
                queries++;
                lastSource = source;
                return backpackTarget;
            }
            if (name == "aolaWxVisualSkinId") {
                visualQueries.push([source, skin, confirmed].join(","));
                return posterTarget || (confirmed && (confirmedTarget || confirmed));
            }
            throw new Error(name);
        }
    }
}

package mmo.loader.scheduler {
    public class SubDomain {
        public static const PET_VIEW_DOMAIN:String = "0";
        private static var instance:SubDomain = new SubDomain();
        private var domain:Object;
        public var onDispose:Function;

        public static function getInstance():SubDomain {
            return instance;
        }

        public function getPetViewDomain():Object {
            if (domain == null) domain = {};
            return domain;
        }

        public function disposeDomain(id:String):void {
            if (id != PET_VIEW_DOMAIN) throw new Error(id);
            if (onDispose != null) onDispose();
            domain = null;
        }
    }
}

package mmo.petpackage.controller.event {
    public class PetPackageEventDispatcher {
        public static var instance:PetPackageEventDispatcher = new PetPackageEventDispatcher();
        public static var events:Array = [];
        public function openPackageHaiBao():void { events.push("open"); }
        public function closePackageHaiBao():void { events.push("close"); }
    }
}
