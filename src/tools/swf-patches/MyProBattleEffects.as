package aola.tools {
    import flash.external.ExternalInterface;
    import flash.utils.getDefinitionByName;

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

        public static function battleBurstTarget(flaId:int, fightData:Object, locaId:int, faceId:int,
                                                 allEffects:Boolean, skinService:Object, pmService:Object):int {
            try {
                if (!ExternalInterface.available) return 0;
                // Match startLoad's real model ID for a projected pet as well as a normal pet.
                var player:Object = fightData.playerInfo[fightData.getSlotId(locaId)];
                if (player == null) return 0;
                var sourceId:int = flaId;
                if (player.lingshouRealitySlotId != -1) {
                    var projected:Object = fightData.getPlayerInfoBySlotId(player.lingshouRealitySlotId);
                    var assets:Object = getDefinitionByName("mmo.interfaces.pet.data.PetAssetsMap");
                    sourceId = int(assets.getPetFlaId(projected.myPets[0].raceId));
                }
                if (sourceId <= 0) return 0;
                var target:int = battleTarget(sourceId, faceId == 2);
                if (target == sourceId) return 0;

                // Check the same paths the official loader will choose, before assigning its ID.
                var res:Object = getDefinitionByName("mmo.play.petfight.common.config.FightResConfig");
                var config:Object = getDefinitionByName("mmo.play.petfight.common.config.GQKillBigConfig");
                var versions:Object = getDefinitionByName("mmo.loader.scheduler.VersManager");
                if (res.ExcludeIds.indexOf(target) >= 0) return 0;
                if (allEffects || config.isNotPlayAllEffectMv(target)) {
                    if (config.isCommonMovie(target)) {
                        return listed(versions, res.getGQKillBigCommonMovieRes(target).resPath)
                            && listed(versions, res.getGQKillBigCommonMovieSkinRes(target).resPath) ? target : 0;
                    }
                    // The official 6044 full movie has four default-version SWFs outside the catalog.
                    for (var shard:int = 0; shard < res.FILE_NUM_OF_BITMAP_GQ_KILL_MOVIE; shard++) {
                        if (!listed(versions, res.getBitmapGQKillBigMovieURL(target, shard), target == 6044)) return 0;
                    }
                    return target;
                }
                var simpleId:int = target;
                if (skinService.getPetSkinInfoBySkinId(target) != null) {
                    simpleId = int(pmService.getOperationPM(target % 10000).getMaxCommonEvlution().raceId);
                }
                return listed(versions, res.getSimpleGQKillBigMovieURL(simpleId)) ? target : 0;
            } catch (error:Error) {
                return 0;
            }
        }

        public static function playMappedBurst(loader:Object, target:int, originalMovieId:int, originalRaceId:int,
                                               faceId:int, originalType:int, onLoaded:Function):void {
            var settled:Boolean = false;
            loader.loadMovie(target, target, faceId, function(movie:Object, tips:Object = null):void {
                if (settled) return;
                settled = true;
                if (movie == null) {
                    loader.loadMovie(originalMovieId, originalRaceId, faceId, onLoaded, -1, true, originalType);
                } else {
                    onLoaded.call({aolaMappedBurstId: target}, movie, tips);
                }
            }, -1, true, 0);
        }

        public static function loadedBurstId(callbackContext:*, originalId:int):int {
            if (callbackContext != null && Object(callbackContext).hasOwnProperty("aolaMappedBurstId")) {
                return int(callbackContext.aolaMappedBurstId);
            }
            return originalId;
        }

        private static function listed(versions:Object, path:String, allowDefault:Boolean = false):Boolean {
            // VersManager returns "1210" for an absent SWF key.
            var version:String = versions.getVersion(path);
            return version != null && version != "" && (version != "1210" || allowDefault);
        }
    }
}
