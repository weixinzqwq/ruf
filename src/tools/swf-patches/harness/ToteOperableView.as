package mmo.common.panel {
    public class OperableView {
        public var detached:int, closed:int;
        public function removeListeners():void { detached++; }
        public function dispose():void { closed++; }
    }
}
