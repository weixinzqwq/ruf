package aola.tools {
    import flash.display.Bitmap;
    import flash.display.BitmapData;
    import flash.display.DisplayObject;
    import flash.display.MovieClip;
    import flash.external.ExternalInterface;
    import flash.system.ApplicationDomain;
    import flash.utils.clearTimeout;
    import flash.utils.getDefinitionByName;
    import flash.utils.setTimeout;

    public final class MyProBattleEffects {
        private static function enabled(name:String):Boolean {
            try {
                return ExternalInterface.available && ExternalInterface.call(name) === true;
            } catch (error:Error) {
                return false;
            }
        }

        public static function damage():Boolean { return enabled("aolaHideBattleDamage"); }
        public static function healing():Boolean { return enabled("aolaHideBattleHealing"); }
        public static function skip():Boolean { return enabled("aolaSkipBattleAnimations"); }
        public static function skipSwitch():Boolean { return enabled("aolaSkipPetSwitchAnimations"); }

        public static function multiple(delta:Number):Boolean {
            if (delta < 0) return damage();
            if (delta > 0) return healing();
            return false;
        }

        public static function battleTarget(sourceId:int, isOwn:Boolean):int {
            try {
                if (!ExternalInterface.available) return sourceId;
                var target:int = int(ExternalInterface.call("aolaMyProBattleTarget", sourceId, isOwn));
                return target > 0 ? target : sourceId;
            } catch (error:Error) {
                return sourceId;
            }
        }

        public static function battleBurstPlan(flaId:int, fightData:Object, locaId:int, faceId:int,
                                               allEffects:Boolean, skinService:Object, pmService:Object):Object {
            try {
                if (!ExternalInterface.available) return null;
                // Match startLoad's real model ID for a projected pet as well as a normal pet.
                var player:Object = fightData.playerInfo[fightData.getSlotId(locaId)];
                if (player == null) return null;
                var sourceId:int = flaId;
                if (player.lingshouRealitySlotId != -1) {
                    var projected:Object = fightData.getPlayerInfoBySlotId(player.lingshouRealitySlotId);
                    var assets:Object = getDefinitionByName("mmo.interfaces.pet.data.PetAssetsMap");
                    sourceId = int(assets.getPetFlaId(projected.myPets[0].raceId));
                }
                if (sourceId <= 0) return null;
                var target:int = battleTarget(sourceId, faceId == 2);
                if (target == sourceId) return null;

                // Resolve the same route as the original GQ loader. ResScheduler supplies the version suffix.
                var res:Object = getDefinitionByName("mmo.play.petfight.common.config.FightResConfig");
                var config:Object = getDefinitionByName("mmo.play.petfight.common.config.GQKillBigConfig");
                var versions:Object = getDefinitionByName("mmo.loader.scheduler.VersManager");
                if (res.ExcludeIds.indexOf(target) >= 0) return null;
                var plan:Object = {target: target, paths: []};
                if (allEffects || config.isNotPlayAllEffectMv(target)) {
                    if (config.isCommonMovie(target)) {
                        var shared:Object = res.getGQKillBigCommonMovieRes(target);
                        var skin:Object = res.getGQKillBigCommonMovieSkinRes(target);
                        plan.paths.push(shared.resPath, skin.resPath);
                        plan.movieClass = shared.clsName;
                        plan.skinClass = skin.clsName;
                    } else {
                        for (var shard:int = 0; shard < res.FILE_NUM_OF_BITMAP_GQ_KILL_MOVIE; shard++) {
                            plan.paths.push(res.getBitmapGQKillBigMovieURL(target, shard));
                        }
                        plan.movieClass = res.getBitmapGQKillBigMovieConfigClsName(target);
                        plan.bitmapPrefix = res.getBitmapGQKillBigMovieBitmapClsNamePrefix(target);
                    }
                } else {
                    var simpleId:int = target;
                    if (skinService.getPetSkinInfoBySkinId(target) != null) {
                        simpleId = int(pmService.getOperationPM(target % 10000).getMaxCommonEvlution().raceId);
                    }
                    plan.paths.push(res.getSimpleGQKillBigMovieURL(simpleId));
                    plan.movieClass = res.getSimpleGQKillBigMovieClsName(simpleId, faceId);
                }
                for each (var path:String in plan.paths) {
                    if (!versions.getVersion(path)) return null;
                }
                return plan;
            } catch (error:Error) {
                return null;
            }
        }

        public static function playMappedBurst(loader:Object, plan:Object, originalMovieId:int, originalRaceId:int,
                                               faceId:int, originalType:int, onLoaded:Function):void {
            var target:int = plan.target;
            var settled:Boolean = false;
            var mapped:Function = function(movie:Object, tips:Object = null):void {
                if (settled) return;
                settled = true;
                if (movie == null) {
                    loader.loadMovie(originalMovieId, originalRaceId, faceId, onLoaded, -1, true, originalType);
                } else {
                    onLoaded.call({aolaMappedBurstId: target}, movie, tips);
                }
            };
            Object(mapped).aolaCompleteBurstPlan = plan;
            loader.loadMovie(target, target, faceId, mapped, -1, true, 0);
        }

        public static function cancelCompleteBurst(callback:Function):void {
            var plan:Object = callback == null ? null : Object(callback).aolaCompleteBurstPlan;
            if (plan != null && plan.cancel != null) plan.cancel();
        }

        public static function loadCompleteBurst(callback:Function, resDomain:Object, applyLoaded:Function):Boolean {
            var plan:Object = callback == null ? null : Object(callback).aolaCompleteBurstPlan;
            if (plan == null) return false;

            var scheduler:Object;
            var targetDomain:Object;
            var pending:Array = [];
            var remaining:int = plan.paths.length;
            var timer:uint;
            var settled:Boolean = false;
            function cancel():void {
                if (settled) return;
                settled = true;
                plan.cancel = null;
                clearTimeout(timer);
                for (var i:int = 0; i < pending.length; i++) {
                    if (pending[i] != null) scheduler.cancel(plan.paths[i], pending[i]);
                }
            }
            function fail():void {
                if (settled) return;
                cancel();
                callback(null);
            }
            function request(index:int, params:Object, priority:int):void {
                function ready(...ignored):void {
                    if (settled || pending[index] == null) return;
                    pending[index] = null;
                    if (--remaining != 0) return;
                    var movie:MovieClip;
                    try {
                        movie = completeBurstMovie(plan, targetDomain.applicationDomain);
                    } catch (error:Error) {
                        fail();
                        return;
                    }
                    if (movie == null) {
                        fail();
                    } else {
                        cancel();
                        applyLoaded(movie);
                    }
                }
                pending[index] = ready;
                // A blank class lets the scheduler report completion even when a SWF lacks its expected exports.
                scheduler.getRes(params.createTempByDomain(plan.paths[index], ready, targetDomain, "", priority, fail));
            }

            try {
                scheduler = getDefinitionByName("mmo.loader.scheduler.ResScheduler");
                var params:Object = getDefinitionByName("mmo.loader.scheduler.ResParams");
                var priority:Object = getDefinitionByName("mmo.loader.scheduler.ResPriority");
                var domains:Object = getDefinitionByName("mmo.loader.scheduler.ResDomain");
                targetDomain = domains.decorate(new ApplicationDomain(resDomain.applicationDomain));
                plan.cancel = cancel;
                timer = setTimeout(fail, 15000);
                for (var i:int = 0; i < plan.paths.length && !settled; i++) request(i, params, priority.NORMAL);
            } catch (error:Error) {
                fail();
            }
            return true;
        }

        private static function completeBurstMovie(plan:Object, domain:Object):MovieClip {
            if (plan.bitmapPrefix != null) {
                var parser:Object = getDefinitionByName("mmo.common.bitmapmovie.BitmapMovieClipParser");
                var data:String = parser.getConfigData(plan.movieClass, domain);
                if (!data) return null;
                var frames:Array = parser.parseConfig(data);
                var hasValidBitmap:Boolean = false;
                for each (var frame:Object in frames) {
                    var id:Number = frame.bitmapId;
                    if (isNaN(id) || id != int(id)) return null;
                    if (id < 0) continue;
                    if (!domain.hasDefinition(plan.bitmapPrefix + "_" + id)) return null;
                    hasValidBitmap = true;
                }
                if (!hasValidBitmap) return null;
                var bitmapMovie:Class = getDefinitionByName("mmo.common.bitmapmovie.BitmapMovieClip") as Class;
                return new bitmapMovie(frames, plan.bitmapPrefix, domain) as MovieClip;
            }

            var movieType:Class = domain.getDefinition(plan.movieClass) as Class;
            var movie:MovieClip = new movieType() as MovieClip;
            if (movie == null || plan.skinClass == null) return movie;
            movie.gotoAndStop(1);
            var pet:MovieClip = movie.getChildByName("mcPet") as MovieClip;
            var anchor:DisplayObject = pet == null ? null : pet.getChildByName("mcLocation");
            if (anchor == null) return null;
            var skinType:Class = domain.getDefinition(plan.skinClass) as Class;
            var skin:BitmapData = new skinType() as BitmapData;
            if (skin == null) return null;
            var bitmap:Bitmap = new Bitmap(skin, "auto", true);
            bitmap.x = anchor.x;
            bitmap.y = anchor.y;
            pet.addChild(bitmap);
            return movie;
        }

        public static function loadedBurstId(callbackContext:*, originalId:int):int {
            if (callbackContext != null && Object(callbackContext).hasOwnProperty("aolaMappedBurstId")) {
                return int(callbackContext.aolaMappedBurstId);
            }
            return originalId;
        }

    }
}
