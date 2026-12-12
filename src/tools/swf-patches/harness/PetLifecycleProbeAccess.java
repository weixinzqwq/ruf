import java.nio.file.*;
import java.util.*;
import com.jpexs.decompiler.flash.SWF;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.types.*;
import com.jpexs.decompiler.flash.abc.types.traits.*;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Keep the emitted guards and their actual branches. Replace only the downstream full game
// renderer and the constructors that require an initialized scene, services or socket.
class PetLifecycleProbeAccess extends PetTabSwitchPatch {
    static final String PRESET = "mmo.pet.totebag.item.ToteBag_PresetListContainer";
    static final String TIP = "mmo.pet.totebag.item.ToteBag_LineUpTipsView";
    static void countDraw(ABC abc, MethodBody body, int start) {
        var code = new Code(0);
        for (var ins : body.getCode().code.subList(0, start)) code.writeBytes(ins.getBytes());
        code.op(GetLocal0); code.op(GetLocal0); code.op(GetProperty, abc.constants.getPublicQnameId("x", true));
        code.op(Increment); code.op(SetProperty, abc.constants.getPublicQnameId("x", true));
        code.op(ReturnVoid);
        body.setCodeBytes(code.toByteArray());
    }
    static void isolate(ABC abc, String name, String... keep) {
        int index = abc.findClassByName(name);
        var cls = abc.instance_info.get(index);
        cls.interfaces = new int[0];
        int ns = abc.constants.getNamespaceId(Namespace.KIND_PACKAGE, "", 0, true);
        abc.findBody(cls.iinit_index).setCodeBytes(new byte[]{(byte)GetLocal0,(byte)PushScope,(byte)GetLocal0,
            (byte)ConstructSuper,0,(byte)ReturnVoid});
        abc.findBody(abc.class_info.get(index).cinit_index).setCodeBytes(new byte[]{(byte)ReturnVoid});
        abc.method_info.get(cls.iinit_index).param_types = new int[0];
        abc.method_info.get(cls.iinit_index).flags = 0;
        cls.instance_traits.traits.removeIf(t -> !List.of(keep).contains(abc.constants.getString(t.getName(abc).name_index)));
        for (var t : cls.instance_traits.traits) {
            t.getName(abc).namespace_index = ns;
            if (t instanceof TraitSlotConst slot) slot.type_index = 0;
            if (t instanceof TraitMethodGetterSetter method)
                Arrays.fill(abc.method_info.get(method.method_info).param_types, 0);
        }
        if (name.equals(PRESET)) {
            // Call the stub stage unsubscriber. Keep the real dispose and response guards.
            var cleanup = new Code(0);
            cleanup.op(GetLocal0); cleanup.op(PushScope); cleanup.op(GetLocal0);
            cleanup.op(CallSuperVoid, abc.constants.getPublicQnameId("removeListeners", true), 0);
            cleanup.op(ReturnVoid);
            method(abc, cls, "removeListeners").setCodeBytes(cleanup.toByteArray());
        } else if (name.equals(TIP)) {
            return;
        } else if (name.endsWith("PetIconContainer")) {
            // Stop after the real registration/removal pair. No art or frame listeners are needed.
            for (var key : List.of("onLoadSuc", "dispose")) {
                var body = method(abc, cls, key);
                var ops = body.getCode().code;
                var call = key.equals("dispose") ? "removeEventListener" : "addEventListener";
                int cut = ops.indexOf(ops.stream().filter(i -> i.definition.instructionCode == CallProperty
                    && call.equals(name(abc, i))).findFirst().orElseThrow()) + 2;
                var prefix = new Code(0);
                for (var op : ops.subList(0, cut)) prefix.writeBytes(op.getBytes());
                prefix.op(ReturnVoid); body.setCodeBytes(prefix.toByteArray());
            }
        } else if (name.endsWith("PetWareHousePanel")) {
            var event = method(abc, cls, "onPetDetail");
            var ops = event.getCode().code;
            int at = ops.indexOf(ops.stream().filter(i -> i.definition.instructionCode == GetLex
                && name(abc, i).equals("PetWareHouseTempData")).findFirst().orElseThrow()) - 1;
            countDraw(abc, event, at);
        } else {
            var draw = method(abc, cls, name.endsWith("HKTipsPanel") ? "updatePanel" : "refreshView");
            var ops = draw.getCode().code;
            int at = ops.indexOf(ops.stream().filter(i -> i.definition.instructionCode == SetProperty
                && name(abc, i).equals("aolaPendingDetailPaint")).reduce((u, v) -> v).orElseThrow()) + 1;
            countDraw(abc, draw, at);
        }
    }
    public static void main(String[] args) throws Exception {
        var root = Path.of(args[0]);
        var files = List.of("interfaces", "play", "petwarehouse", "backpack", "totebag_code");
        for (int i = 0; i < files.size(); i++) try (var input = Files.newInputStream(Path.of(args[i+1]))) {
            var tags = new SWF(input, false).getAbcList();
            for (var tag : tags) {
                var abc = tag.getABC();
                if (abc.findClassByName(PRESET) >= 0) {
                    isolate(abc, PRESET, "dispose", "_LineUpTipsView", "_toteInfo", "_refreshFunc",
                            "removeListeners", "onGetLineUpInfo");
                    isolate(abc, TIP, "_mcHolder", "onGetIconRes");
                } else if (abc.findClassByName(INCLUSION + "HKTipsPanel") >= 0) {
                    isolate(abc, INCLUSION + "HKTipsPanel", "onDetailUpdate","refreshView","updatePanel","_firstTab","_showPetCard","_pbi");
                    isolate(abc, PACKAGE + "PetDetectInfo", "onSelectedData","refreshView","aolaFlushDetection");
                } else if (abc.findClassByName("mmo.petwarehouse.panel.PetWareHousePanel") >= 0) {
                    isolate(abc, "mmo.petwarehouse.panel.PetWareHousePanel", "petList", "onPetDetail");
                } else {
                    String base = "mmo.interfaces.pet.peticon.loader.PetIconLoader";
                    if (abc.findClassByName("mmo.interfaces.pet.peticon.PetIconContainer") >= 0) {
                        isolate(abc, "mmo.interfaces.pet.peticon.PetIconContainer", "onLoadSuc", "_isLoading", "_icon",
                            "onRemoveFromStage", "stopLoad", "dispose", "_iconLoader", "_afterIconLoader", "_actionViewLoaderList");
                    } else if (abc.findClassByName(base + "_LargeBitmap") >= 0) {
                        var cls = abc.instance_info.get(abc.findClassByName(base + "_LargeBitmap"));
                        for (var member : List.of("loader", "onIoError", "onLoadedBitmap"))
                            trait(abc, cls, member).getName(abc).namespace_index =
                                abc.constants.getNamespaceId(Namespace.KIND_PACKAGE, "", 0, true);
                    } else if (abc.findClassByName(base + "Base") < 0 && abc.findClassByName(base + "_Movie_New") < 0
                            && abc.findClassByName("mmo.play.activity.peticon.PetIconHandler") < 0
                            && abc.findClassByName("mmo.play.activity.gq.gqpetinfotips.GQPetInfoTips") < 0)
                        continue;
                }
                if (i >= 2) {
                    var keep = i == 4 ? List.of(abc.findClassByName(PRESET), abc.findClassByName(TIP))
                        : i == 2 ? List.of(abc.findClassByName("mmo.petwarehouse.panel.PetWareHousePanel"))
                        : List.of(abc.findClassByName(INCLUSION + "HKTipsPanel"), abc.findClassByName(PACKAGE + "PetDetectInfo"));
                    abc.script_info.removeIf(s -> s.traits.traits.stream().noneMatch(
                        t -> t instanceof TraitClass def && keep.contains(def.class_info)));
                    for (var script : abc.script_info) {
                        var def = (TraitClass)script.traits.traits.getFirst();
                        int old = def.class_info;
                        def.class_info = keep.indexOf(old);
                        var init = abc.findBody(script.init_index);
                        var code = init.getCode();
                        for (var ins : code.code)
                            if (ins.definition.instructionCode == NewClass && ins.operands[0] == old)
                                ins.operands[0] = def.class_info;
                        init.setCode(code);
                    }
                    var classes = keep.stream().map(abc.class_info::get).toList();
                    var instances = keep.stream().map(abc.instance_info::get).toList();
                    abc.instance_info.clear(); abc.instance_info.addAll(instances);
                    abc.class_info.clear(); abc.class_info.addAll(classes);
                }
                try (var out = Files.newOutputStream(root.resolve(files.get(i) + "-" + tags.indexOf(tag) + ".abc"))) {
                    abc.saveToStream(out);
                }
            }
        }
    }
}
