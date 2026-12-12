import com.jpexs.decompiler.flash.SWF;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.avm2.AVM2Code;
import com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instruction;
import com.jpexs.decompiler.flash.abc.types.InstanceInfo;
import com.jpexs.decompiler.flash.abc.types.MethodBody;
import com.jpexs.decompiler.flash.abc.types.traits.Trait;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Only the reviewed methods are edited. Never replace a whole service or unload a shared domain.
final class PetLifecyclePatch extends PetTabSwitchPatch {
    static final String ICON = "mmo.interfaces.pet.peticon.";
    static final String WARE = "mmo.petwarehouse.panel.";
    static final String TIPS = "mmo.play.activity.gq.gqpetinfotips.GQPetInfoTips";
    static final String HANDLER = "mmo.play.activity.peticon.PetIconHandler";

    static void require(boolean ok, String expected) {
        if (!ok) throw new IllegalArgumentException("Unrecognized pet lifecycle layout: " + expected);
    }

    static int field(ABC abc, InstanceInfo cls, String name) {
        return trait(abc, cls, name).name_index;
    }

    static int pub(ABC abc, String name) {
        return abc.constants.getPublicQnameId(name, true);
    }

    static int reference(ABC abc, MethodBody body, int opcode, String target) {
        var refs = body.getCode().code.stream().filter(i -> i.definition.instructionCode == opcode
            && target.equals(name(abc, i))).map(i -> i.operands[0]).distinct().toList();
        require(refs.size() == 1, target);
        return refs.getFirst();
    }

    static void guard(MethodBody body, int property) {
        var code = new Code(0);
        code.op(GetLocal0); code.op(GetProperty, property);
        int active = code.branch(IfTrue);
        code.op(ReturnVoid);
        code.land(active);
        insert(body, 2, code);
    }

    static void icon(ABC abc, InstanceInfo cls) throws Exception {
        // stopLoad clears _isLoading before releasing loaders. A queued success may arrive later.
        guard(method(abc, cls, "onLoadSuc"), field(abc, cls, "_isLoading"));
        var dispose = method(abc, cls, "dispose");
        var avm = dispose.getCode();
        var ops = avm.code;
        int index = 18;
        require(ops.get(index - 1).definition.instructionCode == GetLocal0
            && ops.get(index).definition.instructionCode == GetProperty
            && ops.get(index).operands[0] == field(abc, cls, "_icon")
            && name(abc, ops.get(index + 3)).equals("REMOVED_FROM_STAGE")
            && name(abc, ops.get(index + 5)).equals("onRemoveFromStage"), "container listener");
        avm.removeInstruction(index, dispose); // receiver must be this, not this._icon
        avm.checkValidOffsets(dispose);
        dispose.setCode(avm);
    }

    static void movie(ABC abc, InstanceInfo cls) {
        var stop = method(abc, cls, "stopLoad");
        var success = method(abc, cls, "applyMainFileLoaded");
        int callback = reference(abc, success, GetProperty, "_onLoaded");
        guard(success, callback);
        guard(method(abc, cls, "loadDefault"), callback);
        var cancel = new Code(0);
        cancel.op(GetLocal0); cancel.op(PushNull); cancel.op(SetProperty, callback);
        // Remove only our own main-file callback. A second icon may be waiting on the same URL.
        cancel.op(GetLex, reference(abc, stop, GetProperty, "ResScheduler"));
        cancel.op(GetLocal0); cancel.op(PushByte, 0);
        cancel.op(CallProperty, field(abc, cls, "getFileRes"), 1);
        cancel.op(GetLocal0); cancel.op(GetProperty, field(abc, cls, "applyMainFileLoaded"));
        cancel.op(CallPropVoid, pub(abc, "cancel"), 2);
        cancel.op(GetLocal0); cancel.op(GetProperty, field(abc, cls, "_isOnlyOneFile"));
        int parts = cancel.branch(IfFalse);
        cancel.op(ReturnVoid);
        cancel.land(parts);
        insert(stop, 2, cancel);
    }

    static void bitmap(ABC abc, InstanceInfo cls, int index) throws Exception {
        // This loader owns a private flash.display.Loader. Use its existing cleanup for cancellation too.
        var cleanup = method(abc, cls, "disposeEventListener");
        reference(abc, cleanup, CallProperty, "unloadAndStop");
        var stop = abc.addMethod(index, "stopLoad", false);
        stop.kindFlags |= Trait.ATTR_Override;
        abc.method_info.get(stop.method_info).ret_type = abc.method_info.get(cleanup.method_info).ret_type;
        var body = abc.findBody(stop.method_info);
        body.init_scope_depth = cleanup.init_scope_depth;
        body.max_scope_depth = cleanup.max_scope_depth;
        body.max_regs = 1;
        body.max_stack = 1;
        var code = new Code(0);
        code.op(GetLocal0); code.op(PushScope);
        code.op(GetLocal0); code.op(CallPropVoid, field(abc, cls, "disposeEventListener"), 0);
        code.op(ReturnVoid);
        body.setCodeBytes(code.toByteArray());
        for (String event : List.of("onLoadedBitmap", "onIoError")) {
            var check = new Code(0);
            int loader = field(abc, cls, "loader");
            check.op(GetLocal0); check.op(GetProperty, loader);
            int gone = check.branch(IfFalse);
            check.op(GetLocal1); check.op(GetProperty, pub(abc, "currentTarget"));
            check.op(GetLocal0); check.op(GetProperty, loader);
            check.op(GetProperty, pub(abc, "contentLoaderInfo"));
            int current = check.branch(IfStrictEq);
            check.land(gone); check.op(ReturnVoid); check.land(current);
            insert(method(abc, cls, event), 2, check);
        }
    }

    static void tips(ABC abc, InstanceInfo cls) {
        int active = field(abc, cls, "_isInited");
        guard(method(abc, cls, "onGetPetInfo"), active);
        var release = new Code(0);
        release.op(GetLocal0); release.op(PushFalse); release.op(SetProperty, active);
        int host = field(abc, cls, "_container");
        // Some owners are sealed and have no ActPetTips. Never clear a newer binding.
        release.op(PushString, abc.constants.getStringId("ActPetTips", true));
        release.op(GetLocal0); release.op(GetProperty, host);
        release.op(In);
        int absent = release.branch(IfFalse);
        release.op(GetLocal0); release.op(GetProperty, host);
        release.op(GetProperty, pub(abc, "ActPetTips")); release.op(GetLocal0);
        int changed = release.branch(IfStrictNe);
        release.op(GetLocal0); release.op(GetProperty, host);
        release.op(PushNull); release.op(SetProperty, pub(abc, "ActPetTips"));
        release.land(changed); release.land(absent);
        insert(method(abc, cls, "dispose"), 2, release);
    }

    static void handler(ABC abc, InstanceInfo cls) {
        var release = new Code(0);
        release.op(GetLocal0); release.op(GetProperty, field(abc, cls, "_container"));
        var removed = method(abc, cls, "onRemovedListener");
        release.op(GetLex, reference(abc, removed, GetProperty, "Event"));
        release.op(GetProperty, pub(abc, "REMOVED_FROM_STAGE"));
        release.op(GetLocal0); release.op(GetProperty, field(abc, cls, "onRemovedListener"));
        release.op(CallPropVoid, pub(abc, "removeEventListener"), 2);
        insert(method(abc, cls, "dispose"), 2, release);
    }

    static void warehouse(ABC abc) {
        var panel = abc.instance_info.get(abc.findClassByName(WARE + "PetWareHousePanel"));
        var event = method(abc, panel, "onPetDetail");
        var accept = new Code(0);
        // The service may cache A after the user has already selected B. Only B can paint the UI.
        accept.op(GetLocal0); accept.op(GetProperty, field(abc, panel, "petList"));
        int closed = accept.branch(IfFalse);
        for (int i = 0; i < 2; i++) {
            accept.op(GetLocal0); accept.op(GetProperty, field(abc, panel, "petList"));
            accept.op(GetProperty, reference(abc, event, GetProperty, "nowPetWareCard"));
            if (i == 0) {
                int present = accept.branch(IfTrue);
                accept.land(closed); accept.op(ReturnVoid); accept.land(present);
            }
        }
        accept.op(GetProperty, pub(abc, "pmSView")); accept.op(GetProperty, pub(abc, "i"));
        accept.op(GetLocal1); accept.op(GetProperty, pub(abc, "params")); accept.op(GetProperty, pub(abc, "pmId"));
        int current = accept.branch(IfEq);
        accept.op(ReturnVoid); accept.land(current);
        insert(event, 2, accept);

        var list = abc.instance_info.get(abc.findClassByName(WARE + "inclusion.PetList"));
        var clear = method(abc, list, "disposeAndRemoveAllView");
        var end = clear.getCode().code.getLast();
        require(end.definition.instructionCode == ReturnVoid, "warehouse views");
        var drop = new Code(0);
        drop.op(GetLocal0); drop.op(GetProperty, field(abc, list, "views"));
        drop.op(PushByte, 0); drop.op(SetProperty, pub(abc, "length"));
        insert(clear, (int)end.getAddress(), drop);

        var detail = abc.instance_info.get(abc.findClassByName(WARE + "inclusion.PetDetail"));
        for (String fn : List.of("reset", "dispose")) {
            var cleanup = new Code(0);
            int icon = field(abc, detail, "_petIconHandler");
            cleanup.op(GetLocal0); cleanup.op(GetProperty, icon);
            int absent = cleanup.branch(IfFalse);
            cleanup.op(GetLocal0); cleanup.op(GetProperty, icon);
            cleanup.op(CallPropVoid, pub(abc, fn.equals("reset") ? "clearIcon" : "dispose"), 0);
            cleanup.land(absent);
            insert(method(abc, detail, fn), 2, cleanup);
        }
    }

    static void backpack(ABC abc) throws Exception {
        var map = abc.instance_info.get(abc.findClassByName("mmo.petpackage.data.PetDetailDataMap"));
        int snapshot = field(abc, map, "aolaReadDetailForDisplay");
        var cards = abc.instance_info.get(abc.findClassByName(INCLUSION + "PetCardList"));
        int detectIndex = abc.findClassByName(PACKAGE + "PetDetectInfo");
        var detect = abc.instance_info.get(detectIndex);
        // These two callbacks only read the packet. HKTipsPanel mutates its own lock state.
        readDisplaySnapshot(abc, method(abc, cards, "onPetDetailedCached"), snapshot);
        readDisplaySnapshot(abc, method(abc, detect, "onSelectedData"), snapshot);

        var base = abc.instance_info.get(abc.findClassByName(PACKAGE + "PetDetailBase"));
        for (var name : List.of("AstralSpirit", "Inscription", "PetCard2")) {
            var leaf = abc.instance_info.get(abc.findClassByName(PACKAGE + name));
            var body = method(abc, leaf, "dispose");
            require(leaf.super_index == base.name_index && body.getCode().code.stream().noneMatch(i ->
                i.definition.instructionCode == CallSuperVoid || i.definition.instructionCode == CallSuper), name);
            var code = new Code(0);
            code.op(GetLocal0); code.op(CallSuperVoid, field(abc, base, "dispose"), 0);
            insert(body, 2, code);
        }
        var bar = abc.instance_info.get(abc.findClassByName(INCLUSION + "PackageControlBar"));
        var release = method(abc, bar, "dispose");
        var unsubscribe = new Code(0);
        unsubscribe.op(GetLex, reference(abc, release, GetLex, "PetPackageEventDispatcher"));
        unsubscribe.op(GetProperty, pub(abc, "instance"));
        unsubscribe.op(GetLex, reference(abc, release, GetLex, "PetPackageEvent"));
        unsubscribe.op(GetProperty, pub(abc, "PET_INFO_TAB_CHANGED"));
        unsubscribe.op(GetLocal0); unsubscribe.op(GetProperty, field(abc, bar, "onChangeFirstTab"));
        unsubscribe.op(CallPropVoid, pub(abc, "removeEventListener"), 2);
        insert(release, 2, unsubscribe);

        int dirty = pub(abc, "aolaPendingDetailPaint");
        int visible = pub(abc, "visible");
        var hk = abc.instance_info.get(abc.findClassByName(INCLUSION + "HKTipsPanel"));
        var hkUpdate = method(abc, hk, "updatePanel");
        int hkListener = field(abc, hk, "onDetailUpdate");
        // onDetailUpdate already assigned _pbi. Keep only its latest value while hidden.
        var skip = new Code(hkListener);
        skip.op(GetLocal0); skip.op(GetProperty, field(abc, hk, "_firstTab"));
        skip.op(PushByte, 2); int tab = skip.branch(IfEq);
        skip.op(GetLocal0); skip.op(GetProperty, field(abc, hk, "_showPetCard"));
        int open = skip.branch(IfTrue);
        skip.mode(dirty, 1);
        skip.op(GetLocal0); skip.op(PushFalse); skip.op(SetProperty, visible); skip.op(ReturnVoid);
        skip.land(tab); skip.land(open); skip.mode(dirty, 0);
        insert(hkUpdate, 2, skip);
        var refresh = method(abc, hk, "refreshView");
        var flush = new Code(hkListener);
        flush.read(dirty); int clean = flush.branch(IfFalse);
        flush.op(GetLocal0); flush.op(GetProperty, visible);
        int hidden = flush.branch(IfFalse);
        flush.op(GetLocal0); flush.op(GetLocal0); flush.op(GetProperty, field(abc, hk, "_pbi"));
        flush.op(CallPropVoid, field(abc, hk, "updatePanel"), 1);
        flush.land(hidden); flush.land(clean);
        appendBeforeReturn(refresh, flush);

        // The detection pane can be hidden by its own back button or by its parent skill tab.
        int listener = field(abc, detect, "onSelectedData");
        int parent = pub(abc, "parent");
        var draw = method(abc, detect, "refreshView");
        var defer = new Code(listener);
        defer.op(GetLocal0); defer.op(GetProperty, visible);
        int folded = defer.branch(IfFalse);
        defer.op(GetLocal0); defer.op(GetProperty, parent);
        int standalone = defer.branch(IfFalse);
        defer.op(GetLocal0); defer.op(GetProperty, parent); defer.op(GetProperty, visible);
        int showing = defer.branch(IfTrue);
        defer.land(folded); defer.mode(dirty, 1); defer.op(ReturnVoid);
        defer.land(standalone); defer.land(showing); defer.mode(dirty, 0);
        insert(draw, 2, defer);
        var resume = abc.addMethod(detectIndex, "aolaFlushDetection", false);
        abc.method_info.get(resume.method_info).ret_type = abc.method_info.get(draw.method_info).ret_type;
        var body = abc.findBody(resume.method_info);
        body.init_scope_depth = draw.init_scope_depth;
        body.max_scope_depth = draw.max_scope_depth;
        body.max_stack = 1;
        body.max_regs = 1;
        var repaint = new Code(listener);
        repaint.op(GetLocal0); repaint.op(PushScope);
        repaint.read(dirty); int done = repaint.branch(IfFalse);
        repaint.op(GetLocal0); repaint.op(CallPropVoid, field(abc, detect, "refreshView"), 0);
        repaint.land(done); repaint.op(ReturnVoid);
        body.setCodeBytes(repaint.toByteArray());

        var skill = abc.instance_info.get(abc.findClassByName(PACKAGE + "PetDetailSkill"));
        int child = field(abc, skill, "mcdetect");
        var click = method(abc, skill, "onClick");
        var avm = click.getCode();
        var owners = avm.code.stream().filter(i -> i.definition.instructionCode == GetProperty && i.operands[0] == child).toList();
        require(owners.size() == 1, "detection button");
        int after = avm.code.indexOf(owners.getFirst()) + 3;
        require(avm.code.get(after - 2).definition.instructionCode == PushTrue
            && avm.code.get(after - 1).definition.instructionCode == SetProperty
            && name(abc, avm.code.get(after - 1)).equals("visible"), "detection show");
        for (var op : List.of(PetActiveTabSwitchPatch.op(GetLocal0), PetActiveTabSwitchPatch.op(GetProperty, child),
                PetActiveTabSwitchPatch.op(CallPropVoid, resume.name_index, 0))) avm.insertInstruction(after++, op, click);
        avm.checkValidOffsets(click);
        click.setCode(avm);
        var panel = abc.instance_info.get(abc.findClassByName(PetActiveTabSwitchPatch.PANEL));
        int skillView = field(abc, panel, "mcskill");
        var activate = new Code(0);
        activate.op(GetLocal0); activate.op(GetProperty, skillView); int missing = activate.branch(IfFalse);
        activate.op(GetLocal0); activate.op(GetProperty, skillView); activate.op(GetProperty, visible);
        int inactive = activate.branch(IfFalse);
        activate.op(GetLocal0); activate.op(GetProperty, skillView); activate.op(GetProperty, child);
        int absent = activate.branch(IfFalse);
        activate.op(GetLocal0); activate.op(GetProperty, skillView); activate.op(GetProperty, child);
        activate.op(CallPropVoid, resume.name_index, 0);
        activate.land(missing); activate.land(inactive); activate.land(absent);
        appendBeforeReturn(method(abc, panel, "setTabInfoVisible"), activate);
    }

    static void appendBeforeReturn(MethodBody body, Code code) {
        var last = body.getCode().code.getLast();
        require(last.definition.instructionCode == ReturnVoid, "expected return");
        insert(body, (int)last.getAddress(), code);
    }

    // One ABC in the warehouse, individual lazy ABCs in play and interfaces.
    public static void main(String[] args) throws Exception {
        var source = Path.of(args[0]);
        var dir = Path.of(args[1]);
        var classes = switch(args[2]) {
            case "interfaces" -> List.of(ICON + "PetIconContainer", ICON + "loader.PetIconLoader_Movie_New",
                    ICON + "loader.PetIconLoader_LargeBitmap");
            case "petwarehouse" -> List.of(WARE + "PetWareHousePanel");
            case "play" -> List.of(TIPS, HANDLER);
            default -> throw new IllegalArgumentException(args[2]);
        };
        try (var input = Files.newInputStream(source)) {
            var tags = new SWF(input, false).getAbcList();
            for (var owner : classes) {
                var matches = tags.stream().filter(tag -> tag.getABC().findClassByName(owner) >= 0).toList();
                require(matches.size() == 1, owner);
                var tag = matches.getFirst();
                var abc = tag.getABC();
                int index = abc.findClassByName(owner);
                var cls = abc.instance_info.get(index);
                var id = Integer.toString(tags.indexOf(tag));
                try (var out = Files.newOutputStream(dir.resolve(id + ".before"))) { abc.saveToStream(out); }
                switch (owner) {
                    case TIPS -> tips(abc, cls);
                    case HANDLER -> handler(abc, cls);
                    case ICON + "PetIconContainer" -> icon(abc, cls);
                    case ICON + "loader.PetIconLoader_Movie_New" -> movie(abc, cls);
                    case ICON + "loader.PetIconLoader_LargeBitmap" -> bitmap(abc, cls, index);
                    case WARE + "PetWareHousePanel" -> warehouse(abc);
                }
                try (var out = Files.newOutputStream(dir.resolve(id + ".after"))) { abc.saveToStream(out); }
                System.out.println(owner + " ABC " + id);
            }
        }
    }
}
