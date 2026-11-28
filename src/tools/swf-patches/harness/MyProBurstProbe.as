package {
    import flash.display.MovieClip;
    import flash.display.Sprite;
    import flash.utils.getDefinitionByName;
    import probe.external.ExternalInterface;
    import mmo.loader.scheduler.VersManager;
    import mmo.play.petfight.common.config.FightResConfig;
    import mmo.play.petfight.common.config.GQKillBigConfig;

    public class MyProBurstProbe extends Sprite {
        public function MyProBurstProbe() {
            var effects:Object = getDefinitionByName("aola.tools.MyProBattleEffects");
            var player:Object = {lingshouRealitySlotId: -1};
            var fight:Object = {
                playerInfo: [player],
                getSlotId: function(locaId:int):int { return 0; },
                getPlayerInfoBySlotId: function(slot:int):Object { return {myPets: [{raceId: 110}]}; }
            };
            var skin:Object = {
                getPetSkinInfoBySkinId: function(id:int):Object { return id == 10456 ? {} : null; }
            };
            var pm:Object = {
                getOperationPM: function(id:int):Object {
                    return {getMaxCommonEvlution: function():Object { return {raceId: id + 1}; }};
                }
            };
            function sample(name:String, face:int = 2, all:Boolean = true):void {
                ExternalInterface.last = "-";
                var id:int = effects.battleBurstTarget(123, fight, 6, face, all, skin, pm);
                trace(name + " " + id + " " + ExternalInterface.last);
            }
            sample("no-rule");
            ExternalInterface.targets[123] = 456;
            for (var i:int = 0; i < 4; i++) { VersManager.versions["full-456-" + i] = "1"; }
            sample("own-bitmap");
            sample("enemy-off", 1);
            ExternalInterface.enemy = true;
            sample("enemy-on", 1);
            delete VersManager.versions["full-456-3"];
            sample("missing-shard");
            ExternalInterface.targets[123] = 6044;
            sample("verified-default-bitmap");
            sample("unlisted-default-simple", 2, false);
            GQKillBigConfig.common[6044] = true;
            sample("unlisted-default-common");
            delete GQKillBigConfig.common[6044];
            ExternalInterface.targets[123] = 6045;
            sample("unverified-default-bitmap");
            ExternalInterface.targets[123] = 456;
            GQKillBigConfig.common[456] = true;
            VersManager.versions["shared"] = "1";
            sample("missing-common-skin");
            VersManager.versions["skin-456"] = "1";
            sample("common");
            sample("missing-simple", 2, false);
            VersManager.versions["simple-456"] = "1";
            sample("simple", 2, false);
            GQKillBigConfig.forceFull[456] = true;
            sample("forced-full", 2, false);
            FightResConfig.ExcludeIds = [456];
            sample("excluded", 2, false);
            FightResConfig.ExcludeIds = [];
            ExternalInterface.targets[123] = 10456;
            VersManager.versions["simple-457"] = "1";
            sample("simple-skin", 2, false);
            player.lingshouRealitySlotId = 4;
            ExternalInterface.targets[210] = 456;
            sample("projected-model");
            ExternalInterface.available = false;
            sample("host-absent");
            ExternalInterface.available = true;
            ExternalInterface.fail = true;
            sample("host-error");
            ExternalInterface.fail = false;

            var mappedMovie:MovieClip = new MovieClip();
            var originalMovie:MovieClip = new MovieClip();
            var tips:MovieClip = new MovieClip();
            var originalContext:Object = {};
            var pending:Function;
            var onLoaded:Function = function(movie:MovieClip, movieTips:MovieClip):void {
                trace("callback", effects.loadedBurstId(this, 4280), movie === mappedMovie,
                      movie === originalMovie, movieTips === tips, this === originalContext);
            };
            var loader:Object = {
                loadMovie: function(movieId:int, raceId:int, faceId:int, callback:Function,
                                    quality:int, forceFull:Boolean, type:int):void {
                    trace("load", movieId, raceId, faceId, quality, forceFull, type, callback === onLoaded);
                    pending = callback;
                }
            };
            effects.playMappedBurst(loader, 6044, 4280, 4321, 1, 1, onLoaded);
            pending(mappedMovie, tips);
            effects.playMappedBurst(loader, 6044, 4280, 4321, 1, 1, onLoaded);
            pending(null, tips);
            pending.call(originalContext, originalMovie, tips);
            trace("normal-callback", effects.loadedBurstId(null, 4280));
        }
    }
}

package probe.external {
    public class ExternalInterface {
        public static var available:Boolean = true;
        public static var enemy:Boolean = false;
        public static var fail:Boolean = false;
        public static var targets:Object = {};
        public static var last:String = "";
        public static function call(name:String, source:int, own:Boolean):* {
            if (name != "aolaMyProBattleTarget") throw new Error(name);
            if (fail) throw new Error("host");
            last = source + "/" + own;
            return own || enemy ? targets[source] : 0;
        }
    }
}

package mmo.loader.scheduler {
    public class VersManager {
        public static var versions:Object = {};
        public static function getVersion(path:String):String { return versions[path] || "1210"; }
    }
}

package mmo.interfaces.pet.data {
    public class PetAssetsMap {
        public static function getPetFlaId(id:int):int { return id + 100; }
    }
}

package mmo.play.petfight.common.config {
    public class GQKillBigConfig {
        public static var common:Object = {};
        public static var forceFull:Object = {};
        public static function isCommonMovie(id:int):Boolean { return Boolean(common[id]); }
        public static function isNotPlayAllEffectMv(id:int):Boolean { return Boolean(forceFull[id]); }
    }
}

package mmo.play.petfight.common.config {
    public class FightResConfig {
        public static const FILE_NUM_OF_BITMAP_GQ_KILL_MOVIE:int = 4;
        public static var ExcludeIds:Array = [];
        public static function getGQKillBigCommonMovieRes(id:int):Object { return {resPath: "shared"}; }
        public static function getGQKillBigCommonMovieSkinRes(id:int):Object { return {resPath: "skin-" + id}; }
        public static function getBitmapGQKillBigMovieURL(id:int, shard:int):String { return "full-" + id + "-" + shard; }
        public static function getSimpleGQKillBigMovieURL(id:int):String { return "simple-" + id; }
    }
}
