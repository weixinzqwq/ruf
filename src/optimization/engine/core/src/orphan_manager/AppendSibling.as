package {
    import flash.display.MovieClip;
    public class AppendSibling extends MovieClip {
        public function AppendSibling() {
            super();
            var sibling:MovieClip = MovieClip(parent).extra;
            sibling.addFrameScript(0, sibling.stop);
            parent.addChild(sibling);
        }
    }
}
