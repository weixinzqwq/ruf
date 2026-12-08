package {
    import flash.display.MovieClip;
    import flash.display.Sprite;
    import probe.State;
    import probe.Loader;
    import mmo.common.DisplayUtil;
    import mmo.petfightnew.common.manager.FightMovieManager;
    import mmo.play.util.bitmapmovie.SyncBitmapMovieClip;
    public class PetCleanupProbe extends Sprite {
        public function PetCleanupProbe() {
            var state:State = new State();
            var clip:MovieClip = new MovieClip();
            addChild(clip);
            var loader:Loader = new Loader();
            state._currentActionMovie = clip;
            state._gqKillBigMovieLoader = loader;
            state.release();
            state.release();
            trace("plain", FightMovieManager.removed, DisplayUtil.stopped, clip.parent == null,
                state._currentActionMovie == null, loader.count, state._gqKillBigMovieLoader == null);
            var bitmap:SyncBitmapMovieClip = new SyncBitmapMovieClip();
            state._currentActionMovie = bitmap;
            state.release();
            state.release();
            trace("bitmap", bitmap.count, FightMovieManager.removed, DisplayUtil.stopped, state._currentActionMovie == null);
            state._onLoaded = function():void {};
            state._domain = {};
            state.common(); state.parse(); state.success(); state.failure();
            trace("active", state.calls);
            state._isDisposed = true;
            state.common(); state.parse(); state.success(); state.failure();
            trace("disposed", state.calls);
            state._isDisposed = false;
            state._domain = null;
            state.parse();
            trace("missing-domain", state.calls);
            state._domain = {};
            state._onLoaded = null;
            state.success();
            state.failure();
            trace("missing-callback", state.calls);
            state._isLoading = true;
            state.loadQueue = [];
            state._preloadQueue = [];
            state.callBack = function():void {};
            state.resumePreload();
            state.releasePreload();
            state.resumePreload();
            trace("retired-preload", state.preloadCalls, state.callBack == null, !state._isLoading,
                state.loadQueue == null, state._preloadQueue == null);
        }
    }
}
package probe {
    import flash.display.MovieClip;
    // Production instruction blocks are inserted at the start of these methods.
    public class State {
        public var _currentActionMovie:MovieClip, _gqKillBigMovieLoader:Loader, _domain:Object, _onLoaded:Function;
        public var _isDisposed:Boolean, calls:int;
        public var _isLoading:Boolean, loadQueue:Array, _preloadQueue:Array, callBack:Function, preloadCalls:int;
        public function release():void {}
        public function common():void { calls++; }
        public function parse():void { calls++; }
        public function success():void { calls++; }
        public function failure():void { calls++; }
        public function releasePreload():void {}
        public function resumePreload():void { preloadCalls++; }
    }
}
package probe {
    public class Loader { public var count:int; public function dispose():void { count++; } }
}
package mmo.play.util.bitmapmovie {
    import flash.display.MovieClip;
    public class SyncBitmapMovieClip extends MovieClip { public var count:int; public function dispose():void { count++; } }
}
package mmo.common {
    import flash.display.MovieClip;
    public class DisplayUtil {
        public static var stopped:int;
        public static function stopAndRemove(clip:MovieClip):void {
            stopped++;
            clip.stop();
            if (clip.parent) clip.parent.removeChild(clip);
        }
    }
}
package mmo.petfightnew.common.manager {
    import flash.display.MovieClip;
    public class FightMovieManager {
        public static var instance:FightMovieManager = new FightMovieManager(), removed:int;
        public function removeMovie(clip:MovieClip):void { removed++; }
    }
}
