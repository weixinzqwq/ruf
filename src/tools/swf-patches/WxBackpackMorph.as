package aola.tools {
    import flash.display.Bitmap;
    import flash.display.BitmapData;
    import flash.display.BlendMode;
    import flash.display.DisplayObject;
    import flash.display.DisplayObjectContainer;
    import flash.display.MovieClip;
    import flash.events.Event;
    import flash.events.IOErrorEvent;
    import flash.external.ExternalInterface;
    import flash.filters.BlurFilter;
    import flash.filters.GlowFilter;
    import flash.geom.Rectangle;
    import flash.media.Sound;
    import flash.media.SoundChannel;
    import flash.net.URLRequest;
    import flash.utils.Dictionary;
    import flash.utils.getDefinitionByName;

    public final class WxBackpackMorph {
        private static var lastRevision:Number = 0;
        private static var view:DisplayObject;
        private static var updateView:Function;
        private static var updateIcon:Function;
        private static var resetIcon:Function;
        private static var updateControls:Function;
        private static var updateHeads:Dictionary = new Dictionary(true);
        private static var refreshingView:Boolean;
        private static var activeBackground:DisplayObject;
        private static var backgroundGeneration:uint;
        private static var sound:Sound;
        private static var channel:SoundChannel;
        private static var slots:Dictionary = new Dictionary(true);
        private static var originalSlotEffects:Dictionary = new Dictionary(true);
        // A definition may survive the panel that loaded it. Never retain its domain or an old view.
        private static const toteClasses:Dictionary = new Dictionary(true);
        private static const toteLoads:Dictionary = new Dictionary(true);

        public static function aolaLoadTote(owner:DisplayObject, loader:Class, path:String, name:String,
                                            style:int, label:String, done:Function, domains:Class):void {
            if (toteLoads[owner]) return;
            for (var key:Object in toteClasses) {
                var panel:Class = key as Class;
                if (panel) {
                    // The reviewed onLoaded callback only uses the panel argument.
                    done(new panel(), null);
                    return;
                }
            }
            var ticket:Object = {owner:owner, done:done};
            toteLoads[owner] = ticket;
            startTote(ticket, loader, path, name, style, label, domains.createDomain());
        }

        private static function startTote(ticket:Object, loader:Class, path:String, name:String,
                                          style:int, label:String, domain:Object):void {
            loader.loadSingleResource(path, name, style, label, function(view:Object, loaded:Object):void {
                if (!ticket.done) {
                    if (view && "dispose" in view) view.dispose();
                    return;
                }
                if (loaded && loaded.hasDefinition(name)) {
                    var panel:Class = loaded.getDefinition(name) as Class;
                    if (panel) toteClasses[panel] = true;
                }
                var deliver:Function = ticket.done;
                ticket.done = null;
                deliver(view, loaded);
            }, null, function(loaded:Object):void {
                // SimpleCustomLoader calls this on success, error and cancellation before delivery.
                if (ticket.owner) delete toteLoads[ticket.owner];
                ticket.owner = null;
            }, null, domain);
        }

        public static function aolaForgetTote(owner:DisplayObject):void {
            var ticket:Object = toteLoads[owner];
            if (ticket) {
                delete toteLoads[owner];
                ticket.owner = null;
                ticket.done = null;
            }
        }

        public static function stopRetired(item:DisplayObject):DisplayObject {
            if (item is MovieClip) MovieClip(item).stop();
            stopRetiredChildren(item as DisplayObjectContainer);
            return item;
        }

        public static function stopRetiredChildren(container:DisplayObjectContainer):void {
            if (!container) return;
            for (var i:int = 0; i < container.numChildren; i++) stopRetired(container.getChildAt(i));
        }

        public static function stopRetiredChild(container:DisplayObjectContainer, index:int):void {
            stopRetired(container.getChildAt(index));
        }

        private static function simplifyListEffects():Boolean {
            try {
                return ExternalInterface.available &&
                    ExternalInterface.call("aolaWxBackpackListEffectsSimplified") === true;
            } catch (error:Error) {
                return false;
            }
        }

        public static function restoreSlotEffects(slot:MovieClip):void {
            if (!slots[slot]) return;
            slots[slot] = false;
            for (var i:int = 0; i < slot.numChildren; i++) {
                var child:DisplayObject = slot.getChildAt(i);
                var filters:Array = originalSlotEffects[child];
                if (!filters) continue;
                child.blendMode = BlendMode.ADD;
                child.filters = filters;
                delete originalSlotEffects[child];
            }
        }

        public static function updateSlotEffects(slot:MovieClip):void {
            var head:Object = updateHeads[slot];
            if (head && !head.loaded && slot.visible && slot.stage) reloadOnStageHead(head);
            if (!(slot in slots)) slots[slot] = false;
            if (simplifyListEffects()) applySlotEffects(slot);
            else restoreSlotEffects(slot);
        }

        private static function applySlotEffects(slot:MovieClip):void {
            for (var i:int = 0; i < slot.numChildren; i++) {
                var child:DisplayObject = slot.getChildAt(i);
                // Only the unnamed additive slot decorations carry these filters.
                if (!(child is MovieClip) || child.blendMode != BlendMode.ADD ||
                    !/^instance[0-9]+$/.test(child.name)) continue;
                var filters:Array = child.filters;
                var remaining:Array = [];
                for each (var filter:Object in filters)
                    if (!(filter is GlowFilter) && !(filter is BlurFilter)) remaining.push(filter);
                if (remaining.length == filters.length) continue;
                originalSlotEffects[child] = filters;
                slots[slot] = true;
                child.filters = remaining;
                child.blendMode = BlendMode.NORMAL;
            }
        }

        private static function refreshSlotEffects():Boolean {
            if (!view || !view.stage) return false;
            var simplify:Boolean = simplifyListEffects();
            for (var slot:Object in slots) {
                if (simplify && slot.stage) applySlotEffects(MovieClip(slot));
                else restoreSlotEffects(MovieClip(slot));
            }
            return true;
        }

        private static function mappedOfficialSkinId(service:Object, viewId:uint, sourceSkinId:uint):uint {
            if (!ExternalInterface.available || !service || !viewId) return 0;
            try {
                var candidate:uint = uint(ExternalInterface.call("aolaWxVisualSkinId", viewId, sourceSkinId));
                if (candidate) return service.getPetSkinInfoBySkinId(candidate) ? candidate : 0;
                candidate = uint(ExternalInterface.call("aolaWxBackpackTarget", viewId));
                if (candidate && service.getPetSkinInfoBySkinId(candidate)) {
                    var confirmed:uint = uint(ExternalInterface.call(
                        "aolaWxVisualSkinId", viewId, sourceSkinId, candidate));
                    if (confirmed == candidate) return candidate;
                }
            } catch (error:Error) {
            }
            return 0;
        }

        public static function visualSkinId(service:Object, viewId:uint, sourceSkinId:uint):uint {
            var mapped:uint = mappedOfficialSkinId(service, viewId, sourceSkinId);
            return mapped ? mapped : sourceSkinId;
        }

        public static function suppressSourceVisual(service:Object, pet:Object):Boolean {
            if (!pet || !ExternalInterface.available || customPosterTarget(pet)) return false;
            if (service && mappedOfficialSkinId(service, pet.viewId, sourceSkinId(pet)) > 0) return false;
            try {
                return ExternalInterface.call("aolaWxHasBackpackMorph", pet.viewId) === true;
            } catch (error:Error) {
                return false;
            }
        }

        public static function skipSourceVisual(service:Object, pet:Object):Boolean {
            return Boolean(customPosterTarget(pet)) || suppressSourceVisual(service, pet);
        }

        public static function skinVisualId(sourceSkinId:uint, service:Object, pet:Object):uint {
            if (!pet || !service || !ExternalInterface.available) return sourceSkinId;
            var mapped:uint = mappedOfficialSkinId(service, pet.viewId, sourceSkinId);
            if (mapped) return mapped;
            return suppressSourceVisual(service, pet) ? 0 : sourceSkinId;
        }

        private static var poster:Bitmap;
        private static var closedPosters:Object = {};

        public static function customPosterTarget(pet:Object):String {
            if (!pet || !ExternalInterface.available) return "";
            try {
                var target:* = ExternalInterface.call("aolaWxCustomPosterTarget", pet.viewId, sourceSkinId(pet));
                return target is String ? target : "";
            } catch (error:Error) { return ""; }
        }

        private static function posterKey(pet:Object, target:String):String {
            return pet.viewId + ":" + sourceSkinId(pet) + ":" + target;
        }

        public static function posterOpen(pet:Object):Boolean {
            var target:String = customPosterTarget(pet);
            return target != "" && !closedPosters[posterKey(pet, target)];
        }

        public static function setPosterOpen(pet:Object, open:Boolean):Boolean {
            var target:String = customPosterTarget(pet);
            if (!target) return false;
            var key:String = posterKey(pet, target);
            if (open) delete closedPosters[key];
            else closedPosters[key] = true;
            return true;
        }

        public static function clickPoster(pet:Object, open:Boolean):Boolean {
            if (!setPosterOpen(pet, open)) return false;
            var dispatcher:Object = getDefinitionByName("mmo.petpackage.controller.event.PetPackageEventDispatcher");
            if (open) dispatcher.instance.openPackageHaiBao();
            else dispatcher.instance.closePackageHaiBao();
            return true;
        }

        public static function posterButton(service:Object, pet:Object, button:MovieClip):Boolean {
            if (customPosterTarget(pet)) {
                button.visible = true;
                button.gotoAndStop(posterOpen(pet) ? 2 : 1);
                return true;
            }
            if (suppressSourceVisual(service, pet)) {
                button.visible = false;
                return true;
            }
            return false;
        }

        public static function clearPoster():void {
            if (!poster) return;
            if (poster.parent) poster.parent.removeChild(poster);
            var data:BitmapData = poster.bitmapData;
            poster.bitmapData = null;
            data.dispose();
            poster = null;
        }

        public static function mountPoster(service:Object, pet:Object, bg:DisplayObjectContainer):Boolean {
            if (customPosterTarget(pet)) {
                if (posterOpen(pet)) {
                    clearPoster();
                    poster = new Bitmap(new BitmapData(960,560,true,0));
                    poster.name = "__aola_wx_poster__" + pet.viewId + "__" + sourceSkinId(pet);
                    poster.scrollRect = new Rectangle(0, 0, 960, 560);
                    bg.addChild(poster);
                }
                return true;
            }
            if (suppressSourceVisual(service, pet)) {
                clearPoster();
                return true;
            }
            return false;
        }

        public static function skipPosterIntro(service:Object, pet:Object, callback:Function):Boolean {
            if (!skipSourceVisual(service, pet)) return false;
            if (callback != null) callback();
            return true;
        }

        public static function posterIconOpen(original:Boolean, service:Object, pet:Object, container:DisplayObject):Boolean {
            if (customPosterTarget(pet)) {
                var open:Boolean = posterOpen(pet);
                if (open) container.visible = false;
                return open;
            }
            if (suppressSourceVisual(service, pet)) return false;
            return packageOpen(original, service, pet, false);
        }

        public static function posterIntroInfo(info:Object, service:Object, pet:Object):Object {
            return skipSourceVisual(service, pet) ? null : info;
        }

        public static function sourceSkinId(pet:Object):uint {
            return pet.specialSkinId > 0 ? pet.specialSkinId : pet.viewId;
        }

        public static function packageOpen(original:Boolean, service:Object, pet:Object,
                                           openWhenMapped:Boolean):Boolean {
            if (customPosterTarget(pet)) return posterOpen(pet);
            if (suppressSourceVisual(service, pet)) return false;
            var skinId:uint = sourceSkinId(pet);
            return visualSkinId(service, pet.viewId, skinId) == skinId ? original : openWhenMapped;
        }

        public static function preMoviePreference(raw:uint, service:Object, pet:Object):uint {
            return visualSkinId(service, pet.viewId, raw) == raw ? raw : pet.viewId;
        }

        public static function preMovieSkinId(original:uint, service:Object, pet:Object):uint {
            if (suppressSourceVisual(service, pet)) return 0;
            var source:uint = sourceSkinId(pet);
            var mapped:uint = visualSkinId(service, pet.viewId, source);
            return mapped == source ? original : mapped;
        }

        public static function useDIYBackground(original:int, service:Object, pet:Object):int {
            if (skipSourceVisual(service, pet)) return 0;
            var skinId:uint = sourceSkinId(pet);
            return visualSkinId(service, pet.viewId, skinId) == skinId ? original : 0;
        }

        public static function showPetModel(original:Boolean, service:Object, pet:Object):Boolean {
            if (customPosterTarget(pet)) return !posterOpen(pet);
            if (suppressSourceVisual(service, pet)) return true;
            var id:uint = sourceSkinId(pet);
            var mapped:uint = visualSkinId(service, pet.viewId, id);
            if (id == mapped) return original;
            var info:Object = service.getPetSkinInfoBySkinId(mapped);
            return info ? Boolean(info.showPet) : true;
        }

        public static function hideModelAfterMappedPreMovie(service:Object, pet:Object):Boolean {
            return pet && !showPetModel(true, service, pet);
        }

        public static function unchangedSelection(unchanged:Boolean):Boolean {
            return unchanged && !refreshingView;
        }

        public static function beginBackground(bg:DisplayObject):void {
            if (poster && poster.parent === bg) clearPoster();
            activeBackground = bg;
            backgroundGeneration++;
        }

        public static function forgetBackground(bg:DisplayObject):void {
            if (activeBackground === bg) beginBackground(null);
        }

        public static function guardBackground(bg:DisplayObject, callback:Function):Function {
            var generation:uint = backgroundGeneration;
            return function(...args):void {
                if (bg && bg.parent && bg === activeBackground && backgroundGeneration == generation) {
                    callback.apply(null, args);
                }
            };
        }

        public static function registerView(owner:DisplayObject, callback:Function):void {
            if (!ExternalInterface.available) return;
            view = owner;
            updateView = callback;
            try {
                ExternalInterface.addCallback("onAolaWxVisualRefresh", refreshView);
                ExternalInterface.addCallback("onAolaWxBackpackListEffectsRefresh", refreshSlotEffects);
            } catch (error:Error) {
            }
        }

        public static function unregisterView(owner:DisplayObject):void {
            if (view !== owner) return;
            clearPoster();
            closedPosters = {};
            view = null;
            updateView = updateIcon = resetIcon = updateControls = null;
            for (var registered:Object in updateHeads) {
                stopWatchingHead(registered);
                disposeHead(updateHeads[registered]);
            }
            updateHeads = new Dictionary(true);
            for (var slot:Object in slots) restoreSlotEffects(MovieClip(slot));
            slots = new Dictionary(true);
            originalSlotEffects = new Dictionary(true);
            stopTalk();
            try {
                ExternalInterface.addCallback("onAolaWxVisualRefresh", null);
                ExternalInterface.addCallback("onAolaWxBackpackListEffectsRefresh", null);
            } catch (error:Error) {
            }
        }

        public static function registerIcon(reset:Function, update:Function):void {
            if (!view) return;
            resetIcon = reset;
            updateIcon = update;
        }

        public static function registerControls(preMovie:Function, talk:Function, caiDan:Function):void {
            if (!view) return;
            updateControls = function():void {
                preMovie();
                talk();
                caiDan();
            };
        }

        public static function registerHead(owner:DisplayObject, update:Function, loader:Object):void {
            if (!view || !loader) return;
            if (view.stage) {
                for (var other:Object in updateHeads) {
                    var existing:Object = updateHeads[other];
                    if (other.stage) {
                        if (!existing.seenOnStage) stopWatchingHead(other);
                        existing.seenOnStage = true;
                    } else if (other !== owner && existing.seenOnStage) {
                        stopWatchingHead(other);
                        delete updateHeads[other];
                        disposeHead(existing);
                    }
                }
            }
            var previous:Object = updateHeads[owner];
            if (previous) stopWatchingHead(owner);
            // updateUI registers after starting the load, sometimes on the same loader.
            if (previous && previous.loader !== loader) {
                delete updateHeads[owner];
                disposeHead(previous);
            }
            updateHeads[owner] = {update:update, loader:loader, loaded:true, seenOnStage:Boolean(owner.stage)};
            if (!owner.stage) owner.addEventListener(Event.ADDED_TO_STAGE, headAddedToStage, false, 0, true);
        }

        private static function headAddedToStage(event:Event):void {
            var owner:Object = event.currentTarget;
            var head:Object = updateHeads[owner];
            stopWatchingHead(owner);
            if (!head) return;
            head.seenOnStage = true;
            if (view && view.stage && owner.visible) reloadOnStageHead(head);
        }

        private static function reloadOnStageHead(head:Object):void {
            if (head.loaded) return;
            head.loaded = true;
            head.update();
        }

        private static function stopWatchingHead(owner:Object):void {
            owner.removeEventListener(Event.ADDED_TO_STAGE, headAddedToStage);
        }

        private static function disposeHead(head:Object):void {
            if (!head.loaded) return;
            head.loaded = false;
            try { head.loader.dispose(); } catch (error:Error) {}
        }

        private static function refreshView():Boolean {
            if (!view || !view.stage || !updateIcon) return false;
            stopTalk();
            refreshingView = true;
            try {
                if (resetIcon) resetIcon();
                for (var owner:Object in updateHeads) {
                    var head:Object = updateHeads[owner];
                    disposeHead(head);
                    if (owner.stage) {
                        stopWatchingHead(owner);
                        head.seenOnStage = true;
                    } else if (head.seenOnStage) {
                        stopWatchingHead(owner);
                        delete updateHeads[owner];
                    }
                }
                refresh();
                updateIcon(null);
                if (updateControls) updateControls();
                for (owner in updateHeads) {
                    head = updateHeads[owner];
                    if (owner.stage && owner.visible) reloadOnStageHead(head);
                }
                updateView();
            } finally {
                refreshingView = false;
            }
            return true;
        }

        public static function stopTalkOnSelection(current:Object, next:Object):void {
            if (!current || !next || current.id != next.id || current.viewId != next.viewId ||
                sourceSkinId(current) != sourceSkinId(next)) stopTalk();
        }

        public static function handleTalk(service:Object, pet:Object, original:uint):Boolean {
            var skinId:uint = visualSkinId(service, pet.viewId, original);
            var info:Object = service.getPetSkinInfoBySkinId(skinId);
            if (info && info.unlockTalkItemId) return skinId != original;
            playTalk(service, skinId);
            return true;
        }

        public static function showTalkButton(original:Boolean, service:Object, pet:Object):Boolean {
            if (!original || suppressSourceVisual(service, pet)) return false;
            var id:uint = sourceSkinId(pet);
            var mapped:uint = visualSkinId(service, pet.viewId, id);
            if (mapped == id) return true;
            var info:Object = service.getPetSkinInfoBySkinId(mapped);
            return info && !info.unlockTalkItemId;
        }

        public static function playTalk(service:Object, skinId:uint):void {
            stopTalk();
            var info:Object = service.getPetSkinInfoBySkinId(skinId);
            if (!info || !info.hasTalk) return;
            try {
                var versions:Object = getDefinitionByName("mmo.loader.scheduler.VersManager");
                sound = new Sound();
                sound.addEventListener(Event.COMPLETE, onTalkLoaded);
                sound.addEventListener(IOErrorEvent.IO_ERROR, stopTalk);
                sound.load(versions.getVerURLRequest(info.talkRes) as URLRequest);
            } catch (error:Error) {
                stopTalk();
            }
        }

        private static function onTalkLoaded(event:Event):void {
            if (event.target !== sound) return;
            channel = sound.play();
            if (channel) channel.addEventListener(Event.SOUND_COMPLETE, stopTalk);
            else stopTalk();
        }

        public static function stopTalk(event:Event = null):void {
            if (sound) {
                sound.removeEventListener(Event.COMPLETE, onTalkLoaded);
                sound.removeEventListener(IOErrorEvent.IO_ERROR, stopTalk);
                try { sound.close(); } catch (error:Error) {}
                sound = null;
            }
            if (channel) {
                channel.removeEventListener(Event.SOUND_COMPLETE, stopTalk);
                channel.stop();
                channel = null;
            }
        }

        public static function scaleOnLoaded(handler:Object, sourceId:int, iconType:int):Function {
            if (!ExternalInterface.available) return null;
            var config:Object;
            try {
                config = getDefinitionByName("mmo.interfaces.pet.peticon.PetIconConfig");
                if (!config.isNewMovieIcon(sourceId, iconType)) return null;
            } catch (error:Error) {
                return null;
            }
            var handled:Boolean = false;
            return function():void {
                if (handled) return;
                handled = true;
                try {
                    var targetId:int = int(ExternalInterface.call("aolaWxBackpackTarget", sourceId));
                    if (targetId <= 0 || targetId == sourceId) return;
                    var ratio:Number = config.getPetMovieHDScale(targetId) / config.getPetMovieHDScale(sourceId);
                    if (!isFinite(ratio) || ratio <= 0 || ratio == 1) return;

                    // iconRes is the inner bitmap movie. The HD scale belongs to
                    // its wrapper, within the icon already aligned by the game.
                    var icon:DisplayObject = handler.iconRes as DisplayObject;
                    var model:DisplayObject = icon ? icon.parent : null;
                    if (!model || !model.parent || model.parent.parent !== handler.container) return;
                    model.scaleX *= ratio;
                    model.scaleY *= ratio;
                } catch (error:Error) {
                }
            };
        }

        public static function refresh():Boolean {
            if (!ExternalInterface.available) return false;
            try {
                var reported:* = ExternalInterface.call("aolaWxMorphRevision");
                if (reported === null || reported === undefined) return false;
                var revision:Number = Number(reported);
                if (!isFinite(revision) || revision < 0 || revision == lastRevision) return false;

                var subDomain:Object = getDefinitionByName("mmo.loader.scheduler.SubDomain");
                subDomain.getInstance().disposeDomain(subDomain.PET_VIEW_DOMAIN);
                lastRevision = revision;
                return true;
            } catch (error:Error) {
                return false;
            }
        }
    }
}
