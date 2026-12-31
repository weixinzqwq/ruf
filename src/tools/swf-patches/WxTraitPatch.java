import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.HashMap;
import com.jpexs.decompiler.flash.SWF;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.types.InstanceInfo;
import com.jpexs.decompiler.flash.abc.types.Namespace;
import com.jpexs.decompiler.flash.abc.types.traits.TraitSlotConst;
import com.jpexs.decompiler.flash.tags.DefineSpriteTag;
import com.jpexs.decompiler.flash.tags.base.PlaceObjectTypeTag;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Keep the original filters, page drawing, confirmation and network methods.
final class WxTraitPatch extends PetTabSwitchPatch {
    static final String MAIN = "mmo.petcard2levelup.Petcard2LevelupMain";
    static final String COMBO = "mmo.petcard2levelup.component.ComboBox";
    static final int PAGE = 60;

    static void expandPage(ABC abc, int main) {
        var c = abc.constants;
        var cls = abc.class_info.get(main);
        var panel = abc.instance_info.get(main);
        var limit = (TraitSlotConst) cls.static_traits.traits.getFirst();
        var init = abc.findBody(cls.cinit_index);
        var expected = new Code(0);
        expected.op(GetLocal0); expected.op(PushScope);
        expected.op(FindProperty, limit.name_index);
        expected.op(PushByte, 20); expected.op(InitProperty, limit.name_index); expected.op(ReturnVoid);
        if (!"ppage".equals(c.getString(limit.getName(abc).name_index)) || c.getInt(limit.value_index) != 20
                || !Arrays.equals(init.getCodeBytes(), expected.toByteArray()))
            throw new IllegalArgumentException("Unexpected upgrade page size initializer");
        limit.value_index = c.getIntId(PAGE, true);
        var code = init.getCodeBytes();
        code[(int)init.getCode().code.get(3).getAddress() + 1] = PAGE;
        init.setCodeBytes(code);

        // Extend the original cellPlaces literal. The paging and selection code uses ppage.
        var pars = method(abc, panel, "initPars");
        var arrays = pars.getCode().code.stream().filter(i -> i.definition.instructionCode == NewArray
            && i.operands[0] == 20).toList();
        if (arrays.size() != 1) throw new IllegalArgumentException("Missing original upgrade slots");
        var slots = new Code(0);
        var template = (TraitSlotConst)trait(abc, panel, "c_0");
        for (int i = 20; i < PAGE; i++) {
            var slot = template.clone();
            slot.name_index = c.getPublicQnameId("c_" + i, true);
            panel.instance_traits.traits.add(slot);
            slots.op(GetLocal0); slots.op(GetProperty, slot.name_index);
        }
        int offset = (int)arrays.getFirst().getAddress();
        var bytes = pars.getCodeBytes();
        bytes[offset + 1] = PAGE;
        pars.setCodeBytes(bytes);
        insert(pars, offset, slots);
        pars.max_stack += PAGE - 20;
    }

    static void place(PlaceObjectTypeTag tag, double x, double y) {
        var m = tag.getMatrix();
        m.translateX = (int)Math.round(20 * x);
        m.translateY = (int)Math.round(20 * y);
        tag.setModified(true);
    }

    static void scale(PlaceObjectTypeTag tag, double x, double y, double sx, double sy) {
        place(tag, x, y);
        var m = tag.getMatrix();
        m.hasScale = true;
        m.scaleX = (float)sx;
        m.scaleY = (float)sy;
    }

    static byte[] layout(SWF swf) throws Exception {
        var panel = (DefineSpriteTag)swf.getCharacterByClass(MAIN);
        var layers = new HashMap<Integer, PlaceObjectTypeTag>();
        var named = new HashMap<String, PlaceObjectTypeTag>();
        for (var tag : panel.getTags()) {
            if (tag instanceof PlaceObjectTypeTag obj) {
                layers.put(obj.getDepth(), obj);
                if (obj.getInstanceName() != null) named.put(obj.getInstanceName(), obj);
            }
        }
        if (panel.frameCount != 1 || layers.size() != 42 || named.get("c_0") != layers.get(79)
                || named.get("btngsa") != layers.get(139) || named.get("mctarget") != layers.get(33))
            throw new IllegalArgumentException("Unexpected upgrade dialog timeline");
        // This panel uses AlignType.NONE on the 960 x 560 stage. Keep the cell and font sizes.
        scale(layers.get(19), 47.5, 540.7, 1.933, -1.883); // frame
        scale(layers.get(24), 51, 58, 1.49, 3.03);
        scale(layers.get(27), 60, 59, 1.995, 2.05);
        scale(layers.get(29), -151, 59 - 198.85 * 2.95, 1, 2.95);
        place(layers.get(43), 0, -79); // title
        for (int depth : new int[]{30, 31, 54, 55, 56, 57, 58}) {
            var obj = layers.get(depth);
            place(obj, obj.getMatrix().translateX / 20.0 + 105, obj.getMatrix().translateY / 20.0 - 12);
        }
        place(layers.get(32), 642, 85);
        place(named.get("mctarget"), 719.5, 85);
        place(named.get("usenum"), 545, 89);
        place(named.get("cb"), 696, 223);
        place(named.get("btngsa"), 792, 301);
        place(named.get("btnok"), 632, 459);
        place(named.get("btncancel"), 778, 459);

        // Copy the two unmodified ten-column rows, including their level/name backplates.
        for (var entry : layers.entrySet()) {
            if (entry.getKey() >= 118) {
                entry.getValue().setDepth(entry.getKey() + 60);
                entry.getValue().setModified(true);
            }
        }
        int at = panel.getTags().indexOf(layers.get(118));
        for (int i = 0; i < PAGE; i++) {
            var slot = named.get("c_" + i);
            if (i >= 20) {
                slot = (PlaceObjectTypeTag)named.get("c_0").cloneTag();
                slot.setInstanceName("c_" + i);
                slot.setDepth(98 + i - 20);
                panel.addTag(at++, slot);
            }
            place(slot, 97.1 + i % 10 * 51.42, 87.3 + i / 10 * 78.25);
        }
        var bars = layers.get(118);
        bars.setDepth(140);
        place(bars, -151, -140);
        for (int i = 1; i <= 2; i++) {
            var copy = (PlaceObjectTypeTag)bars.cloneTag();
            copy.setDepth(bars.getDepth() + i);
            place(copy, -151, -140 + 156.5 * i);
            panel.addTag(at + i, copy);
        }
        return panel.getData();
    }

    static void field(Code code, ABC abc, InstanceInfo owner, String name) {
        code.op(GetLocal0);
        code.op(GetProperty, trait(abc, owner, name).name_index);
    }

    static void call(Code code, ABC abc, InstanceInfo owner, String name) {
        code.op(GetLocal0);
        code.op(CallPropVoid, trait(abc, owner, name).name_index, 0);
    }

    static int add(ABC abc, int index, String name, Code code) throws Exception {
        var item = abc.addMethod(index, name, false);
        abc.method_info.get(item.method_info).ret_type = abc.constants.getPublicQnameId("void", true);
        var body = abc.findBody(item.method_info);
        body.init_scope_depth = method(abc, abc.instance_info.get(index), "initFuns").init_scope_depth;
        body.max_scope_depth = body.init_scope_depth + 1;
        body.max_stack = 5;
        body.max_regs = 1;
        code.op(ReturnVoid);
        body.setCodeBytes(code.toByteArray());
        return item.name_index;
    }

    static void patch(ABC abc) throws Exception {
        var c = abc.constants;
        int main = abc.findClassByName(MAIN), combo = abc.findClassByName(COMBO);
        var panel = abc.instance_info.get(main);
        int helper = c.getQnameId("WxTraitMaterials", Namespace.KIND_PACKAGE, "aola.tools", true);
        expandPage(abc, main);

        var reset = new Code(0);
        reset.op(GetLocal0); reset.op(PushScope);
        field(reset, abc, abc.instance_info.get(combo), "goldFilter");
        reset.op(PushByte, 0);
        reset.op(CallPropVoid, c.getPublicQnameId("select", true), 1);
        int resetFilter = add(abc, combo, "wxResetFilter", reset);

        var choose = new Code(0);
        choose.op(GetLocal0); choose.op(PushScope);
        field(choose, abc, panel, "disposed");
        int disposed = choose.branch(IfTrue);
        field(choose, abc, panel, "eating");
        int busy = choose.branch(IfTrue);
        field(choose, abc, panel, "mcComboBox");
        choose.op(CallPropVoid, resetFilter, 0);
        choose.op(GetLocal0); choose.op(PushByte, 0);
        choose.op(SetProperty, trait(abc, panel, "canLevel").name_index);
        // This clears old selections and rebuilds the full list via the game's canFeed.
        call(choose, abc, panel, "updatePetcardsData");
        choose.op(GetLex, helper);
        for (String name : new String[]{"myAvailabilityPetcards", "currentUPC2", "selectedData", "btngSelectAll"})
            field(choose, abc, panel, name);
        choose.op(CallPropVoid, c.getPublicQnameId("choose", true), 4);
        for (String name : new String[]{"refreshViews", "refreshSelectedExp", "refreshButton"})
            call(choose, abc, panel, name);
        choose.land(busy);
        choose.land(disposed);
        int action = add(abc, main, "wxSelectMaterials", choose);

        var sync = new Code(0);
        sync.op(GetLex, helper);
        field(sync, abc, panel, "btngSelectAll");
        sync.op(GetLocal0); sync.op(GetProperty, action);
        field(sync, abc, panel, "selectedData");
        field(sync, abc, panel, "eating");
        sync.op(CallPropVoid, c.getPublicQnameId("sync", true), 4);
        var button = method(abc, panel, "refreshButton");
        insert(button, 2, sync);
        button.max_stack = Math.max(button.max_stack, 5);
    }

    public static void main(String[] args) throws Exception {
        try (var input = Files.newInputStream(Path.of(args[0]))) {
            var swf = new SWF(input, false);
            var tags = swf.getAbcList();
            if (tags.size() != 1) throw new IllegalArgumentException("Expected one trait panel ABC");
            var abc = tags.getFirst().getABC();
            try (var out = Files.newOutputStream(Path.of(args[1]))) { abc.saveToStream(out); }
            patch(abc);
            try (var out = Files.newOutputStream(Path.of(args[2]))) { abc.saveToStream(out); }
            Files.write(Path.of(args[2]).resolveSibling("panel.bin"), layout(swf));
        }
    }
}
