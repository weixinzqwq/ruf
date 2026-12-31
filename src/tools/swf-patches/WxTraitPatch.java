import java.nio.file.Files;
import java.nio.file.Path;
import com.jpexs.decompiler.flash.SWF;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.types.InstanceInfo;
import com.jpexs.decompiler.flash.abc.types.Namespace;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Keep the original filters, page drawing, confirmation and network methods.
final class WxTraitPatch extends PetTabSwitchPatch {
    static final String MAIN = "mmo.petcard2levelup.Petcard2LevelupMain";
    static final String COMBO = "mmo.petcard2levelup.component.ComboBox";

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
            var tags = new SWF(input, false).getAbcList();
            if (tags.size() != 1) throw new IllegalArgumentException("Expected one trait panel ABC");
            var abc = tags.getFirst().getABC();
            try (var out = Files.newOutputStream(Path.of(args[1]))) { abc.saveToStream(out); }
            patch(abc);
            try (var out = Files.newOutputStream(Path.of(args[2]))) { abc.saveToStream(out); }
        }
    }
}
