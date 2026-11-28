package {
    import flash.display.Bitmap;
    import flash.display.MovieClip;
    import flash.display.Sprite;
    import flash.system.ApplicationDomain;
    import flash.utils.ByteArray;
    import flash.utils.getDefinitionByName;
    import flash.utils.setTimeout;
    import probe.external.ExternalInterface;
    import probe.movie.ProbeBitmap;
    import probe.movie.ProbeCommonMovie;
    import mmo.common.bitmapmovie.BitmapMovieClip;
    import mmo.loader.scheduler.ResPriority;
    import mmo.loader.scheduler.ResScheduler;
    import mmo.loader.scheduler.VersManager;
    import mmo.play.petfight.common.config.FightResConfig;
    import mmo.play.petfight.common.config.GQKillBigConfig;

    public class MyProBurstProbe extends Sprite {
        private var effects:Object;
        private var player:Object = {lingshouRealitySlotId: -1};
        private var fight:Object = {
            playerInfo: [player],
            getSlotId: function(locaId:int):int { return 0; },
            getPlayerInfoBySlotId: function(slot:int):Object { return {myPets: [{raceId: 110}]}; }
        };
        private var skin:Object = {
            getPetSkinInfoBySkinId: function(id:int):Object { return id == 10456 ? {} : null; }
        };
        private var pm:Object = {
            getOperationPM: function(id:int):Object {
                return {getMaxCommonEvlution: function():Object { return {raceId: id + 1}; }};
            }
        };

        public function MyProBurstProbe() {
            effects = getDefinitionByName("aola.tools.MyProBattleEffects");
            testPlan();
            testBitmap();
            testCommon();
            testSimple();
            testCancellation();
            testTimeout();
        }

        private function plan(target:int, face:int = 2, all:Boolean = true):Object {
            ExternalInterface.targets[123] = target;
            ExternalInterface.last = "-";
            return effects.battleBurstPlan(123, fight, 6, face, all, skin, pm);
        }

        private function check(label:String, ok:Boolean):void {
            if (!ok) throw new Error(label);
        }

        private function passed(label:String, ok:Boolean):void {
            check(label, ok);
            trace(label);
        }

        private function testPlan():void {
            passed("no-rule", plan(0) == null && ExternalInterface.last == "123/true");
            var value:Object = plan(6045);
            passed("default-bitmap-plan", value.target == 6045 && value.paths.join(",") ==
                   "full-6045-0,full-6045-1,full-6045-2,full-6045-3" &&
                   value.movieClass == "config-6045" && value.bitmapPrefix == "bitmap-6045");
            passed("enemy-off", plan(6045, 1) == null && ExternalInterface.last == "123/false");
            ExternalInterface.enemy = true;
            value = plan(6045, 1);
            passed("enemy-on", value.target == 6045 && ExternalInterface.last == "123/false");
            VersManager.versions["full-6045-1"] = "11";
            value = plan(6045);
            passed("mixed-versions", value.target == 6045 && value.paths.length == 4);
            VersManager.versions["full-6045-1"] = "";
            passed("catalog-not-ready", plan(6045) == null);
            delete VersManager.versions["full-6045-1"];

            GQKillBigConfig.common[6001] = true;
            value = plan(6001);
            passed("default-common-plan", value.target == 6001 && value.paths.join(",") == "shared,skin-6001" &&
                   value.movieClass == "shared-class" && value.skinClass == "skin-class-6001");
            GQKillBigConfig.forceFull[6001] = true;
            value = plan(6001, 2, false);
            passed("forced-full", value.paths.join(",") == "shared,skin-6001");
            FightResConfig.ExcludeIds = [6001];
            passed("excluded", plan(6001) == null);
            FightResConfig.ExcludeIds = [];
            value = plan(10456, 1, false);
            passed("default-simple-skin-plan", value.target == 10456 && value.paths.join(",") == "simple-457" &&
                   value.movieClass == "simple-class-457-1");

            player.lingshouRealitySlotId = 4;
            ExternalInterface.targets[210] = 6045;
            value = plan(0);
            passed("projected-model", value.target == 6045 && ExternalInterface.last == "210/true");
            player.lingshouRealitySlotId = -1;
            ExternalInterface.available = false;
            passed("host-absent", plan(6045) == null);
            ExternalInterface.available = true;
            ExternalInterface.fail = true;
            passed("host-error", plan(6045) == null);
            ExternalInterface.fail = false;
        }

        private function bitmapExports(value:Object):Object {
            var exports:Object = {};
            exports[value.movieClass] = MovieClip;
            exports[value.bitmapPrefix + "_0"] = ProbeBitmap;
            exports[value.bitmapPrefix + "_1"] = ProbeBitmap;
            return exports;
        }

        private function begin(value:Object, exports:Object, config:String = "0,0,0;1,0,0;0,1,0"):Object {
            var originalApp:ApplicationDomain = new ApplicationDomain(ApplicationDomain.currentDomain);
            var originalMemory:ByteArray = new ByteArray();
            originalMemory.length = ApplicationDomain.MIN_DOMAIN_MEMORY_LENGTH;
            originalApp.domainMemory = originalMemory;
            var domain:Object = {applicationDomain:originalApp, definitions:{}};
            var originalMovie:MovieClip = new MovieClip();
            var tips:MovieClip = new MovieClip();
            var originalContext:Object = {};
            var state:Object = {calls:[], played:[], original:originalMovie, domain:domain};
            var onLoaded:Function = function(movie:MovieClip, movieTips:MovieClip):void {
                state.played.push({id:effects.loadedBurstId(this, 4280), movie:movie,
                                   tips:movieTips === tips, originalContext:this === originalContext});
            };
            var loader:Object = {
                loadMovie: function(movieId:int, raceId:int, faceId:int, callback:Function,
                                    quality:int, forceFull:Boolean, type:int):void {
                    state.calls.push([movieId, raceId, faceId, quality, forceFull, type, callback === onLoaded].join(","));
                    if (callback === onLoaded) {
                        check("stock-load-unchanged", !effects.loadCompleteBurst(callback, domain, function(...ignored):void {
                            throw new Error("strict hook intercepted stock load");
                        }));
                        callback.call(originalContext, originalMovie, tips);
                        return;
                    }
                    state.callback = callback;
                    check("strict-hook-claimed", effects.loadCompleteBurst(callback, domain, function(movie:MovieClip):void {
                        callback.call(null, movie, tips);
                    }));
                }
            };
            ResScheduler.offer(exports, config);
            effects.playMappedBurst(loader, value, 4280, 4321, 1, 1, onLoaded);
            check("mapped-load-arguments", state.calls[0] == [value.target, value.target, 1, -1, true, 0, false].join(","));
            return state;
        }

        private function success(state:Object, target:int):Boolean {
            return state.calls.length == 1 && state.played.length == 1 &&
                   state.played[0].id == target && state.played[0].movie != state.original &&
                   state.played[0].tips && !state.played[0].originalContext;
        }

        private function fallback(state:Object):Boolean {
            return state.calls.length == 2 && state.calls[1] == "4280,4321,1,-1,true,1,true" &&
                   state.played.length == 1 && state.played[0].id == 4280 &&
                   state.played[0].movie === state.original && state.played[0].tips && state.played[0].originalContext;
        }

        private function testBitmap():void {
            var value:Object = plan(6045);
            var paths:Array = value.paths;
            var exports:Object = bitmapExports(value);
            ResScheduler.reset();
            var state:Object = begin(value, exports);
            check("all-paths-queued", ResScheduler.requests.length == 4);
            var targetDomain:Object = ResScheduler.requests[0].domain;
            check("fresh-target-child-domain", targetDomain !== state.domain &&
                  targetDomain.realDomain.parentDomain.domainMemory === state.domain.applicationDomain.domainMemory);
            for (var i:int = 0; i < 4; ++i) {
                var req:Object = ResScheduler.requests[i];
                check("same-target-domain", req.path == paths[i] && req.domain === targetDomain &&
                      req.cls == "" && req.priority == ResPriority.NORMAL);
            }
            ResScheduler.complete(paths[3]);
            ResScheduler.complete(paths[0]);
            ResScheduler.complete(paths[0]);
            ResScheduler.complete(paths[1]);
            check("waits-for-four-unique-parts", state.played.length == 0);
            ResScheduler.complete(paths[2]);
            passed("bitmap-complete-once", success(state, 6045) &&
                   state.played[0].movie is BitmapMovieClip &&
                   state.played[0].movie.prefix == value.bitmapPrefix);

            ResScheduler.reset();
            state = begin(value, exports);
            ResScheduler.complete(paths[0]);
            ResScheduler.fail(paths[1]);
            ResScheduler.complete(paths[2]);
            ResScheduler.complete(paths[3]);
            ResScheduler.fail(paths[2]);
            passed("bitmap-missing-middle-fallback-once", fallback(state));

            ResScheduler.reset();
            state = begin(value, exports);
            ResScheduler.complete(paths[0]);
            ResScheduler.complete(paths[1]);
            ResScheduler.complete(paths[2]);
            check("missing-last-not-played-partially", state.played.length == 0);
            ResScheduler.fail(paths[3]);
            ResScheduler.complete(paths[3]);
            passed("bitmap-missing-last-fallback-once", fallback(state));

            ResScheduler.reset();
            delete exports[value.bitmapPrefix + "_1"];
            state = begin(value, exports);
            for each (var path:String in paths) ResScheduler.complete(path);
            passed("bitmap-missing-frame-export", fallback(state));

            ResScheduler.reset();
            exports = bitmapExports(value);
            state = begin(value, exports, "0,0,0;-1,0,0;1,1,0");
            for each (path in paths) ResScheduler.complete(path);
            passed("bitmap-mixed-blank-and-visible-frames", success(state, 6045) &&
                   state.played[0].movie.frameIds.join(",") == "0,-1,1");

            ResScheduler.reset();
            state = begin(value, exports, "-1,0,0;-1,0,0;-1,1,0");
            for each (path in paths) ResScheduler.complete(path);
            passed("bitmap-all-blank-frames-fall-back", fallback(state));

            ResScheduler.reset();
            state = begin(value, exports);
            ResScheduler.complete(paths[0]);
            ResScheduler.complete(paths[1]);
            targetDomain = ResScheduler.requests[0].domain;
            check("partial-target-has-symbol", targetDomain.definitions.hasOwnProperty(value.movieClass));
            ResScheduler.fail(paths[2]);
            passed("partial-target-exports-stay-out-of-original-domain", fallback(state) &&
                   !state.domain.definitions.hasOwnProperty(value.movieClass) &&
                   !state.domain.definitions.hasOwnProperty(value.bitmapPrefix + "_0"));
        }

        private function testCommon():void {
            var value:Object = plan(6001);
            var exports:Object = {};
            exports[value.movieClass] = ProbeCommonMovie;
            exports[value.skinClass] = ProbeBitmap;
            ResScheduler.reset();
            var state:Object = begin(value, exports);
            ResScheduler.complete(value.paths[0]);
            check("waits-for-common-skin", state.played.length == 0);
            ResScheduler.complete(value.paths[1]);
            var movie:MovieClip = state.played[0].movie;
            var pet:MovieClip = movie.getChildByName("mcPet") as MovieClip;
            var bitmap:Bitmap = pet.getChildAt(1) as Bitmap;
            passed("common-builds-skin-at-anchor", success(state, 6001) && bitmap != null &&
                   bitmap.bitmapData is ProbeBitmap && bitmap.x == 12 && bitmap.y == -8);

            ResScheduler.reset();
            state = begin(value, exports);
            ResScheduler.complete(value.paths[0]);
            ResScheduler.fail(value.paths[1]);
            ResScheduler.complete(value.paths[1]);
            passed("common-missing-skin", fallback(state));

            ResScheduler.reset();
            state = begin(value, exports);
            ResScheduler.complete(value.paths[1]);
            ResScheduler.fail(value.paths[0]);
            passed("common-missing-shared", fallback(state));

            ResScheduler.reset();
            delete exports[value.skinClass];
            state = begin(value, exports);
            ResScheduler.complete(value.paths[0]);
            ResScheduler.complete(value.paths[1]);
            passed("common-missing-skin-export", fallback(state));
        }

        private function testSimple():void {
            var value:Object = plan(10456, 1, false);
            var exports:Object = {};
            exports[value.movieClass] = MovieClip;
            ResScheduler.reset();
            var state:Object = begin(value, exports);
            ResScheduler.complete(value.paths[0]);
            passed("simple-skin-complete", success(state, 10456) && state.played[0].movie is MovieClip);

            ResScheduler.reset();
            state = begin(value, {});
            ResScheduler.complete(value.paths[0]);
            passed("simple-missing-export", fallback(state));

            ResScheduler.reset();
            ResScheduler.throwPath = value.paths[0];
            state = begin(value, exports);
            passed("simple-scheduler-throws", fallback(state));
        }

        private function testCancellation():void {
            ResScheduler.reset();
            var first:Object = plan(6045);
            var old:Object = begin(first, bitmapExports(first));
            var second:Object = plan(6045);
            var next:Object = begin(second, bitmapExports(second));
            ResScheduler.complete(first.paths[0]);
            effects.cancelCompleteBurst(old.callback);
            for (var i:int = 1; i < 4; ++i) {
                check("only-old-subscriber-canceled", ResScheduler.requests[i].canceled &&
                      !ResScheduler.requests[i + 4].canceled);
            }
            ResScheduler.complete(first.paths[1]);
            ResScheduler.fail(first.paths[2]);
            ResScheduler.complete(first.paths[3]);
            for each (var path:String in second.paths) ResScheduler.complete(path, 1);
            passed("cancel-exact-callback-and-ignore-late-dispatch", old.calls.length == 1 &&
                   old.played.length == 0 && success(next, 6045));
            passed("normal-callback", effects.loadedBurstId(null, 4280) == 4280);
        }

        private function testTimeout():void {
            ResScheduler.reset();
            var value:Object = plan(6045);
            var state:Object = begin(value, bitmapExports(value));
            setTimeout(function():void {
                for each (var path:String in value.paths) ResScheduler.complete(path);
                passed("silent-requests-time-out-and-fall-back", fallback(state));
            }, 15100);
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

package probe.movie {
    import flash.display.BitmapData;
    public class ProbeBitmap extends BitmapData {
        public function ProbeBitmap() { super(2, 3, true, 0xffffffff); }
    }
}

package probe.movie {
    import flash.display.MovieClip;
    public class ProbeCommonMovie extends MovieClip {
        override public function gotoAndStop(frame:Object, scene:String = null):void {
            if (frame !== 1 || scene != null) throw new Error("unexpected common movie frame");
        }
        public function ProbeCommonMovie() {
            var pet:MovieClip = new MovieClip();
            pet.name = "mcPet";
            addChild(pet);
            var location:MovieClip = new MovieClip();
            location.name = "mcLocation";
            location.x = 12;
            location.y = -8;
            pet.addChild(location);
        }
    }
}

package mmo.common.bitmapmovie {
    public class BitmapMovieClipParser {
        public static function getConfigData(name:String, domain:Object):String {
            return domain.hasDefinition(name) ? domain.getConfig() : "";
        }
        public static function parseConfig(config:String):Array {
            var frames:Array = [];
            for each (var frame:String in config.split(";")) {
                frames.push({bitmapId:Number(frame.split(",")[0])});
            }
            return frames;
        }
    }
}

package mmo.common.bitmapmovie {
    import flash.display.MovieClip;
    public class BitmapMovieClip extends MovieClip {
        public var prefix:String;
        public var frameIds:Array = [];
        public function BitmapMovieClip(config:Array, prefix:String, domain:Object) {
            if (config.length != 3 || !domain.hasDefinition(prefix + "_1")) throw new Error("incomplete movie");
            this.prefix = prefix;
            for each (var frame:Object in config) frameIds.push(frame.bitmapId);
        }
    }
}

package mmo.loader.scheduler {
    public class ResScheduler {
        public static var requests:Array;
        public static var throwPath:String;
        private static var offered:Object;
        private static var offeredConfig:String;
        public static function reset():void {
            requests = [];
            throwPath = null;
        }
        public static function offer(exports:Object, config:String):void {
            offered = exports;
            offeredConfig = config;
        }
        public static function getRes(resource:Object):void {
            if (resource.path == throwPath) throw new Error("failed to schedule");
            resource.exports = offered;
            resource.domain.bitmapConfig = offeredConfig;
            requests.push(resource);
        }
        public static function cancel(path:String, callback:Function):void {
            for each (var resource:Object in requests) {
                if (resource.path == path && resource.ready === callback) resource.canceled = true;
            }
        }
        private static function find(path:String, subscriber:int):Object {
            for each (var resource:Object in requests) {
                if (resource.path == path && subscriber-- == 0) return resource;
            }
            throw new Error("unexpected resource " + path);
        }
        public static function complete(path:String, subscriber:int = 0):void {
            var resource:Object = find(path, subscriber);
            for (var name:String in resource.exports) resource.domain.definitions[name] = resource.exports[name];
            resource.ready(null, null);
        }
        public static function fail(path:String):void { find(path, 0).fail(); }
    }
}

package mmo.loader.scheduler {
    public class ResParams {
        public static function createTempByDomain(path:String, ready:Function, domain:*, cls:String,
                                                 priority:int, fail:Function):Object {
            return {path:path, ready:ready, domain:domain, cls:cls, priority:priority, fail:fail};
        }
    }
}

package mmo.loader.scheduler {
    import flash.system.ApplicationDomain;

    public class ResDomain {
        public var realDomain:ApplicationDomain;
        public var applicationDomain:Object;
        public var definitions:Object = {};
        public var bitmapConfig:String;

        public static function decorate(domain:ApplicationDomain):ResDomain { return new ResDomain(domain); }

        public function ResDomain(domain:ApplicationDomain) {
            realDomain = domain;
            applicationDomain = {
                hasDefinition: function(name:String):Boolean { return definitions.hasOwnProperty(name); },
                getDefinition: function(name:String):Class {
                    if (!definitions.hasOwnProperty(name)) throw new ReferenceError(name);
                    return definitions[name] as Class;
                },
                getConfig: function():String { return bitmapConfig; }
            };
        }
    }
}

package mmo.loader.scheduler {
    public class ResPriority { public static const NORMAL:int = 6; }
}

package mmo.loader.scheduler {
    public class VersManager {
        public static var versions:Object = {};
        public static function getVersion(path:String):String {
            return versions.hasOwnProperty(path) ? versions[path] : "1210";
        }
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
        public static function getGQKillBigCommonMovieRes(id:int):Object {
            return {resPath:"shared", clsName:"shared-class"};
        }
        public static function getGQKillBigCommonMovieSkinRes(id:int):Object {
            return {resPath:"skin-" + id, clsName:"skin-class-" + id};
        }
        public static function getBitmapGQKillBigMovieURL(id:int, shard:int):String { return "full-" + id + "-" + shard; }
        public static function getBitmapGQKillBigMovieConfigClsName(id:int):String { return "config-" + id; }
        public static function getBitmapGQKillBigMovieBitmapClsNamePrefix(id:int):String { return "bitmap-" + id; }
        public static function getSimpleGQKillBigMovieURL(id:int):String { return "simple-" + id; }
        public static function getSimpleGQKillBigMovieClsName(id:int, face:int):String {
            return "simple-class-" + id + "-" + face;
        }
    }
}
