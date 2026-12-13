//! Special handling for AVM2 orphan objects

use crate::context::UpdateContext;
use crate::display_object::{DisplayObject, DisplayObjectWeak, TDisplayObject, TDisplayObjectContainer};
use crate::frame_lifecycle::FramePhase;
use crate::frame_profile::OrdinaryOrphanStats;
use gc_arena::{Collect, Mutation};
use std::rc::Rc;
use std::sync::OnceLock;

pub(crate) fn ordinary_orphan_mode() -> &'static str {
    static MODE: OnceLock<&str> = OnceLock::new();
    MODE.get_or_init(|| match std::env::var("AOLA_ORDINARY_ORPHANS").as_deref() {
        Ok("battle") => "battle",
        Ok("1") => "all",
        _ => "off",
    })
}

pub(crate) fn ordinary_branch_prune_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("AOLA_ORDINARY_BRANCH_PRUNE").as_deref() == Ok("1"))
}

/// The list of 'orphan' objects - these objects have no parent,
/// so we need to manually run their frames in `run_all_phases_avm2` to match
/// Flash's behavior. Clips are added to this list with `add_orphan_movie`.
/// and are removed automatically by `cleanup_dead_orphans`.
///
/// We store `DisplayObjectWeak`, since we don't want to keep these objects
/// alive if they would otherwise be garbage-collected. The movie will
/// stop ticking whenever garbage collection runs if there are no more
/// strong references around (this matches Flash's behavior).
#[derive(Collect)]
#[collect(no_drop)]
pub struct OrphanManager<'gc> {
    orphans: Rc<Vec<DisplayObjectWeak<'gc>>>,
    // Membership only. Keep the weak list as the single source of traversal order.
    #[collect(require_static)]
    registered: std::collections::HashSet<usize>,
}

impl<'gc> OrphanManager<'gc> {
    pub fn slots(&self) -> usize { self.orphans.len() }

    pub(crate) fn weak_slots(&self) -> &[DisplayObjectWeak<'gc>] { &self.orphans }

    /// Adds a `MovieClip` to the orphan list. In AVM2, movies advance their
    /// frames even when they are not on a display list. Unfortunately,
    /// multiple SWFS rely on this behavior, so we need to match Flash's
    /// behavior. This should not be called manually - `movie_clip` will
    /// call it when necessary.
    pub fn add_orphan_obj(&mut self, dobj: DisplayObject<'gc>) {
        // Note: comparing pointers is correct because GcWeak keeps its allocation alive,
        // so the pointers can't overlap by accident.
        if self.registered.insert(dobj.as_ptr() as usize) {
            Rc::make_mut(&mut self.orphans).push(dobj.downgrade());
        }
    }

    pub fn each_orphan_obj<const INNER_GOTO: bool>(
        context: &mut UpdateContext<'gc>,
        mut f: impl FnMut(DisplayObject<'gc>, &mut UpdateContext<'gc>),
    ) {
        // Clone the Rc before iterating over it. Any modifications must go through
        // `Rc::make_mut` in `orphan_objects_mut`, which will leave this `Rc` unmodified.
        // This ensures that any orphan additions/removals done by `f` will not affect
        // the iteration in this method.
        let orphan_objs: Rc<_> = context.orphan_manager.orphans.clone();
        context.tick_profile.goto.count(crate::goto_profile::Counter::OrphanVisits, orphan_objs.len() as u64);

        let profiling = context.frame_profile.is_active();
        let phase = *context.frame_phase;
        let ordinary = !INNER_GOTO && match ordinary_orphan_mode() {
            "battle" => context.battle_maintenance.is_active(),
            "all" => true,
            _ => false,
        };
        let ordinary_stats = if !INNER_GOTO && profiling {
            OrdinaryOrphanStats::phase_index(phase)
        } else {
            None
        };
        let prune_branches = ordinary && ordinary_branch_prune_enabled();
        let previous_scope = context.frame_profile.replace_ordinary_orphan_script_scope(
            !INNER_GOTO && profiling && phase == FramePhase::FrameScripts,
        );
        let mut sample = (!INNER_GOTO && phase == FramePhase::Enter
            && context.frame_profile.ordinary_sample_requested.replace(false)).then(|| {
            crate::orphan_census::OrdinaryRootSample::new(
                orphan_objs.len(), context.frame_profile.stats.started_frames, context.battle_maintenance.is_active(),
            )
        });
        let goto_idle = INNER_GOTO && crate::goto_profile::goto_orphan_idle_enabled();
        let sleep = crate::aoqi_work::mode().sleep;
        // Ordinary Enter and pruned Construct build proofs on the way back up.
        // Avoid a second recursive walk of a mixed tree before dispatch.
        let root_sleeping = |object: DisplayObject<'gc>| {
            if INNER_GOTO || (!ordinary && phase == FramePhase::Enter) {
                sleeping_subtree(object)
            } else {
                object.base().timeline_quiet()
            }
        };
        let reset_rejected = !INNER_GOTO && phase == FramePhase::Enter
            && (ordinary || crate::goto_profile::goto_orphan_idle_enabled());
        if profiling { context.frame_profile.stats.orphan_visits += orphan_objs.len() as u64; }
        for (index, orphan) in orphan_objs.iter().enumerate() {
            let object = valid_orphan(*orphan, context.gc());
            if let Some(sample) = &mut sample { sample.observe(index, object, context.library); }
            if let Some(dobj) = object {
                if reset_rejected { dobj.base().set_goto_orphan_rejected(false); }
                if goto_idle && goto_idle_root(dobj, true) {
                    context.tick_profile.goto.count(crate::goto_profile::Counter::OrphanGotoIdleSkipped, 1);
                    if profiling { context.frame_profile.stats.orphan_goto_idle_skipped += 1; }
                } else if sleep && root_sleeping(dobj) {
                    context.tick_profile.goto.count(crate::goto_profile::Counter::OrphanSleepSkipped, 1);
                    if let Some(i) = ordinary_stats { context.frame_profile.stats.ordinary_orphans[i].sleeping_roots += 1; }
                    if profiling { context.frame_profile.stats.orphan_sleep_skipped += 1; }
                    crate::aoqi_work::SLEEP_SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                } else if ordinary && matches!(phase, FramePhase::Construct | FramePhase::FrameScripts)
                    && goto_idle_root(dobj, !prune_branches)
                {
                    // Enter already advanced the timelines and placed children.
                    if let Some(i) = ordinary_stats { context.frame_profile.stats.ordinary_orphans[i].scriptless_roots += 1; }
                } else {
                    context.tick_profile.goto.count(crate::goto_profile::Counter::OrphanExecuted, 1);
                    if profiling { context.frame_profile.stats.orphan_executed += 1; }
                    if let Some(i) = ordinary_stats { context.frame_profile.stats.ordinary_orphans[i].dispatched_roots += 1; }
                    if ordinary && phase == FramePhase::Enter {
                        enter_ordinary_orphan(dobj, context);
                    } else if prune_branches && phase == FramePhase::Construct {
                        crate::display_object::MovieClip::walk_ordinary_orphan::<false>(dobj, None, context);
                    } else if prune_branches && phase == FramePhase::FrameScripts {
                        crate::display_object::MovieClip::walk_ordinary_orphan::<true>(dobj, None, context);
                    } else {
                        f(dobj, context);
                    }
                }
            } else {
                if let Some(i) = ordinary_stats { context.frame_profile.stats.ordinary_orphans[i].invalid_roots += 1; }
                context.tick_profile.goto.count(crate::goto_profile::Counter::OrphanInvalid, 1);
                if profiling { context.frame_profile.stats.orphan_invalid += 1; }
            }
        }
        context.frame_profile.replace_ordinary_orphan_script_scope(previous_scope);
        if let Some(sample) = sample { context.frame_profile.ordinary_sample.replace(Some(sample.finish())); }
    }

    /// Called at the end of `run_all_phases_avm2` - removes any movies
    /// that have been garbage collected, or are no longer orphans
    /// (they've since acquired a parent).
    pub fn cleanup_dead_orphans(&mut self, mc: &Mutation<'gc>) {
        Rc::make_mut(&mut self.orphans).retain(|d| {
            let keep = if let Some(dobj) = valid_orphan(*d, mc) {
                // All clips that become orphaned (have their parent removed, or start out with no parent)
                // get added to the orphan list. However, there's a distinction between clips
                // that are removed from a RemoveObject tag, and clips that are removed from ActionScript.
                //
                // Clips removed from a RemoveObject tag only stay on the orphan list until the end
                // of the frame - this lets them run a framescript (with 'this.parent == null')
                // before they're removed. After that, they're removed from the orphan list,
                // and will not be run in any way.
                //
                // Clips removed from ActionScript stay on the orphan list, and will be run
                // indefinitely (if there are no remaining strong references, they will eventually
                // be garbage collected).
                //
                // To detect this, we check 'placed_by_avm2_script'. This flag get set to 'true'
                // for objects constructed from ActionScript, and for objects moved around
                // in the timeline (add/remove child, swap depths) by ActionScript. A
                // RemoveObject tag will only affect objects instantiated by the timeline,
                // which have not been moved in the displaylist by ActionScript. Therefore,
                // any orphan we see that has 'placed_by_avm2_script()' should stay on the orphan
                // list, because it was not removed by a RemoveObject tag.
                dobj.placed_by_avm2_script()
            } else {
                false
            };
            if !keep {
                self.registered.remove(&(d.as_ptr() as usize));
            }
            keep
        });
        debug_assert_eq!(self.registered.len(), self.orphans.len());
    }
}

impl<'gc> Default for OrphanManager<'gc> {
    fn default() -> Self {
        Self {
            orphans: Rc::new(Vec::new()),
            registered: Default::default(),
        }
    }
}

/// If the provided `DisplayObjectWeak` should have frames run, returns
/// Some(clip) with an upgraded `MovieClip`.
/// If this returns `None`, the entry should be removed from the orphan list.
fn valid_orphan<'gc>(
    dobj: DisplayObjectWeak<'gc>,
    mc: &Mutation<'gc>,
) -> Option<DisplayObject<'gc>> {
    dobj.upgrade(mc).filter(|dobj| dobj.parent().is_none())
}

pub(crate) fn enter_ordinary_child<'gc>(child: DisplayObject<'gc>, context: &mut UpdateContext<'gc>) -> bool {
    if child.base().timeline_quiet() {
        if context.frame_profile.is_active() {
            context.frame_profile.stats.ordinary_orphans[0].sleeping_descendants += 1;
        }
        true
    } else {
        enter_ordinary_orphan(child, context)
    }
}

fn enter_ordinary_orphan<'gc>(object: DisplayObject<'gc>, context: &mut UpdateContext<'gc>) -> bool {
    let all_children_quiet = match object {
        DisplayObject::MovieClip(clip) => clip.enter_subtree::<true>(context),
        DisplayObject::LoaderDisplay(loader) => loader.enter_subtree::<true>(context),
        DisplayObject::Avm2Button(button) => button.enter_subtree::<true>(context),
        _ => {
            object.enter_frame(context);
            // Static leaves have no Enter hook to consume the allocator's skip.
            if static_leaf(object) && object.base().should_skip_next_enter_frame() {
                object.base().set_skip_next_enter_frame(false);
            }
            true
        }
    };
    // Only a candidate for sleep needs a live-edge check after Enter callbacks.
    if !all_children_quiet || !prove_sleep::<false>(object) { return false; }
    // A sleeping subtree also skips Construct. Do not override the stronger
    // pending-script guard for a stopped clip with an already queued repeat.
    if !matches!(object, DisplayObject::MovieClip(clip) if clip.has_pending_script()) {
        object.base().mark_goto_orphan_idle();
    }
    true
}

pub(crate) fn static_leaf(object: DisplayObject<'_>) -> bool {
    matches!(object, DisplayObject::Bitmap(_) | DisplayObject::Graphic(_) | DisplayObject::MorphShape(_)
        | DisplayObject::Text(_) | DisplayObject::EditText(_))
}

#[cfg(test)]
thread_local! {
    // ConstructVisits counts dispatches, not separate validation walks.
    static PROOF_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A detached state can wake itself, but only a parent link propagates a wake
/// to the button. Constructed static leaves have no timeline or children to mutate.
fn children_proven<'gc, const RECURSE: bool>(
    parent: DisplayObject<'gc>,
    children: impl Iterator<Item = DisplayObject<'gc>>,
    prove: impl Fn(DisplayObject<'gc>) -> bool,
) -> bool {
    #[cfg(test)]
    PROOF_SCANS.set(PROOF_SCANS.get() + 1);
    let button = matches!(parent, DisplayObject::Avm2Button(_));
    let mut all = true;
    for child in children {
        let linked = is_child_of(child, parent);
        // Visit every state (including detached timelines) and every linked
        // sibling on a recursive scan, even after the parent proof has failed.
        let proven = (linked || button) && prove(child);
        all &= proven && (linked || static_leaf(child));
        if !RECURSE && !all { break; }
    }
    all
}

/// Cache the proof for a whole stopped tree. Mutation wakes it through parent links.
/// Unsupported display types stay active; visibility and screen coordinates do not decide sleep.
pub(crate) fn sleeping_subtree(object: DisplayObject<'_>) -> bool {
    prove_sleep::<true>(object)
}

fn prove_sleep<const RECURSE: bool>(object: DisplayObject<'_>) -> bool {
    if object.base().timeline_quiet() { return true; }
    if RECURSE {
        crate::aoqi_work::SLEEP_SCANNED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let prove = |child: DisplayObject<'_>| {
        if RECURSE { sleeping_subtree(child) } else { child.base().timeline_quiet() }
    };
    let quiet = match object {
        DisplayObject::MovieClip(clip) => clip.timeline_can_sleep()
            && children_proven::<RECURSE>(object, clip.iter_render_list(), prove),
        DisplayObject::LoaderDisplay(loader) => object.object2().is_some()
            && !object.base().should_skip_next_enter_frame()
            && children_proven::<RECURSE>(object, loader.iter_render_list(), prove),
        DisplayObject::Avm2Button(button) => button.can_sleep_self()
            && children_proven::<RECURSE>(object, button.all_state_children(false), prove),
        // EditText's allocator flag doesn't require an Enter.
        DisplayObject::EditText(_) => object.object2().is_some(),
        _ if static_leaf(object) => object.object2().is_some() && !object.base().should_skip_next_enter_frame(),
        _ => false,
    };
    if quiet { object.base().mark_timeline_quiet(); }
    quiet
}

pub(crate) fn is_child_of<'gc>(child: DisplayObject<'gc>, parent: DisplayObject<'gc>) -> bool {
    child.parent().is_some_and(|actual| DisplayObject::ptr_eq(actual, parent))
}

fn goto_idle_root(object: DisplayObject<'_>, recurse: bool) -> bool {
    let base = object.base();
    if base.timeline_quiet() { return false; }
    if base.goto_orphan_idle() { return true; }
    if base.goto_orphan_rejected() { return false; }
    // Pruned ordinary walks build the proof themselves. Don't scan a mixed
    // root's child list before Construct or again before FrameScripts.
    let idle = recurse && goto_idle_subtree::<true>(object);
    if !idle { base.set_goto_orphan_rejected(true); }
    idle
}

/// Only called after every child in the snapshot returned an idle proof.
/// Constructors may have added, replaced or woken children in the meantime.
pub(crate) fn finish_ordinary_construct<'gc>(
    object: DisplayObject<'gc>, children: impl Iterator<Item = DisplayObject<'gc>>,
) -> bool {
    if !children_proven::<false>(object, children, |child| {
        child.base().timeline_quiet() || child.base().goto_orphan_idle()
    }) {
        return false;
    }
    object.base().mark_goto_orphan_idle();
    true
}

/// Construction and frame scripts can be idle even while a timeline plays.
/// Only consult immediate children's cached proofs in a bottom-up walk.
pub(crate) fn goto_idle_subtree<const RECURSE: bool>(object: DisplayObject<'_>) -> bool {
    let base = object.base();
    if base.goto_orphan_idle() { return true; }
    let prove = |child: DisplayObject<'_>| {
        if RECURSE { goto_idle_subtree::<true>(child) }
        else { child.base().timeline_quiet() || child.base().goto_orphan_idle() }
    };
    let idle = match object {
        DisplayObject::MovieClip(clip) => clip.idle_during_inner_goto()
            && children_proven::<RECURSE>(object, clip.iter_render_list(), prove),
        DisplayObject::LoaderDisplay(loader) => object.object2().is_some()
            && children_proven::<RECURSE>(object, loader.iter_render_list(), prove),
        DisplayObject::Avm2Button(button) => button.can_goto_idle_self()
            && children_proven::<RECURSE>(object, button.all_state_children(false), prove),
        _ if static_leaf(object) => object.object2().is_some(),
        _ => false,
    };
    if idle { base.mark_goto_orphan_idle(); }
    idle
}

#[cfg(test)]
mod stage3_tests {
    use super::{DisplayObject, FramePhase, OrphanManager, TDisplayObject, TDisplayObjectContainer};
    use super::{enter_ordinary_orphan, goto_idle_subtree, sleeping_subtree};
    use crate::avm2::{Activation, ClassObject, Value, object::LoaderStream};
    use crate::context::UpdateContext;
    use crate::display_object::{ButtonState, GotoInfo, MovieClip, StopOrPlay};
    use crate::frame_lifecycle::run_all_phases_avm2;
    use crate::string::AvmString;
    use std::sync::{Arc, Mutex, atomic::Ordering::Relaxed};
    struct Trace(Arc<Mutex<Vec<String>>>);
    impl crate::backend::log::LogBackend for Trace {
        fn avm_trace(&self, text: &str) { self.0.lock().unwrap().push(text.into()); }
        fn avm_warning(&self, _: &str) {}
    }
    #[test]
    fn stage3_stopped_tree_preserves_broadcasts_and_wakes_after_script_mutations() {
        let movie = crate::tag_utils::SwfMovieData::from_data(
            include_bytes!("../../tests/tests/swfs/avm2/aoqi_stage3_sleep_wake/Main.swf"),
            "file:///stage3.swf".into(), None, None).unwrap();
        let trace = Arc::new(Mutex::new(Vec::new()));
        let player = crate::PlayerBuilder::new().with_movie(movie).with_log(Trace(trace.clone())).build();
        let before = crate::aoqi_work::SLEEP_SKIPPED.load(Relaxed);
        let start = std::time::Instant::now();
        for _ in 0..11 { player.lock().unwrap().run_frame(); }
        let lines = trace.lock().unwrap();
        println!("{}", lines.join("\n"));
        let expected = std::iter::once("ready".to_string()).chain((1..=10).map(|i|
            format!("tick {i} broadcasts {i} children {} parent {}", if i==5 {1} else {0}, i==7))).collect::<Vec<_>>();
        assert_eq!(*lines, expected);
        let skipped = crate::aoqi_work::SLEEP_SKIPPED.load(Relaxed)-before;
        println!("stage3_sleep skips={skipped} scanned={} wakes={} elapsed_ms={}",
            crate::aoqi_work::SLEEP_SCANNED.load(Relaxed), crate::aoqi_work::SLEEP_WAKES.load(Relaxed), start.elapsed().as_secs_f64()*1000.0);
        if crate::aoqi_work::mode().sleep {
            assert!(skipped >= 1000);
            assert!(crate::aoqi_work::SLEEP_WAKES.load(Relaxed)>0);
        } else { assert_eq!(skipped,0); }
        drop(lines);
        let start=std::time::Instant::now();
        for _ in 0..300 { player.lock().unwrap().run_frame(); }
        println!("stage3_sleep_warm frames=300 elapsed_ms={}",start.elapsed().as_secs_f64()*1000.0);
    }

    fn construct_display<'gc>(
        class: ClassObject<'gc>,
        activation: &mut Activation<'_, 'gc>,
    ) -> DisplayObject<'gc> {
        class.construct(activation, &[]).unwrap().as_object().unwrap().as_display_object().unwrap()
    }

    fn loader_enter_dispatched<'gc>(loader: DisplayObject<'gc>, context: &mut UpdateContext<'gc>) -> bool {
        // The optimized Enter dispatch bypasses the fallback callback. Isolate
        // this root so the phase counter measures both dispatch paths.
        let previous = std::mem::take(context.orphan_manager);
        context.orphan_manager.add_orphan_obj(loader);
        context.frame_profile.begin_frame();
        let before = context.frame_profile.stats.ordinary_orphans[0].dispatched_roots;
        *context.frame_phase = FramePhase::Enter;
        OrphanManager::each_orphan_obj::<false>(context, |orphan, ctx| orphan.enter_frame(ctx));
        *context.frame_phase = FramePhase::Idle;
        context.frame_profile.finish_frame(true);
        *context.orphan_manager = previous;
        context.frame_profile.stats.ordinary_orphans[0].dispatched_roots > before
    }

    #[test]
    fn aola_loader_orphan_sleeps_and_wakes_for_loaded_frame_script() {
        let movie = crate::tag_utils::SwfMovieData::from_data(
            include_bytes!("../../tests/tests/swfs/avm2/aoqi_stage3_sleep_wake/Main.swf"),
            "file:///loader-orphan.swf".into(), None, None).unwrap();
        let player = crate::PlayerBuilder::new().with_movie(movie).build();
        let mut player = player.lock().unwrap();
        player.run_frame();
        player.mutate_with_update_context(|context| {
            let mut activation = Activation::from_nothing(context);
            let classes = activation.avm2().classes();
            let (loader_class, clip_class, text_class) = (classes.loader, classes.movieclip, classes.textfield);
            let loader_value = loader_class.construct(&mut activation, &[]).unwrap();
            let loader_object = loader_value.as_object().unwrap().as_display_object().unwrap();
            let mut index = OrphanManager::default();
            index.add_orphan_obj(loader_object);
            index.add_orphan_obj(loader_object);
            assert_eq!(index.slots(), 1);
            assert_eq!(index.registered.len(), 1);
            let DisplayObject::LoaderDisplay(mut loader) = loader_object else { panic!("expected a LoaderDisplay") };
            let info_name = AvmString::new_utf8(activation.gc(), "contentLoaderInfo");
            let info = loader_value.get_public_property(info_name, &mut activation).unwrap()
                .as_object().unwrap().as_loader_info_object().unwrap();

            assert!(!sleeping_subtree(loader_object), "the initial skipped Enter still has to clear its flag");
            assert!(loader_enter_dispatched(loader_object, activation.context));
            assert!(sleeping_subtree(loader_object));
            assert!(goto_idle_subtree::<true>(loader_object));
            assert_eq!(loader_enter_dispatched(loader_object, activation.context), !crate::aoqi_work::mode().sleep);

            let old = construct_display(clip_class, &mut activation).as_movie_clip().unwrap();
            old.enter_frame(activation.context);
            old.stop(activation.context);
            loader.insert_at_index(activation.context, old.into(), 0);
            info.set_loader_stream(LoaderStream::Swf(old.movie(), old.into()), activation.gc());
            assert!(sleeping_subtree(loader_object));
            assert!(goto_idle_subtree::<true>(loader_object));
            assert_eq!(loader_enter_dispatched(loader_object, activation.context), !crate::aoqi_work::mode().sleep);

            let mut ancestor = construct_display(clip_class, &mut activation).as_movie_clip().unwrap();
            ancestor.enter_frame(activation.context);
            ancestor.stop(activation.context);
            ancestor.insert_at_index(activation.context, loader_object, 0);
            index.cleanup_dead_orphans(activation.gc());
            assert_eq!(index.slots(), 0);
            assert!(index.registered.is_empty());
            let field = construct_display(text_class, &mut activation);
            assert!(matches!(field, DisplayObject::EditText(_)));
            ancestor.insert_at_index(activation.context, field, 1);
            let root = ancestor.into();
            assert!(sleeping_subtree(root), "a bound TextField must not prevent its parent from sleeping");
            assert!(goto_idle_subtree::<true>(root));

            // Loading a replacement first unloads the previous contents.
            info.prepare_for_load(activation.context);
            assert!(loader.child_by_index(0).is_none());
            assert!(old.parent().is_none());
            for object in [loader_object, root] {
                assert!(!object.base().timeline_quiet() && !object.base().goto_orphan_idle());
            }
            assert!(sleeping_subtree(root));
            assert!(goto_idle_subtree::<true>(root));

            // As on the load-completion path, construct frame one before inserting
            // the clip, then skip its next Enter without losing its pending script.
            let loaded = construct_display(clip_class, &mut activation).as_movie_clip().unwrap();
            loaded.base().set_skip_next_enter_frame(false);
            loaded.play();
            loaded.enter_frame(activation.context);
            loaded.construct_frame(activation.context);
            assert_eq!(loaded.current_frame(), 1);
            let stop_name = AvmString::new_utf8(activation.gc(), "stop");
            let stop = Value::from(loaded.object2().unwrap())
                .get_public_property(stop_name, &mut activation).unwrap().as_object().unwrap();
            loaded.register_frame_script(1, Some(stop), activation.context);
            loaded.play();
            loaded.base().set_skip_next_enter_frame(true);
            loader.insert_at_index(activation.context, loaded.into(), 0);
            for object in [loader_object, root] {
                assert!(!object.base().timeline_quiet() && !object.base().goto_orphan_idle());
            }
            assert!(loaded.playing());
            run_all_phases_avm2(activation.context);
            assert!(!loaded.playing(), "the newly loaded child's frame-one script must run immediately");
            assert_eq!(loaded.last_queued_script_frame(), Some(1));
        });
    }

    fn with_test_movie(f: impl for<'gc> FnOnce(&mut UpdateContext<'gc>)) {
        with_extra_tags(Vec::new(), f);
    }

    fn with_extra_tags(mut tags: Vec<swf::Tag<'_>>, f: impl for<'gc> FnOnce(&mut UpdateContext<'gc>)) {
        use swf::{Compression, FileAttributes, Fixed8, Header, Sprite, Tag};

        tags.insert(0, Tag::FileAttributes(FileAttributes::IS_ACTION_SCRIPT_3));
        tags.push(Tag::DefineSprite(Sprite {
            id: 1, num_frames: 3, tags: vec![Tag::ShowFrame, Tag::ShowFrame, Tag::ShowFrame],
        }));
        tags.push(Tag::ShowFrame);
        let mut bytes = Vec::new();
        swf::write_swf(
            &Header {
                compression: Compression::None,
                version: 10,
                stage_size: Default::default(),
                frame_rate: Fixed8::from_f32(25.0),
                num_frames: 1,
            },
            &tags,
            &mut bytes,
        ).unwrap();
        let movie = crate::tag_utils::SwfMovieData::from_data(
            &bytes, "file:///multiframe-orphan.swf".into(), None, None).unwrap();
        let player = crate::PlayerBuilder::new().with_movie(movie).build();
        let mut player = player.lock().unwrap();
        player.run_frame();
        player.mutate_with_update_context(f);
    }

    fn test_clip<'gc>(context: &mut UpdateContext<'gc>) -> MovieClip<'gc> {
        let root = context.library.library_for_movie(context.stage.movie()).unwrap()
            .instantiate_by_id(1, context.gc()).unwrap();
        root.post_instantiation(context, None, crate::vminterface::Instantiator::Movie, false);
        root.enter_frame(context);
        root.construct_frame(context);
        root.set_placed_by_avm2_script(true);
        let clip = root.as_movie_clip().unwrap();
        assert_eq!(clip.current_frame(), 1);
        clip
    }

    fn add_stop<'gc>(clip: MovieClip<'gc>, context: &mut UpdateContext<'gc>) {
        let mut activation = Activation::from_nothing(context);
        let value = Value::from(clip.object2().unwrap());
        let stop = AvmString::new_utf8(activation.gc(), "stop");
        let method = value.get_public_property(stop, &mut activation).unwrap();
        let add = AvmString::new_utf8(activation.gc(), "addFrameScript");
        value.call_public_property(add, crate::avm2::FunctionArgs::from_slice(&[0.into(), method]), &mut activation).unwrap();
    }

    fn active_clip<'gc>(context: &mut UpdateContext<'gc>) -> MovieClip<'gc> {
        // Scriptless multi-frame clips legitimately skip Construct. A frame-one
        // play() keeps this path eligible for scripts without stopping playback.
        let clip = test_clip(context);
        let play = AvmString::new_utf8(context.gc(), "play");
        let method = Value::from(clip.object2().unwrap())
            .get_public_property(play, &mut Activation::from_nothing(context)).unwrap();
        clip.register_frame_script(1, method.as_object(), context);
        clip
    }

    fn ordinary_frame<'gc>(root: DisplayObject<'gc>, context: &mut UpdateContext<'gc>) -> [u64; 2] {
        use crate::goto_profile::Counter;
        context.tick_profile.goto.begin_response(true);
        let token = context.tick_profile.goto.begin_goto(false, false, true, 1);
        for phase in [FramePhase::Enter, FramePhase::Construct, FramePhase::FrameScripts] {
            *context.frame_phase = phase;
            if super::ordinary_orphan_mode() == "all" && super::ordinary_branch_prune_enabled() {
                OrphanManager::each_orphan_obj::<false>(context, |_, _| panic!("unexpected fallback"));
            } else if !root.base().timeline_quiet() {
                match phase {
                    FramePhase::Enter => { enter_ordinary_orphan(root, context); }
                    FramePhase::Construct => { MovieClip::walk_ordinary_orphan::<false>(root, None, context); }
                    _ => { MovieClip::walk_ordinary_orphan::<true>(root, None, context); }
                }
            }
        }
        *context.frame_phase = FramePhase::Idle;
        context.tick_profile.goto.finish_goto(token, 1);
        let stats = context.tick_profile.goto.finish_response().unwrap();
        [Counter::ConstructVisits, Counter::ScriptVisits].map(|counter| {
            stats.phases.iter().map(|p| p.counts[counter as usize]).sum()
        })
    }

    #[test]
    fn ordinary_deep_active_path_only_visits_each_clip_once_and_sleeps_after_stop() {
        with_test_movie(|context| {
            const DEPTH: u64 = 10;
            let active = active_clip(context);
            let mut root = active;
            let mut siblings = Vec::new();
            for _ in 0..DEPTH {
                let mut parent = test_clip(context);
                parent.stop(context);
                for i in 0..2 {
                    let sibling = test_clip(context);
                    sibling.stop(context);
                    parent.insert_at_index(context, sibling.into(), i);
                    siblings.push(sibling);
                }
                parent.insert_at_index(context, root.into(), 2);
                root = parent;
            }
            *context.orphan_manager = OrphanManager::default();
            context.orphan_manager.add_orphan_obj(root.into());
            for (i, frame) in [2, 3, 1, 2, 3].into_iter().enumerate() {
                super::PROOF_SCANS.set(0);
                assert_eq!(ordinary_frame(root.into(), context), [DEPTH + 1; 2]);
                assert_eq!(active.current_frame(), frame);
                assert_eq!(super::PROOF_SCANS.get(), if i == 0 { siblings.len() } else { 0 });
                assert!(siblings.iter().all(|c| c.base().timeline_quiet() && c.base().goto_orphan_idle()));
                assert!(!root.base().timeline_quiet() && !root.base().goto_orphan_idle());
            }
            active.stop(context);
            assert_eq!(ordinary_frame(root.into(), context), [0; 2]);
            assert!(root.base().timeline_quiet() && root.base().goto_orphan_idle());
            super::PROOF_SCANS.set(0);
            assert_eq!(ordinary_frame(root.into(), context), [0; 2]);
            assert_eq!(super::PROOF_SCANS.get(), 0);
            active.play();
            assert_eq!(ordinary_frame(root.into(), context), [DEPTH + 1; 2]);
        });
    }

    #[test]
    fn ordinary_button_active_state_prunes_locally_then_sleeps_when_linked() {
        with_test_movie(|context| {
            let mut a = Activation::from_nothing(context);
            let object = construct_display(a.avm2().classes().simplebutton, &mut a);
            let button = object.as_avm2_button().unwrap();
            let mut panel = test_clip(context);
            panel.stop(context);
            panel.insert_at_index(context, object, 0);
            let root = panel.into();
            let mut state = test_clip(context);
            state.stop(context);
            let active = active_clip(context);
            state.insert_at_index(context, active.into(), 0);
            button.set_state_child(context, swf::ButtonState::OVER, Some(state.into()));
            *context.orphan_manager = OrphanManager::default();
            context.orphan_manager.add_orphan_obj(root);
            for frame in [2, 3, 1, 2] {
                super::PROOF_SCANS.set(0);
                assert_eq!(ordinary_frame(root, context), [3; 2]);
                assert_eq!(active.current_frame(), frame);
                assert_eq!(super::PROOF_SCANS.get(), 0);
            }
            active.stop(context);
            // The detached state can't propagate a subsequent wake to its button.
            assert_eq!(ordinary_frame(root, context), [1; 2]);
            assert!(state.base().timeline_quiet() && state.base().goto_orphan_idle());
            assert!(!root.base().timeline_quiet() && !root.base().goto_orphan_idle());
            button.set_state(context, ButtonState::Over);
            assert_eq!(ordinary_frame(root, context), [0; 2]);
            assert!(root.base().timeline_quiet() && root.base().goto_orphan_idle());
            active.play();
            assert_eq!(ordinary_frame(root, context), [3; 2]);
        });
    }

    #[test]
    fn ordinary_child_constructor_appends_scripted_sibling_during_snapshot_walk() {
        use swf::{DoAbc2, DoAbc2Flag, Sprite, SymbolClassLink, Tag};
        with_extra_tags(vec![
            Tag::DefineSprite(Sprite { id: 2, num_frames: 1, tags: vec![Tag::ShowFrame] }),
            // tools/asc/asc.jar -AS3 -optimize -import <playerglobal_import.abc> AppendSibling.as
            Tag::DoAbc2(DoAbc2 { flags: DoAbc2Flag::empty(), name: "".into(),
                data: include_bytes!("orphan_manager/AppendSibling.abc") }),
            Tag::SymbolClass(vec![SymbolClassLink { id: 2, class_name: "AppendSibling".into() }]),
        ], |context| {
            let parent = test_clip(context);
            parent.stop(context);
            let sibling = test_clip(context);
            Value::from(parent.object2().unwrap()).set_public_property(
                AvmString::new_utf8(context.gc(), "extra"), sibling.object2().unwrap().into(),
                &mut Activation::from_nothing(context),
            ).unwrap();
            let child = context.library.library_for_movie(context.stage.movie()).unwrap()
                .instantiate_by_id(2, context.gc()).unwrap();
            parent.replace_at_depth(context, child, 1);
            child.post_instantiation(context, None, crate::vminterface::Instantiator::Movie, false);
            child.enter_frame(context);
            assert!(child.object2().is_none());
            *context.frame_phase = FramePhase::Construct;
            assert!(!MovieClip::walk_ordinary_orphan::<false>(parent.into(), None, context));
            assert_eq!(parent.num_children(), 2);
            assert!(super::is_child_of(sibling.into(), parent.into()));
            assert!(sibling.has_pending_script() && !parent.base().goto_orphan_idle());
            // Even a successful proof of the entire old snapshot cannot cover the new sibling.
            assert!(goto_idle_subtree::<true>(child));
            assert!(!super::finish_ordinary_construct(parent.into(), parent.iter_render_list()));
            *context.frame_phase = FramePhase::FrameScripts;
            MovieClip::walk_ordinary_orphan::<true>(parent.into(), None, context);
            assert_eq!(sibling.last_queued_script_frame(), Some(1));
        });
    }

    #[test]
    fn button_static_states_sleep_and_mutations_wake_ancestors() {
        with_test_movie(|context| {
            let mut panel = test_clip(context);
            panel.stop(context);
            let mut a = Activation::from_nothing(context);
            let object = construct_display(a.avm2().classes().simplebutton, &mut a);
            let button = object.as_avm2_button().unwrap();
            let shape = construct_display(a.avm2().classes().shape, &mut a);
            let text = construct_display(a.avm2().classes().textfield, &mut a);
            button.set_state_child(context, swf::ButtonState::UP, Some(shape));
            button.set_state_child(context, swf::ButtonState::OVER, Some(text));
            panel.insert_at_index(context, object, 0);
            enter_ordinary_orphan(panel.into(), context);
            assert!(panel.base().timeline_quiet() && object.base().timeline_quiet());
            assert!(text.parent().is_none() && goto_idle_subtree::<true>(panel.into()));

            button.set_state(context, ButtonState::Over);
            for node in [object, panel.into()] {
                assert!(!node.base().timeline_quiet() && !node.base().goto_orphan_idle());
            }
            assert!(shape.parent().is_none() && sleeping_subtree(panel.into()));
            assert!(goto_idle_subtree::<true>(panel.into()));
            button.set_state_child(context, swf::ButtonState::UP, None);
            assert!(!panel.base().timeline_quiet() && !panel.base().goto_orphan_idle());
            assert!(sleeping_subtree(panel.into()));
        });
    }

    #[test]
    fn timeline_button_constructs_all_states_and_consumes_first_script_order() {
        with_test_movie(|context| {
            let tag = swf::Button {
                id: 2, is_track_as_menu: false, actions: Vec::new(),
                records: vec![swf::ButtonRecord {
                    states: swf::ButtonState::all(), id: 1, depth: 1, matrix: Default::default(),
                    color_transform: Default::default(), filters: Vec::new(), blend_mode: swf::BlendMode::Normal,
                }],
            };
            let button = crate::display_object::Avm2Button::from_swf_tag(&tag, context.stage.movie(), context, true);
            button.post_instantiation(context, None, crate::vminterface::Instantiator::Movie, false);
            assert!(!goto_idle_subtree::<true>(button.into()));
            *context.frame_phase = FramePhase::Construct;
            MovieClip::walk_ordinary_orphan::<false>(button.into(), None, context);
            assert!(button.object2().is_some());
            assert_eq!(button.all_state_children(false).count(), 4);
            assert!(!button.can_goto_idle_self(), "the initial script order is still pending");
            for state in button.all_state_children(false) {
                add_stop(state.as_movie_clip().unwrap(), context);
            }
            *context.frame_phase = FramePhase::FrameScripts;
            MovieClip::walk_ordinary_orphan::<true>(button.into(), None, context);
            assert!(button.can_goto_idle_self() && !button.can_sleep_self());
            for state in button.all_state_children(false) {
                assert!(!state.as_movie_clip().unwrap().playing());
            }
            *context.frame_phase = FramePhase::Enter;
            enter_ordinary_orphan(button.into(), context);
            assert!(button.can_sleep_self());
            assert!(!button.base().timeline_quiet(), "the other timeline states are detached");
        });
    }

    #[test]
    fn button_detached_timeline_prunes_locally_and_wakes_independently() {
        with_test_movie(|context| {
            let mut a = Activation::from_nothing(context);
            let object = construct_display(a.avm2().classes().simplebutton, &mut a);
            let button = object.as_avm2_button().unwrap();
            let state = test_clip(context);
            state.stop(context);
            button.set_state_child(context, swf::ButtonState::OVER, Some(state.into()));
            assert!(state.parent().is_none());
            assert!(!sleeping_subtree(object) && state.base().timeline_quiet());
            assert!(!goto_idle_subtree::<true>(object) && state.base().goto_orphan_idle());
            context.frame_profile.begin_frame();
            enter_ordinary_orphan(object, context);
            *context.frame_phase = FramePhase::Construct;
            MovieClip::walk_ordinary_orphan::<false>(object, None, context);
            *context.frame_phase = FramePhase::FrameScripts;
            MovieClip::walk_ordinary_orphan::<true>(object, None, context);
            for stats in &context.frame_profile.stats.ordinary_orphans {
                assert_eq!(stats.sleeping_descendants, 1);
            }
            context.frame_profile.finish_frame(true);
            assert!(!object.base().timeline_quiet() && !object.base().goto_orphan_idle());
            state.play();
            enter_ordinary_orphan(object, context);
            assert_eq!(state.current_frame(), 2);
            state.stop(context);
            button.set_state(context, ButtonState::Over);
            assert!(sleeping_subtree(object) && goto_idle_subtree::<true>(object));
            state.play();
            assert!(!object.base().timeline_quiet() && !object.base().goto_orphan_idle());
            state.stop(context);
            let mut a = Activation::from_nothing(context);
            let loader = construct_display(a.avm2().classes().loader, &mut a);
            let nested = construct_display(a.avm2().classes().simplebutton, &mut a);
            for detached in [loader, nested] {
                button.set_state_child(context, swf::ButtonState::UP, Some(detached));
                enter_ordinary_orphan(object, context);
                assert!(detached.base().timeline_quiet() && !object.base().timeline_quiet());
                assert!(!goto_idle_subtree::<true>(object) && detached.base().goto_orphan_idle());
            }
        });
    }

    #[test]
    fn loader_enter_propagates_skip_before_pruning_and_builds_both_proofs() {
        with_test_movie(|context| {
            let mut a = Activation::from_nothing(context);
            let object = construct_display(a.avm2().classes().loader, &mut a);
            let DisplayObject::LoaderDisplay(mut loader) = object else { unreachable!() };
            let mut panel = test_clip(context);
            let child = test_clip(context);
            child.stop(context);
            panel.insert_at_index(context, child.into(), 0);
            loader.insert_at_index(context, panel.into(), 0);
            assert!(sleeping_subtree(child.into()));
            assert!(object.base().should_skip_next_enter_frame());
            context.frame_profile.begin_frame();
            enter_ordinary_orphan(object, context);
            assert_eq!(panel.current_frame(), 1);
            assert_eq!(context.frame_profile.stats.ordinary_orphans[0].sleeping_descendants, 0);
            for node in [object, panel.into(), child.into()] {
                assert!(!node.base().should_skip_next_enter_frame());
            }
            enter_ordinary_orphan(object, context);
            assert_eq!(panel.current_frame(), 2);
            assert_eq!(context.frame_profile.stats.ordinary_orphans[0].sleeping_descendants, 1);
            *context.frame_phase = FramePhase::Construct;
            MovieClip::walk_ordinary_orphan::<false>(object, None, context);
            assert!(object.base().goto_orphan_idle() && !object.base().timeline_quiet());
            panel.stop(context);
            enter_ordinary_orphan(object, context);
            assert!(object.base().timeline_quiet());
            child.play();
            assert!(!object.base().timeline_quiet());
            context.frame_profile.finish_frame(true);
        });
    }

    #[test]
    fn stopped_script_reuses_construct_proof_until_play_goto_registration_or_cleanup() {
        with_test_movie(|context| {
            let mut parent = test_clip(context);
            let mut clip = test_clip(context);
            let child = test_clip(context);
            clip.insert_at_index(context, child.into(), 0);
            parent.insert_at_index(context, clip.into(), 0);
            add_stop(clip, context);
            assert!(!goto_idle_subtree::<true>(parent.into()));
            *context.frame_phase = FramePhase::Construct;
            MovieClip::walk_ordinary_orphan::<false>(parent.into(), None, context);
            assert!(!clip.base().goto_orphan_idle());
            *context.frame_phase = FramePhase::FrameScripts;
            MovieClip::walk_ordinary_orphan::<true>(parent.into(), None, context);
            assert!(!clip.playing() && clip.last_queued_script_frame() == Some(1));
            *context.frame_phase = FramePhase::Construct;
            MovieClip::walk_ordinary_orphan::<false>(parent.into(), None, context);
            assert!(clip.base().goto_orphan_idle() && parent.base().goto_orphan_idle());
            assert!(!clip.base().timeline_quiet());

            clip.play();
            assert!(!parent.base().goto_orphan_idle() && !goto_idle_subtree::<true>(clip.into()));
            clip.stop(context);
            assert!(goto_idle_subtree::<true>(parent.into()));
            clip.set_last_queued_script_frame(None);
            assert!(!parent.base().goto_orphan_idle() && !goto_idle_subtree::<true>(clip.into()));
            clip.construct_frame(context);
            clip.run_frame_scripts(context);
            assert!(goto_idle_subtree::<true>(parent.into()));
            add_stop(clip, context);
            assert!(!parent.base().goto_orphan_idle() && clip.has_pending_script());
            clip.run_frame_scripts(context);
            assert!(goto_idle_subtree::<true>(parent.into()));
            *context.frame_phase = FramePhase::Idle;
            clip.goto_frame(context, GotoInfo { frame: 2, stop_or_play: StopOrPlay::Play });
            assert_eq!(clip.current_frame(), 2);
            assert!(!parent.base().goto_orphan_idle());
            clip.stop(context);
            assert!(goto_idle_subtree::<true>(parent.into()), "a script on another frame is idle");
            clip.goto_frame(context, GotoInfo { frame: 1, stop_or_play: StopOrPlay::Play });
            assert!(!clip.playing() && clip.last_queued_script_frame() == Some(1));
        });
    }

    #[test]
    fn playing_single_frame_still_needs_enter_to_stop() {
        with_test_movie(|context| {
            let clip = context.stage.root_clip().unwrap().as_movie_clip().unwrap();
            assert_eq!((clip.header_frames(), clip.current_frame()), (1, 1));
            clip.play();
            assert!(!sleeping_subtree(clip.into()));
            let mut sample = crate::orphan_census::OrdinaryRootSample::new(1, 1, false);
            sample.observe(0, Some(clip.into()), context.library);
            assert_eq!(sample.finish().sleep_blockers.playing_single_frame, 1);
            enter_ordinary_orphan(clip.into(), context);
            assert!(!clip.playing());
        });
    }

    #[test]
    fn active_first_sibling_does_not_block_later_proofs_or_change_sampling() {
        with_test_movie(|context| {
            let mut root = test_clip(context);
            root.stop(context);
            let active = test_clip(context);
            let quiet = test_clip(context);
            quiet.stop(context);
            add_stop(active, context);
            root.insert_at_index(context, active.into(), 0);
            root.insert_at_index(context, quiet.into(), 1);
            assert!(!sleeping_subtree(root.into()) && quiet.base().timeline_quiet());
            assert!(!goto_idle_subtree::<true>(root.into()) && quiet.base().goto_orphan_idle());
            let mut sample = crate::orphan_census::OrdinaryRootSample::new(4, 1, false);
            for (i, node) in [Some(root.into()), Some(active.into()), Some(quiet.into()), None].into_iter().enumerate() {
                sample.observe(i, node, context.library);
            }
            let sample = sample.finish();
            assert_eq!(sample.invalid, 1);
            assert_eq!(sample.sleep_blockers.active_descendant, 1);
            assert_eq!(sample.sleep_blockers.pending_script, 1);
            assert_eq!(sample.sleep_blockers.playing_multi_frame, 0);
            assert!(!root.base().timeline_quiet() && !root.base().goto_orphan_idle());
        });
    }

    #[test]
    fn aola_ordinary_multiframe_orphan_reuses_idle_proof_and_wakes_on_mutation() {
        use crate::avm2::FunctionArgs;
        with_test_movie(|context| {
            let clip = test_clip(context);
            let root = DisplayObject::from(clip);
            assert!(goto_idle_subtree::<true>(root));

            context.battle_maintenance.enter(1);
            context.frame_profile.begin_frame();
            *context.frame_phase = FramePhase::Enter;
            OrphanManager::each_orphan_obj::<false>(context, |orphan, ctx| orphan.enter_frame(ctx));
            assert_eq!(clip.current_frame(), 2);
            assert!(root.base().goto_orphan_idle(), "scriptless playback must retain the root proof");

            let mut activation = Activation::from_nothing(context);
            let child = construct_display(activation.avm2().classes().movieclip, &mut activation)
                .as_movie_clip().unwrap();
            child.base().set_skip_next_enter_frame(false);
            child.play();
            child.enter_frame(activation.context);
            child.stop(activation.context);
            assert_eq!(child.current_frame(), 1);
            *activation.context.frame_phase = FramePhase::Construct;
            OrphanManager::each_orphan_obj::<false>(activation.context, |orphan, ctx| orphan.construct_frame(ctx));
            let ordinary = super::ordinary_orphan_mode() != "off";
            let stats = activation.context.frame_profile.stats.ordinary_orphans[1];
            assert_eq!(stats.scriptless_roots > 0, ordinary);
            assert!(!child.base().timeline_quiet(), "Construct must not build a sleep proof");

            let root_value = Value::from(root.object2().unwrap());
            let add_child = AvmString::new_utf8(activation.gc(), "addChild");
            let stable_child = construct_display(activation.avm2().classes().movieclip, &mut activation);
            stable_child.as_movie_clip().unwrap().stop(activation.context);
            let stable_value = Value::from(stable_child.object2().unwrap());
            root_value.call_public_property(add_child, FunctionArgs::from_slice(&[stable_value]), &mut activation).unwrap();
            assert!(goto_idle_subtree::<true>(root));

            for frame in [3, 1] {
                *activation.context.frame_phase = FramePhase::Enter;
                OrphanManager::each_orphan_obj::<false>(activation.context, |orphan, ctx| orphan.enter_frame(ctx));
                assert_eq!(clip.current_frame(), frame);
                assert!(root.base().goto_orphan_idle(), "scriptless playback must retain the proof across a loop");
                assert!(super::is_child_of(stable_child, root));
                let before = activation.context.frame_profile.stats.ordinary_orphans[1].scriptless_roots;
                *activation.context.frame_phase = FramePhase::Construct;
                OrphanManager::each_orphan_obj::<false>(activation.context, |orphan, ctx| orphan.construct_frame(ctx));
                let after = activation.context.frame_profile.stats.ordinary_orphans[1].scriptless_roots;
                assert_eq!(after > before, ordinary);
            }

            let child_value = Value::from(child.object2().unwrap());
            root_value.call_public_property(add_child, FunctionArgs::from_slice(&[child_value]), &mut activation).unwrap();
            assert!(!root.base().goto_orphan_idle(), "addChild must invalidate the root proof");
            child.play();
            assert!(goto_idle_subtree::<true>(root));

            let add_script = AvmString::new_utf8(activation.gc(), "addFrameScript");
            let stop = AvmString::new_utf8(activation.gc(), "stop");
            let child_stop = child_value.get_public_property(stop, &mut activation).unwrap();
            child_value.call_public_property(add_script, FunctionArgs::from_slice(&[0.into(), child_stop]), &mut activation).unwrap();
            assert!(!root.base().goto_orphan_idle(), "addFrameScript must invalidate the ancestor proof");
            *activation.context.frame_phase = FramePhase::FrameScripts;
            OrphanManager::each_orphan_obj::<false>(activation.context, |orphan, ctx| orphan.run_frame_scripts(ctx));
            assert!(!child.playing(), "the newly registered child script must run this frame");

            *activation.context.frame_phase = FramePhase::Idle;
            let root_stop = root_value.get_public_property(stop, &mut activation).unwrap();
            root_value.call_public_property(add_script, FunctionArgs::from_slice(&[2.into(), root_stop]), &mut activation).unwrap();
            let goto_and_play = AvmString::new_utf8(activation.gc(), "gotoAndPlay");
            root_value.call_public_property(goto_and_play, FunctionArgs::from_slice(&[3.into()]), &mut activation).unwrap();
            assert_eq!(clip.current_frame(), 3);
            assert!(!clip.playing(), "gotoAndPlay must run the target frame's script immediately");
            activation.context.frame_profile.finish_frame(true);
        });
    }
}
