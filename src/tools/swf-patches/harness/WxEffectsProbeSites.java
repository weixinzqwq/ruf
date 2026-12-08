import java.io.ByteArrayOutputStream;
import java.nio.file.*;
import java.util.*;
import com.jpexs.decompiler.flash.SWF;
import com.jpexs.decompiler.flash.abc.ABC;
import com.jpexs.decompiler.flash.abc.avm2.AVM2Code;
import com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instruction;
import com.jpexs.decompiler.flash.abc.types.MethodBody;
import com.jpexs.decompiler.flash.abc.types.Multiname;
import com.jpexs.decompiler.flash.abc.types.Namespace;
import com.jpexs.decompiler.flash.abc.types.traits.TraitMethodGetterSetter;
import static com.jpexs.decompiler.flash.abc.avm2.instructions.AVM2Instructions.*;

// Lift the serialized production guard and its entire true branch. Only ABC-local
// constant-pool indices (public fixture fields stand in for private fields) and
// branch distances change. False falls through to the fixture's original body.
class WxEffectsProbeSites {
    static void lift(ABC game, ABC probe, String owner, String member, String flag, String target) throws Exception {
        var body = method(game, "mmo.petfightnew.common." + owner, member);
        var code = body.getCode();
        int helper = game.constants.getQnameId("WxBattleEffects", Namespace.KIND_PACKAGE, "aola.tools", false);
        var start = code.code.stream().filter(i -> i.definition.instructionCode == GetLex && i.operands[0] == helper)
                .findFirst().orElseThrow();
        int first = code.code.indexOf(start);
        int branch = first;
        while (code.code.get(branch).definition.instructionCode != IfFalse) branch++;
        var call = code.code.get(branch - 1);
        if (call.definition.instructionCode != CallProperty || call.operands[0] != game.constants.getPublicQnameId(flag, false))
            throw new IllegalArgumentException("Unexpected switch for " + target);
        int end = code.adr2pos(code.code.get(branch).getTargetAddress());
        copyRange(game, probe, code, first, end, "probe.GameEffects", target);
    }

    static MethodBody method(ABC abc, String owner, String target) {
        var cls = abc.instance_info.get(abc.findClassByName(owner));
        var method = (TraitMethodGetterSetter)cls.instance_traits.traits.stream().filter(t ->
                target.equals(abc.constants.getString(t.getName(abc).name_index))).findFirst().orElseThrow();
        return abc.findBody(method.method_info);
    }

    static void copyRange(ABC game, ABC probe, AVM2Code code, int first, int end,
                          String fixtureClass, String target) throws Exception {
        var added = new ArrayList<AVM2Instruction>();
        var offsets = new HashMap<Long,Integer>();
        int length = 0;
        for (var i : code.code.subList(first, end)) {
            int opcode = i.definition.instructionCode;
            int[] args = i.operands == null ? null : i.operands.clone();
            if (opcode == GetLex || opcode == GetProperty || opcode == CallProperty || opcode == CallPropVoid
                    || opcode == SetProperty || opcode == InitProperty) {
                var mn = game.constants.getMultiname(args[0]);
                if (opcode == GetProperty && mn.kind == Multiname.MULTINAMEL) {
                    // The model-change guard indexes the fixture's pet array dynamically.
                    int pub = probe.constants.getNamespaceId(Namespace.KIND_PACKAGE, "", 0, true);
                    int ns = probe.constants.getNamespaceSetId(new int[]{pub}, true);
                    args[0] = probe.constants.getMultinameId(Multiname.createMultinameL(false, ns), true);
                } else {
                    String name = game.constants.getString(mn.name_index);
                    args[0] = opcode == GetLex && mn.getNamespace(game.constants).kind != Namespace.KIND_PRIVATE
                            ? probe.constants.getQnameId(name, Namespace.KIND_PACKAGE,
                                    mn.getNamespace(game.constants).getName(game.constants).toRawString(), true)
                            : probe.constants.getPublicQnameId(name, true);
                }
            }
            var mapped = new AVM2Instruction(0, i.definition, args);
            offsets.put(i.getAddress(), length);
            length += mapped.getBytesLength();
            added.add(mapped);
        }
        offsets.put(code.code.get(end).getAddress(), length);
        var bytes = new ByteArrayOutputStream();
        for (int k = 0; k < added.size(); k++) {
            var mapped = added.get(k);
            if (mapped.isBranch() || mapped.isJump()) mapped.operands[0] = offsets.get(code.code.get(first + k).getTargetAddress())
                    - (bytes.size() + mapped.getBytesLength());
            bytes.writeBytes(mapped.getBytes());
        }
        var fixture = method(probe, fixtureClass, target);
        // ASC emits no pushscope for some trivial methods. The guard uses getlex.
        var out = new ByteArrayOutputStream();
        out.write(GetLocal0); out.write(PushScope); out.writeBytes(bytes.toByteArray());
        out.write(PopScope); out.writeBytes(fixture.getCodeBytes());
        fixture.max_stack = Math.max(fixture.max_stack, 5);
        fixture.max_scope_depth++;
        fixture.setCodeBytes(out.toByteArray());
        fixture.getCode().checkValidOffsets(fixture);
    }

    // Keep original verified branch targets and public class references. Only the
    // selected instance's private slots are represented by public test fields.
    static int beforeField(ABC game, AVM2Code code, String field) {
        for (int i = 1; i < code.code.size(); i++) {
            var op = code.code.get(i);
            if (op.definition.instructionCode == GetProperty &&
                    field.equals(game.constants.getString(game.constants.getMultiname(op.operands[0]).name_index)) &&
                    code.code.get(i - 1).definition.instructionCode == GetLocal0) {
                return i - 1;
            }
        }
        throw new IllegalStateException("Missing pet field " + field);
    }

    static int afterGuardReturn(AVM2Code code, int start) {
        for (int i = start; i < code.code.size() - 1; i++) {
            if (code.code.get(i).definition.instructionCode == ReturnVoid) return i + 1;
        }
        throw new IllegalStateException("Missing early return in retired loader guard");
    }

    static void cleanup(ABC game, ABC probe) throws Exception {
        String base = "mmo.petfightnew.common.", fixture = "probe.State";
        var dispose = method(game, base + "MCPetContainer", "dispose").getCode();
        copyRange(game, probe, dispose, beforeField(game, dispose, "_currentActionMovie"),
                beforeField(game, dispose, "talkable"), fixture, "release");

        String loader = base + "manager.GQKillBigMovieLoader";
        for (String[] pair : new String[][]{{"createCommonMovie", "common"}, {"parseBitmapMovie", "parse"}}) {
            var code = method(game, loader, pair[0]).getCode();
            var ops = code.code;
            // The native guard can follow closure setup and combine both
            // checks before one return. The older patch emits two returns.
            int start = beforeField(game, code, "_isDisposed");
            int end = afterGuardReturn(code, start);
            if (pair[1].equals("parse") && beforeField(game, code, "_domain") == end &&
                    ops.get(end + 2).isBranch() && ops.get(end + 3).definition.instructionCode == ReturnVoid)
                end += 4;
            copyRange(game, probe, code, start, end, fixture, pair[1]);
        }
        var sites = method(game, loader, "loadJumpTipsOnMovie").getCode().code.stream()
                .filter(i -> i.definition.instructionCode == NewFunction).toList();
        if (sites.size() != 2) throw new IllegalStateException("Expected both jump-tip callbacks");
        for (int i = 0; i < sites.size(); i++) {
            var code = game.findBody(sites.get(i).operands[0]).getCode();
            var ops = code.code;
            int end = afterGuardReturn(code, 0);
            if (ops.get(end).definition.instructionCode == GetLex && ops.get(end + 1).isBranch() &&
                    ops.get(end + 2).definition.instructionCode == ReturnVoid) end += 3;
            copyRange(game, probe, code, 0, end, fixture, i == 0 ? "success" : "failure");
        }

        String preload = base + "util.PreLoadAssetsUtil";
        var release = method(game, preload, "dispose").getCode();
        var tail = release.code.stream().filter(i -> i.definition.instructionCode == FindProperty)
                .findFirst().orElseThrow();
        copyRange(game, probe, release, 2, release.code.indexOf(tail), fixture, "releasePreload");
        var next = method(game, preload, "loadNext").getCode();
        var firstBranch = next.code.stream().filter(AVM2Instruction::isBranch).findFirst().orElseThrow();
        copyRange(game, probe, next, 2, next.adr2pos(firstBranch.getTargetAddress()), fixture, "resumePreload");
    }

    public static void main(String[] args) throws Exception {
        try (var input = Files.newInputStream(Path.of(args[0])); var mock = Files.newInputStream(Path.of(args[1]));
             var output = Files.newOutputStream(Path.of(args[2]))) {
            var game = new SWF(input, false).getAbcList().getLast().getABC();
            var probe = new SWF(mock, false).getAbcList().getFirst().getABC();
            if (args.length == 4 && args[3].equals("PetCleanupProbe")) {
                cleanup(game, probe);
            } else {
                lift(game, probe, "SkillResultMovieHandler", "showReallyHit", "damage", "hit");
                lift(game, probe, "SkillResultMovieHandler", "showIncMovie", "healing", "heal");
                lift(game, probe, "SkillResultMovieHandler", "showMultipleHit", "multiple", "multi");
                lift(game, probe, "MCPetContainer", "onResPrepared", "skipSwitch", "appear");
                lift(game, probe, "fightcontroller.SwitchPm", "showSwitchMc", "skipSwitch", "change");
                lift(game, probe, "fightcontroller.ChangePetView", "onPetChange", "skipSwitch", "onPetChange");
                lift(game, probe, "fightcontroller.ChangePetView", "onGotPet", "skipSwitch", "transform");
                lift(game, probe, "MCPetContainer", "onStartCriEff", "skip", "critical");
                lift(game, probe, "fightcontroller.UseSkill", "handleMovie", "skip", "skill");
                lift(game, probe, "fightcontroller.BattleNextTurn", "checkPlayMovie", "skip", "next");
                lift(game, probe, "fightcontroller.UseSkill", "getMuiltHitDecHpDelayFrame", "skip", "delay");
            }
            probe.saveToStream(output);
        }
    }
}
