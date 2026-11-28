use super::*;
use crate::backend::navigator::{NullExecutor, NullNavigatorBackend};
use std::path::Path;

struct Trace(Arc<Mutex<Vec<String>>>);
impl LogBackend for Trace {
    fn avm_trace(&self, text: &str) { self.0.lock().unwrap().push(text.into()); }
    fn avm_warning(&self, _: &str) {}
}

#[test]
fn aola_library_flash_traces_survive_collections() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/tests/swfs/avm2");
    for (name, frames) in [
        ("delayed_symbolclass", 4), ("doabc_and_symbolclass_script_init_goto", 3),
        ("symbol_class_binary_data", 1), ("loader_duplicate_coerce_new_domain", 2),
        ("loader_applicationDomain", 4), ("loader_loadbytes_events", 4),
    ] {
        let directory = root.join(name);
        let movie = SwfMovieData::from_data(&std::fs::read(directory.join("test.swf")).unwrap(),
            "file:///test.swf".into(), None, None).unwrap();
        let trace = Arc::new(Mutex::new(Vec::new()));
        let expected = std::fs::read_to_string(directory.join("output.txt")).unwrap().replace("\r\n", "\n");
        let mut executor = NullExecutor::new();
        let player = PlayerBuilder::new().with_movie(movie).with_log(Trace(trace.clone()))
            .with_navigator(NullNavigatorBackend::with_base_path(&directory, &executor).unwrap()).build();
        let loading = name.starts_with("loader_");
        for _ in 0..(frames + if loading {60} else {0}) {
            {
                let mut player = player.lock().unwrap();
                player.run_frame();
                // Deliberately collect between every frame, including loading:
                // classes, pending loaders and live timelines must keep their libraries.
                player.gc_arena.borrow_mut().finish_cycle();
                player.enter_arena_mut(|mc, root, _| root.library.after_collection(mc, 1, None));
                player.render();
            }
            for _ in 0..5 { executor.run(); std::thread::sleep(Duration::from_millis(2)); }
            if loading && trace.lock().unwrap().len() >= expected.trim_end().lines().count() { break; }
        }
        let actual = trace.lock().unwrap().join("\n").replace("\r\n", "\n");
        assert_eq!(actual.trim_end(), expected.trim_end(), "Flash trace with GC: {name}");
        let stats = player.lock().unwrap().performance_stats();
        assert_eq!(stats.frame_update.completed_frames, stats.frames);
        assert_eq!(stats.frame_update.started_frames, stats.frame_update.completed_frames + stats.frame_update.preload_returns);
        if stats.frame_update.preload_returns == 0 {
            assert!(stats.frame_update.exclusive_ns.iter().sum::<u64>() <= stats.frame_ns);
        }
        println!("aola_library_fixture {name} trace_match=true gc_between_frames=true");
    }
}

#[test]
fn aola_loader_unload_and_stop_stops_child_clip_and_clears_domain() {
    use crate::avm2::globals::flash::{
        display::loader, events::event_dispatcher::{add_event_listener, has_event_listener},
    };
    use crate::avm2::{Domain, FunctionArgs, LoaderInfoObject, StageObject, Value};
    use crate::avm2::object::LoaderStream;
    use crate::display_object::{MovieClip, TDisplayObjectContainer};
    use crate::tag_utils::SwfMovieWeak;
    use gc_arena::Gc;

    let player = PlayerBuilder::new().build();
    let mut player = player.lock().unwrap();
    let retained = player.mutate_with_update_context(|context| {
        let mut activation = Avm2Activation::from_nothing(context);
        let loader_class = activation.avm2().classes().loader;
        let loader_value = loader_class.construct(&mut activation, &[]).unwrap();
        let info_name = AvmString::new_utf8(activation.gc(), "contentLoaderInfo");
        let loader_info = loader_value.get_public_property(info_name, &mut activation).unwrap()
            .as_object().unwrap().as_loader_info_object().unwrap();
        let mut loader_display = loader_value.as_object().unwrap().as_display_object().unwrap()
            .as_container().unwrap();

        let movie = SwfMovie::new(activation.gc(), SwfMovieData::empty(32, None));
        let parent_domain = activation.avm2().stage_domain();
        let domain = Domain::movie_domain(activation.context, parent_domain);
        let movie_clip_class = activation.avm2().classes().movieclip;
        let stage_movie = *activation.context.root_swf;
        let mut make_clip = |movie| {
            let clip = MovieClip::new(movie, activation.gc());
            let object = StageObject::for_display_object(activation.gc(), clip.into(), movie_clip_class);
            clip.set_object2(activation.context, object);
            clip.play();
            (clip, object)
        };
        let (content, _) = make_clip(movie);
        let (child, child_object) = make_clip(movie);
        let (_, other_object) = make_clip(stage_movie);
        let mut content_container = content.as_container().unwrap();
        content_container.insert_at_index(activation.context, child.into(), 0);
        loader_display.insert_at_index(activation.context, content.into(), 0);
        loader_info.set_loader_stream(LoaderStream::Swf(movie, content.into()), activation.gc());
        loader_info.set_avm2_domain(Some(domain), activation.gc());
        assert!(loader_info.avm2_domain() == Some(domain));

        let frame = AvmString::new_utf8(activation.gc(), "enterFrame");
        let play = AvmString::new_utf8(activation.gc(), "play");
        let stage: Value<'_> = activation.context.stage.object2().unwrap().into();
        let child: Value<'_> = child_object.into();
        let child_listener = child.get_public_property(play, &mut activation).unwrap();
        let other_listener = Value::from(other_object).get_public_property(play, &mut activation).unwrap();
        for (target, listener) in [(child, child_listener), (stage, child_listener), (stage, other_listener)] {
            add_event_listener(&mut activation, target, FunctionArgs::from_slice(&[
                frame.into(), listener, false.into(), 0.into(), false.into(),
            ])).unwrap();
        }

        let child_clip = child_object.display_object().as_movie_clip().unwrap();
        assert!(content.playing() && child_clip.playing());
        loader::unload_and_stop(&mut activation, loader_value, FunctionArgs::from_slice(&[true.into()])).unwrap();
        assert!(!content.playing() && !child_clip.playing());
        assert!(loader_display.child_by_index(0).is_none());
        assert!(loader_info.avm2_domain().is_none());
        let frame_arg = [frame.into()];
        let frame_args = FunctionArgs::from_slice(&frame_arg);
        assert!(matches!(has_event_listener(&mut activation, child, frame_args).unwrap(), Value::Bool(false)));
        assert!(matches!(has_event_listener(&mut activation, stage, frame_args).unwrap(), Value::Bool(true)));

        let mc = activation.gc();
        activation.context.dynamic_root.stash::<Rootable![(LoaderInfoObject<'_>, SwfMovieWeak<'_>)]>(
            mc, Gc::new(mc, (loader_info, movie.downgrade())),
        )
    });
    player.gc_arena.borrow_mut().finish_cycle();
    player.mutate_with_update_context(|context| {
        let (info, movie) = *context.dynamic_root.fetch(&retained);
        assert!(info.avm2_domain().is_none());
        assert!(movie.is_dropped(), "the shared Stage must release the unloaded clip's bound listener");
    });
}
