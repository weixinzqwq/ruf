import java.io.ByteArrayOutputStream;
import java.util.Arrays;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.avm2.AVM2Code;
import com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instruction;
import com.jpexs.decompiler.flash.abc.types.InstanceInfo;
import com.jpexs.decompiler.flash.abc.types.MethodBody;
import com.jpexs.decompiler.flash.abc.types.traits.Trait;
import com.jpexs.decompiler.flash.abc.types.traits.TraitMethodGetterSetter;
import com.jpexs.decompiler.flash.abc.types.traits.TraitSlotConst;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Opt in only leaf pages whose detail snapshots are consumed while showing.
// The existing updateUI/removeUI calls from setTabInfoVisible remain the source of visibility.
class PetTabSwitchPatch {
    static final String PACKAGE = "mmo.petpackage.panel.inclusion.petdetailinfo.";
    static final String INCLUSION = "mmo.petpackage.panel.inclusion.";
    private static final String[] FIELDS = {"mcskill", "mcsynthesis", "mcinfo", "mcsy", "mcjj", "mcqy",
        "mcay", "mcEntrySystem", "mcitem", "mclevel", "mcgenius", "mccharactor", "mcstudy", "mcpetcard",
        "mcpc2", "mcinscription", "mcastralspiritpanel", "mcgodcard", "mchk", "mctote", "mccrystalkey"};
    private static final String DATA_MAP = "mmo.petpackage.data.PetDetailDataMap";
    private static final String CURRENT_ID = "aolaCurrentDetailId";
    static final int ACTIVE = 1, HIDDEN = 2, DISPOSED = 3; // 0 is an unmanaged controller.

    static class Code extends ByteArrayOutputStream {
        void op(int opcode, int... args) {
            writeBytes(new AVM2Instruction(0, AVM2Code.instructionSet[opcode], args).getBytes());
        }
        final int listener;
        Code(int listener) { this.listener = listener; }
        // The private bound Function is already kept on this instance for add/removeEventListener.
        // Use its dynamic properties so compiled subclasses keep every original instance slot index.
        void receiver() { op(GetLocal0); op(GetProperty, listener); }
        void read(int property) { receiver(); op(GetProperty, property); }
        void readMode(int property) { read(property); op(ConvertI); } // absent on unmanaged classes
        void mode(int property, int value) { receiver(); op(PushByte, value); op(SetProperty, property); }
        // All new jumps are forward, within the prefix or to the old method.
        int branch(int opcode) { int pos = size(); op(opcode, 0); return pos; }
        void land(int pos) {
            int delta = size() - pos - 4;
            for (int i = 0; i < 3; i++) buf[pos + i + 1] = (byte)(delta >> (8 * i));
        }
    }

    static Trait trait(ABC abc, InstanceInfo owner, String name) {
        var matches = owner.instance_traits.traits.stream()
            .filter(t -> name.equals(abc.constants.getString(t.getName(abc).name_index))).toList();
        if (matches.size() != 1) throw new IllegalArgumentException("Unexpected trait: " + name);
        return matches.getFirst();
    }
    static MethodBody method(ABC abc, InstanceInfo owner, String name) {
        return abc.findBody(((TraitMethodGetterSetter)trait(abc, owner, name)).method_info);
    }
    static String name(ABC abc, AVM2Instruction instruction) {
        return abc.constants.getString(abc.constants.getMultiname(instruction.operands[0]).name_index);
    }
    static void insert(MethodBody body, int pos, Code insert) {
        byte[] old = body.getCodeBytes();
        if (body.exceptions.length != 0 || old[0] != (byte)GetLocal0 || old[1] != (byte)PushScope)
            throw new IllegalArgumentException("Unexpected scope or exception table in " + body.method_info);
        var result = new ByteArrayOutputStream();
        result.write(old, 0, pos);
        result.writeBytes(insert.toByteArray());
        result.write(old, pos, old.length - pos);
        body.max_stack = Math.max(body.max_stack, 3);
        body.setCodeBytes(result.toByteArray());
    }

    private static List<AVM2Instruction> subscription(ABC abc, MethodBody body, int listener, String operation) {
        var code = body.getCode().code;
        var calls = code.stream().filter(ins -> ins.definition.instructionCode == CallPropVoid
            && ins.operands[1] == 2 && name(abc, ins).equals(operation)).toList();
        var matches = calls.stream().map(code::indexOf).filter(pos -> pos >= 6
            && code.get(pos - 1).definition.instructionCode == GetProperty
            && code.get(pos - 1).operands[0] == listener).toList();
        if (matches.size() != 1) throw new IllegalArgumentException("Unexpected detail " + operation);
        var slice = code.subList(matches.getFirst() - 6, matches.getFirst() + 1);
        if (!Arrays.equals(slice.stream().mapToInt(ins -> ins.definition.instructionCode).toArray(),
                new int[]{GetLex, GetProperty, GetLex, GetProperty, GetLocal0, GetProperty, CallPropVoid})
                || !name(abc, slice.get(0)).equals("PetPackageEventDispatcher")
                || !name(abc, slice.get(1)).equals("instance")
                || !name(abc, slice.get(2)).equals("PetPackageEvent")
                || !name(abc, slice.get(3)).equals("PET_DETAIL_UPDATE"))
            throw new IllegalArgumentException("Unexpected detail subscription receiver");
        return slice;
    }

    private static int addCurrentId(ABC abc) throws Exception {
        int index = abc.findClassByName(DATA_MAP);
        var map = abc.instance_info.get(index);
        var current = trait(abc, map, "_currentPetId");
        var save = method(abc, map, "saveCurrentPet");
        if (save.getCode().code.stream().noneMatch(ins -> ins.definition.instructionCode == SetProperty
                && ins.operands[0] == current.name_index))
            throw new IllegalArgumentException("Missing selected detail identity");
        var method = abc.addMethod(index, CURRENT_ID, false);
        abc.method_info.get(method.method_info).ret_type = abc.constants.getPublicQnameId("int", false);
        var body = abc.findBody(method.method_info);
        body.init_scope_depth = save.init_scope_depth;
        body.max_scope_depth = save.max_scope_depth;
        body.max_stack = 1;
        body.max_regs = 1;
        var code = new Code(0);
        code.op(GetLocal0); code.op(PushScope);
        code.op(GetLocal0); code.op(GetProperty, current.name_index); code.op(ReturnValue);
        body.setCodeBytes(code.toByteArray());
        return method.name_index;
    }

    private static int addDisplaySnapshot(ABC abc) throws Exception {
        var c = abc.constants;
        int index = abc.findClassByName(DATA_MAP);
        var map = abc.instance_info.get(index);
        var read = method(abc, map, "getPetDetailInfo");
        var ops = read.getCode().code;
        var parseCalls = ops.stream().filter(ins -> ins.definition.instructionCode == CallPropVoid
            && ins.operands[1] == 1 && name(abc, ins).equals("parseInfo")).toList();
        int parseAt = parseCalls.size() == 1 ? ops.indexOf(parseCalls.getFirst()) : -1;
        int[] parser = {FindPropertyStrict, ConstructProp, Coerce, SetLocal3, GetLocal3, GetLocal2, CallPropVoid};
        if (parseAt < 6 || !Arrays.equals(parser, ops.subList(parseAt - 6, parseAt + 1).stream()
                                                .mapToInt(ins -> ins.definition.instructionCode).toArray()))
            throw new IllegalArgumentException("Unexpected detail parser");
        int detail = abc.method_info.get(read.method_info).ret_type;
        int pm = c.getPublicQnameId("pm", true);
        int snapshot = c.getPublicQnameId("aolaParsedDisplayDetail", true);
        var helper = abc.addMethod(index, "aolaReadDetailForDisplay", false);
        var signature = abc.method_info.get(helper.method_info);
        signature.param_types = new int[]{c.getPublicQnameId("Object", true)};
        signature.ret_type = detail;
        var body = abc.findBody(helper.method_info);
        body.init_scope_depth = read.init_scope_depth;
        body.max_scope_depth = read.max_scope_depth;
        body.max_stack = 3;
        body.max_regs = 4;
        var code = new Code(0);
        // params is a new local event object for each DataMap broadcast. The
        // read-only result is shared only within this payload's id/revision.
        code.op(GetLocal0); code.op(PushScope);
        code.op(GetLocal1); code.op(GetProperty, snapshot); code.op(Dup); code.op(PushUndefined);
        int cached = code.branch(IfStrictNe);
        code.op(Pop); code.op(GetLocal1); code.op(GetProperty, pm); code.op(SetLocal2);
        code.op(GetLocal2); int hasPacket = code.branch(IfTrue);
        code.op(GetLocal0); code.op(GetLocal1); code.op(GetProperty, c.getPublicQnameId("id", true));
        code.op(CallProperty, trait(abc, map, "getPetDetailInfo").name_index, 1); code.op(SetLocal3);
        int save = code.branch(Jump);
        code.land(hasPacket);
        for (int i = parseAt - 6; i <= parseAt; i++) code.writeBytes(ops.get(i).getBytes());
        code.land(save);
        code.op(GetLocal1); code.op(GetLocal3); code.op(SetProperty, snapshot);
        code.op(GetLocal3);
        code.land(cached); code.op(Coerce, detail); code.op(ReturnValue);
        body.setCodeBytes(code.toByteArray());
        return helper.name_index;
    }

    private static void readDisplaySnapshot(ABC abc, MethodBody body, int helper) throws Exception {
        var code = body.getCode();
        var calls = code.code.stream().filter(ins -> ins.definition.instructionCode == CallProperty
            && ins.operands[1] == 1 && name(abc, ins).equals("getPetDetailInfo")).toList();
        if (calls.size() != 1) throw new IllegalArgumentException("Expected one read-only detail lookup");
        var call = calls.getFirst();
        int pos = code.code.indexOf(call);
        if (pos < 3 || code.code.get(pos - 3).definition.instructionCode != GetLocal1
                || code.code.get(pos - 2).definition.instructionCode != GetProperty
                || !name(abc, code.code.get(pos - 2)).equals("params")
                || code.code.get(pos - 1).definition.instructionCode != GetProperty
                || !name(abc, code.code.get(pos - 1)).equals("id"))
            throw new IllegalArgumentException("Unexpected read-only detail identity");
        code.replaceInstruction(pos, new AVM2Instruction(0, AVM2Code.instructionSet[CallProperty],
                                                            new int[]{helper, 1}), body);
        code.removeInstruction(pos - 1, body);
        code.checkValidOffsets(body);
        body.setCode(code);
    }

    private static void deduplicateDetailCallbacks(ABC abc) throws Exception {
        var c = abc.constants;
        for (String owner : List.of("PetCardList", "GodCardList")) {
            var cls = abc.instance_info.get(abc.findClassByName(INCLUSION + owner));
            var body = method(abc, cls, "onPetDetailedCached");
            var code = body.getCode();
            var calls = code.code.stream().filter(ins -> ins.definition.instructionCode == CallProperty
                && ins.operands[1] == 1 && name(abc, ins).equals("getPetDetailInfo")).toList();
            if (calls.size() != 2) throw new IllegalArgumentException("Missing duplicate " + owner + " lookup");
            int second = code.code.indexOf(calls.getLast());
            int start = second - 10, end = second + 3;
            int[] expected = {GetLex, GetProperty, GetLocal2, GetProperty, CallProperty, IfFalse,
                GetLex, GetProperty, GetLocal2, GetProperty, CallProperty, Coerce, SetLocal2};
            if (start < 0 || end >= code.code.size()
                    || !Arrays.equals(expected, code.code.subList(start, end).stream()
                        .mapToInt(ins -> ins.definition.instructionCode).toArray())
                    || !name(abc, code.code.get(start + 4)).equals("checkCache")
                    || !name(abc, code.code.get(second - 1)).equals("id"))
                throw new IllegalArgumentException("Unexpected duplicate " + owner + " detail lookup");
            for (int i = end - 1; i >= start; i--) code.removeInstruction(i, body);
            code.checkValidOffsets(body);
            body.setCode(code);
        }

        int snapshot = addDisplaySnapshot(abc);
        var bar = abc.instance_info.get(abc.findClassByName(INCLUSION + "PackageControlBar"));
        var godCard = abc.instance_info.get(abc.findClassByName(INCLUSION + "GodCardList"));
        readDisplaySnapshot(abc, method(abc, bar, "onSelectedData"), snapshot);
        readDisplaySnapshot(abc, method(abc, godCard, "onPetDetailedCached"), snapshot);

        var detect = abc.instance_info.get(abc.findClassByName(PACKAGE + "PetDetectInfo"));
        var canonical = method(abc, detect, "onSelectedData");
        var response = method(abc, detect, "onViewSinglePM");
        int listener = trait(abc, detect, "onSelectedData").name_index;
        int params = c.getPublicQnameId("params", false);
        int raw = c.getPublicQnameId("pm", true);
        int previous = c.getPublicQnameId("aolaRenderedDetailPacket", true);
        var record = new Code(listener);
        record.receiver(); record.op(GetLocal1); record.op(GetProperty, params); record.op(GetProperty, raw);
        record.op(SetProperty, previous);
        byte[] old = canonical.getCodeBytes();
        if ((old[old.length - 1] & 0xff) != ReturnVoid || canonical.getCode().code.stream().anyMatch(ins -> ins.isBranch() || ins.isJump()))
            throw new IllegalArgumentException("Unexpected canonical detection callback");
        insert(canonical, old.length - 1, record);

        // Skip only the identical raw response after the canonical local
        // detail callback painted it, in case the service event order changes.
        var skip = new Code(listener);
        skip.read(previous); skip.op(Dup); int packet = skip.branch(IfTrue);
        skip.op(Pop); int unmarked = skip.branch(Jump);
        skip.land(packet);
        skip.op(GetLocal1); skip.op(GetProperty, params); skip.op(GetProperty, raw);
        int different = skip.branch(IfStrictNe);
        skip.receiver(); skip.op(PushNull); skip.op(SetProperty, previous);
        skip.op(ReturnVoid);
        skip.land(different); skip.land(unmarked);
        insert(response, 2, skip);
    }

    static void apply(ABC abc) throws Exception {
        var c = abc.constants;
        var base = abc.instance_info.get(abc.findClassByName(PACKAGE + "PetDetailBase"));
        var panel = abc.instance_info.get(abc.findClassByName("mmo.petpackage.panel.PetPackagePanel"));
        var show = method(abc, panel, "setTabInfoVisible").getCode().code;
        var buildTabs = method(abc, panel, "initPars").getCode().code;
        var constructors = new ArrayList<MethodBody>();
        for (String name : FIELDS) {
            var field = (TraitSlotConst)trait(abc, panel, name);
            var type = c.getMultiname(field.type_index);
            String className = type.getNameWithNamespace(Set.of(), abc, c, true).toRawString();
            var leaf = abc.instance_info.get(abc.findClassByName(className));
            if (!className.startsWith(PACKAGE) || leaf.super_index != base.name_index
                    || leaf.instance_traits.traits.stream().anyMatch(t -> List.of("updateUI", "removeUI", "onPetDetailedCached")
                        .contains(c.getString(t.getName(abc).name_index)))
                    || buildTabs.stream().noneMatch(op -> op.definition.instructionCode == GetProperty && op.operands[0] == field.name_index))
                throw new IllegalArgumentException("Unexpected tab owner " + name);
            var ctor = abc.findBody(leaf.iinit_index);
            var ops = ctor.getCode().code;
            if (ops.getLast().definition.instructionCode != ReturnVoid ||
                ops.stream().filter(op -> op.definition.instructionCode == ConstructSuper).count() != 1 ||
                ops.stream().anyMatch(op -> op.isBranch() || op.isJump()))
                throw new IllegalArgumentException("Unexpected tab constructor " + className);
            constructors.add(ctor);
        }
        for (String name : new String[]{"updateUI", "removeUI"}) {
            if (show.stream().noneMatch(op -> op.definition.instructionCode == CallPropVoid &&
                name.equals(c.getString(c.getMultiname(op.operands[0]).name_index))))
                throw new IllegalArgumentException("Missing tab lifecycle " + name);
        }
        var event = method(abc, base, "onPetDetailedCached");
        var ops = event.getCode().code;
        var eventOps = new int[]{GetLocal0, PushScope, GetLocal0, GetLex, GetProperty, GetLocal1,
            GetProperty, GetProperty, CallProperty, SetProperty, GetLocal0, CallPropVoid, ReturnVoid};
        if (!Arrays.equals(eventOps, ops.stream().mapToInt(op -> op.definition.instructionCode).toArray()) ||
            !c.getString(c.getMultiname(ops.get(8).operands[0]).name_index).equals("getPetDetailInfo"))
            throw new IllegalArgumentException("Unexpected detail lookup body");
        var remove = method(abc, base, "removeUI");
        if (!Arrays.equals(remove.getCodeBytes(), new byte[]{(byte)GetLocal0, (byte)PushScope, (byte)ReturnVoid}))
            throw new IllegalArgumentException("removeUI has its own cleanup");
        int listener = trait(abc, base, "onPetDetailedCached").name_index;
        var dispose = method(abc, base, "dispose");
        var subscribe = subscription(abc, abc.findBody(base.iinit_index), listener, "addEventListener");
        var unsubscribe = subscription(abc, dispose, listener, "removeEventListener");
        if (c.getStringId("aolaDetailTabMode", false) > 0 || c.getStringId(CURRENT_ID, false) > 0)
            throw new IllegalArgumentException("Detail tab fields already exist");
        int mode = c.getPublicQnameId("aolaDetailTabMode", true);
        int currentId = addCurrentId(abc);
        for (var ctor : constructors) {
            var optIn = new Code(listener);
            optIn.mode(mode, ACTIVE);
            insert(ctor, ctor.getCodeBytes().length - 1, optIn);
        }

        var hide = new Code(listener);
        hide.readMode(mode); hide.op(PushByte, ACTIVE); int keep = hide.branch(IfNe);
        hide.mode(mode, HIDDEN);
        for (var instruction : unsubscribe) hide.writeBytes(instruction.getBytes());
        hide.land(keep);
        insert(remove, 2, hide);

        // An event already dispatched may still hold its original snapshot of listeners.
        var guard = new Code(listener);
        guard.readMode(mode); guard.op(PushByte, HIDDEN); int active = guard.branch(IfLt);
        guard.op(ReturnVoid); guard.land(active);
        insert(event, 2, guard);

        var resume = new Code(listener);
        resume.readMode(mode); resume.op(PushByte, DISPOSED); int notDisposed = resume.branch(IfNe);
        resume.op(ReturnVoid); resume.land(notDisposed);
        resume.readMode(mode); resume.op(PushByte, HIDDEN); int ordinary = resume.branch(IfNe);
        resume.mode(mode, ACTIVE);
        for (var instruction : subscribe) resume.writeBytes(instruction.getBytes());
        // Use the current identity from the same cache that dispatched detail events.
        // A newly selected pet without a response must never display the old pet.
        for (int i = 2; i <= 4; i++) resume.writeBytes(ops.get(i).getBytes()); // this, map.instance
        resume.op(Dup); resume.op(CallProperty, currentId, 0);
        resume.writeBytes(ops.get(8).getBytes()); resume.writeBytes(ops.get(9).getBytes());
        resume.land(ordinary);
        insert(method(abc, base, "updateUI"), 2, resume);

        // Async initialization still marks canUpdateUI and installs its resources.
        // A callback completing after hide/dispose must not paint the obsolete view.
        insert(method(abc, base, "tryRefreshUI"), 2, guard);

        var finish = new Code(listener);
        finish.readMode(mode); int unmanaged = finish.branch(IfFalse);
        finish.mode(mode, DISPOSED); finish.land(unmanaged);
        insert(dispose, 2, finish);

        deduplicateDetailCallbacks(abc);
    }
}
