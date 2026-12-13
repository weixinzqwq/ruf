use crate::avm1::{PropertyMap as Avm1PropertyMap, PropertyMap};
use crate::avm2::{Class as Avm2Class, Domain as Avm2Domain};
use crate::avm2::globals::slots::flash_events_event_dispatcher as dispatcher_slots;
use crate::avm2::object::{DispatchObject, FunctionObject, LoaderInfoObject, LoaderInfoObjectWeak, Object, TObject};
use crate::backend::audio::SoundHandle;
use crate::character::Character;

use crate::display_object::{Bitmap, Graphic, MorphShape, Text};
use crate::external::ExternalInterface;
use crate::font::{Font, FontDescriptor, FontLike, FontQuery, FontType};
use crate::prelude::*;
use crate::string::AvmString;
use crate::tag_utils::{SwfMovie, SwfMovieWeak};
use gc_arena::{Collect, DynamicRoot, Gc, Mutation, Rootable, lock::RefLock};
use std::cell::{Ref, RefMut};
use ruffle_render::backend::RenderBackend;
use ruffle_render::bitmap::BitmapHandle;
use ruffle_render::utils::remove_invalid_jpeg_data;
use ruffle_wstr::{WStr, WString};

use crate::backend::ui::{FontDefinition, UiBackend};
use crate::font::DefaultFont;
use fnv::{FnvHashMap, FnvHashSet};
use std::collections::{HashMap, HashSet};

const DYNAMIC_MOVIE_MARKER: &str = "[[DYNAMIC]]";

#[cfg(test)]
mod aola_lifetime_tests {
    use super::*;
    use crate::avm2::{Class, Namespace, QName};
    use crate::tag_utils::SwfMovieData;
    use gc_arena::Arena;

    #[derive(Collect)]
    #[collect(no_drop)]
    struct Roots<'gc> {
        library: Library<'gc>,
        movie: Option<SwfMovie<'gc>>,
        class: Option<Class<'gc>>,
        weak: SwfMovieWeak<'gc>,
    }

    fn roots<'gc>(mc: &Mutation<'gc>) -> Roots<'gc> {
        let movie = SwfMovie::new(mc, SwfMovieData::empty(10, None));
        let mut library = Library::empty();
        library.library_for_movie_mut(movie, mc);
        Roots { library, movie: Some(movie), class: None, weak: movie.downgrade() }
    }

    #[test]
    fn gpu_sweep_resumes_device_global_and_movie_glyphs_without_pinning_movies() {
        use crate::tessellation_cache::GPU_CACHE_IDLE;
        use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
        let mut arena = Arena::<Rootable![Roots<'_>]>::new(roots);
        arena.mutate_root(|mc, root| {
            let mut renderer = NullRenderer::new(ViewportDimensions { width: 32, height: 32, scale_factor: 1.0 });
            let mut make_font = |font_type, count| {
                // ASCII glyphs are registered eagerly by from_swf_tag.
                Font::from_swf_tag(mc, &mut renderer, swf::Font {
                    name: "Sweep".into(), id: 1, version: 3, flags: swf::FontFlag::empty(),
                    language: swf::Language::Latin, layout: None,
                    glyphs: vec![swf::Glyph { code: 65, advance: 10, bounds: None, shape_records: vec![] }; count],
                }, swf::SwfStr::encoding_for_version(10), font_type)
            };
            let device = make_font(FontType::Device, 80);
            let global = make_font(FontType::Embedded, 2);
            let movie_font = make_font(FontType::Embedded, 300);
            let library = &mut root.library;
            library.device_fonts.register(device);
            library.register_global_font(global);
            library.sweep_gpu_caches(mc);
            assert_eq!(library.gpu_cache_sweep_stats().font_meshes_released, 0);
            library.library_for_movie_mut(root.movie.unwrap(), mc)
                .register_character(1, Character::Font(movie_font));
            let held = movie_font.get_glyph(0).unwrap().glyph_render_data(&mut renderer).unwrap();
            let idle = web_time::Instant::now() + GPU_CACHE_IDLE;
            for _ in 0..12 {
                let before = library.gpu_cache_sweep_stats().checks;
                library.sweep_gpu_caches_at(mc, idle);
                assert!(library.gpu_cache_sweep_stats().checks - before <= 256);
            }
            assert_eq!(library.gpu_cache_sweep_stats().font_meshes_released, 381);
            drop(held);
            for _ in 0..6 { library.sweep_gpu_caches_at(mc, idle); }
            assert_eq!(library.gpu_cache_sweep_stats().font_meshes_released, 382);
            for font in [device, global, movie_font] {
                assert!(font.get_glyph(0).unwrap().glyph_render_data(&mut renderer).is_some());
            }
            root.movie = None;
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            assert!(root.weak.upgrade(mc).is_none());
            root.library.after_collection(mc, 1, None);
            assert_eq!(root.library.gpu_cache_sweep.movie_glyph, 0);
        });
    }

    #[test]
    fn aola_movie_owns_library_but_index_does_not_root_unused_cycle() {
        let mut arena = Arena::<Rootable![Roots<'_>]>::new(roots);
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            root.library.after_collection(mc, 1, None);
            assert_eq!(root.library.movie_inventory().movies, 1);
            assert!(root.library.library_for_movie(root.movie.unwrap()).is_some());
            root.movie = None;
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            assert!(root.weak.upgrade(mc).is_none());
            root.library.after_collection(mc, 2, None);
            let stats = root.library.movie_inventory();
            assert_eq!((stats.movies, stats.created, stats.removed), (0, 1, 1));
        });
    }

    #[test]
    fn aola_live_class_keeps_symbol_movie_then_releases_it() {
        let mut arena = Arena::<Rootable![Roots<'_>]>::new(roots);
        arena.mutate_root(|mc, root| {
            let class = Class::custom_new(QName::new(Namespace::any(), AvmString::new_utf8(mc, "Test")), None, None, Box::new([]), mc);
            root.library.avm2_class_registry_mut().set_class_symbol(class, root.movie.unwrap(), 7, mc);
            root.class = Some(class);
            root.movie = None;
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            let (movie, id) = root.library.avm2_class_registry().class_symbol(root.class.unwrap()).unwrap();
            assert_eq!(id, 7);
            assert!(root.library.library_for_movie(movie).is_some());
            assert!(root.weak.upgrade(mc).is_some());
            root.class = None;
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            assert!(root.weak.upgrade(mc).is_none());
            root.library.after_collection(mc, 2, None);
            assert_eq!(root.library.movie_inventory().removed, 1);
        });
    }

    #[test]
    fn aola_class_binding_preserves_first_movie_without_rooting_second() {
        let mut arena = Arena::<Rootable![Roots<'_>]>::new(roots);
        arena.mutate_root(|mc, root| {
            let class = Class::custom_new(QName::new(Namespace::any(), AvmString::new_utf8(mc, "Test")), None, None, Box::new([]), mc);
            let second = SwfMovie::new(mc, SwfMovieData::empty(10, None));
            root.library.library_for_movie_mut(second, mc);
            root.library.avm2_class_registry_mut().set_class_symbol(class, root.movie.unwrap(), 7, mc);
            root.library.avm2_class_registry_mut().set_class_symbol(class, second, 9, mc);
            root.class = Some(class);
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            root.library.after_collection(mc, 1, None);
            assert_eq!(root.library.movie_inventory().movies, 1);
            let (movie, id) = root.library.avm2_class_registry().class_symbol(root.class.unwrap()).unwrap();
            assert!(SwfMovie::ptr_eq(&movie, &root.movie.unwrap()));
            assert_eq!(id, 7);
        });
    }

    #[test]
    fn aola_repeated_movie_reload_reclaims_old_library_indices() {
        let mut arena = Arena::<Rootable![Roots<'_>]>::new(roots);
        for expected in 1..=20 {
            arena.mutate_root(|_, root| root.movie = None);
            arena.finish_cycle();
            arena.mutate_root(|mc, root| {
                assert!(root.weak.upgrade(mc).is_none());
                root.library.after_collection(mc, expected, None);
                assert_eq!(root.library.movie_inventory().removed, expected);
                assert!(root.library.movie_libraries.order.is_empty());
                let movie = SwfMovie::new(mc, SwfMovieData::empty(10, None));
                assert!(root.library.library_for_movie(movie).is_none());
                root.library.library_for_movie_mut(movie, mc);
                root.movie = Some(movie);
                root.weak = movie.downgrade();
            });
        }
    }

    #[test]
    fn aola_known_movies_breakdown_counts_duplicates_and_domain_roots() {
        #[derive(Collect)]
        #[collect(no_drop)]
        struct MovieRoots<'gc> {
            library: Library<'gc>,
            movies: Vec<SwfMovie<'gc>>,
        }

        impl<'gc> MovieRoots<'gc> {
            fn add_movie(&mut self, mc: &Mutation<'gc>, url: &str) {
                let mut data = SwfMovieData::empty(10, None);
                data.set_url(url.to_owned());
                let movie = SwfMovie::new(mc, data);
                self.library.library_for_movie_mut(movie, mc);
                self.movies.push(movie);
            }
        }

        let mut arena = Arena::<Rootable![MovieRoots<'_>]>::new(|mc| {
            let mut root = MovieRoots {
                library: Library::empty(),
                movies: Vec::new(),
            };
            root.add_movie(mc, "https://aola.100bt.com/play/pet100_1_0~v1.swf?session=private");
            root
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            root.library.after_collection(mc, 1, None);
            assert!(root.library.known_movies_breakdown().is_none());
            root.add_movie(mc, "https://aola.100bt.com/play/pet100_1_0~v2.swf");
            root.add_movie(mc, "https://aola.100bt.com/play/ui.swf");
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            let rooted = HashSet::from([root.movies[0].as_ptr() as usize]);
            root.library.after_collection(mc, 2, Some(&rooted));
            let breakdown = root.library.known_movies_breakdown().unwrap();
            assert_eq!(breakdown.completed_cycle, 2);
            assert_eq!(breakdown.total_movies, 3);
            assert_eq!(breakdown.unique_url_keys, 2);
            assert_eq!(breakdown.duplicate_url_instances, 1);
            assert_eq!(breakdown.stage_domain_rooted_movies, 1);
            assert_eq!(breakdown.non_domain_rooted_movies, 2);
            let pet = &breakdown.top_by_instances[0];
            assert_eq!(pet.url_key, "https://aola.100bt.com/play/pet100_1_0.swf");
            assert_eq!((pet.instances, pet.stage_domain_rooted, pet.max_age_cycles), (2, 1, 2));
            assert_eq!(breakdown.top_by_bytes[0].url_key, pet.url_key);
            root.movies.remove(0);
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            root.library.after_collection(mc, 3, None);
            assert_eq!(root.library.movie_inventory().movies, 2);
            assert_eq!(root.library.known_movies_breakdown().unwrap().completed_cycle, 2);
            for version in 3..=5 {
                root.add_movie(mc, &format!("https://aola.100bt.com/play/pet100_1_0~v{version}.swf"));
            }
        });
        arena.finish_cycle();
        arena.mutate_root(|mc, root| {
            let rooted = HashSet::from([root.movies[0].as_ptr() as usize]);
            let external = ExternalInterface::new(None, Box::new(crate::external::NullFsCommandProvider));
            root.library.after_collection(mc, 13, Some(&rooted));
            root.library.sample_retained_movie_loaders(mc, &rooted, None, &external);
            assert!(root.library.known_movies_breakdown().unwrap().loader_retention.is_empty());
            root.library.after_collection(mc, 14, Some(&rooted));
            root.library.sample_retained_movie_loaders(mc, &rooted, None, &external);
            let probes = root.library.known_movies_breakdown().unwrap().loader_retention;
            assert_eq!(probes.len(), 2);
            assert_ne!(probes[0].instance_id, probes[1].instance_id);
            assert_eq!(root.library.movie_diagnostic_id(root.movies[2]), Some(probes[0].instance_id));
            assert_eq!(root.library.movie_diagnostic_id(root.movies[3]), Some(probes[1].instance_id));
            assert!(probes.iter().all(|probe| probe.age_cycles == 11
                && probe.url_key == "https://aola.100bt.com/play/pet100_1_0.swf"
                && probe.loader_info_state == "unobserved" && !probe.active_load));
        });
    }

    #[test]
    fn persistent_domain_id_survives_gc_and_snapshot_group_renumbering() {
        let mut arena = Arena::<Rootable![(Library<'_>, Vec<SwfMovie<'_>>)]>::new(|mc| {
            let mut library = Library::empty();
            let parent = Avm2Domain::uninitialized_domain(mc, None);
            let child = Avm2Domain::uninitialized_domain(mc, Some(parent));
            assert_ne!(parent.id(), child.id());
            let mut movies = Vec::new();
            for domain in [parent, child, child] {
                let mut data = SwfMovieData::empty(10, None);
                data.set_url("https://example.invalid/shared.swf".into());
                let movie = SwfMovie::new(mc, data);
                library.library_for_movie_mut(movie, mc).set_avm2_domain(domain);
                movies.push(movie);
            }
            (library, movies)
        });
        let mut previous = None;
        for cycle in [11, 12] {
            arena.finish_cycle();
            arena.mutate_root(|mc, (library, movies)| {
                let mut rooted = HashSet::new();
                if cycle == 12 { rooted.insert(movies[0].as_ptr() as usize); }
                let external = ExternalInterface::new(None, Box::new(crate::external::NullFsCommandProvider));
                library.after_collection(mc, cycle, Some(&rooted));
                library.sample_retained_movie_loaders(mc, &rooted, None, &external);
                let probes = library.known_movies_breakdown().unwrap().loader_retention;
                assert_eq!(probes.len(), 2);
                let child = library.library_for_movie(movies[1]).unwrap().avm2_domain().id();
                assert_ne!(child, 0);
                assert_eq!(probes[1].domain_id, Some(child));
                if cycle == 11 {
                    assert_ne!(probes[0].domain_id, probes[1].domain_id);
                    assert_eq!(probes[1].domain_group, Some(2));
                    previous = probes[1].domain_id;
                } else {
                    assert!(probes.iter().all(|p| p.domain_group == Some(1) && p.domain_id == previous));
                }
            });
        }
    }

    #[test]
    fn aola_dynamic_movie_labels_prefer_the_first_symbol_class() {
        let arena = Arena::<Rootable![()]>::new(|_| ());
        arena.mutate(|mc, _| {
            let url = "https://aola.100bt.com/play/start.swf/[[DYNAMIC]]/1";
            let mut data = SwfMovieData::empty(10, None);
            data.set_url(url.to_owned());
            let mut library = MovieLibrary::new(SwfMovie::new(mc, data));
            assert_eq!(library.retention_url_key(), format!("{url}::<no-export>"));

            library.export_characters.insert(AvmString::new_utf8(mc, "FirstExport"), 1, false);
            library.export_characters.insert(AvmString::new_utf8(mc, "LastExport"), 2, false);
            assert_eq!(library.retention_url_key(), format!("{url}::FirstExport"));

            library.record_first_symbol_class(WStr::from_units(b""));
            library.record_first_symbol_class(WStr::from_units(b"Pet6106Config_1"));
            library.record_first_symbol_class(WStr::from_units(b"LaterSymbol"));
            assert_eq!(library.retention_url_key(), format!("{url}::Pet6106Config_1"));
        });
    }
}

/// Symbol bindings live on their class, rather than rooting every loaded class.
#[derive(Default, Collect)]
#[collect(no_drop)]
pub struct Avm2ClassRegistry;

impl Avm2ClassRegistry {
    pub fn class_symbol<'gc>(&self, class_def: Avm2Class<'gc>) -> Option<(SwfMovie<'gc>, CharacterId)> {
        class_def.library_symbol()
    }

    pub fn set_class_symbol<'gc>(
        &mut self,
        class_def: Avm2Class<'gc>,
        movie: SwfMovie<'gc>,
        symbol: CharacterId,
        mc: &Mutation<'gc>,
    ) {
        if let Some((old_movie, old_symbol)) = class_def.library_symbol() {
            if SwfMovie::ptr_eq(&movie, &old_movie) && symbol != old_symbol {
                tracing::warn!("Tried to overwrite class {:?} id={:?} with id={:?} from same movie", class_def, old_symbol, symbol);
            }
            // Preserve Flash's first binding, including a class inherited from a parent domain.
            return;
        }
        class_def.set_library_symbol(mc, movie, symbol);
    }
}

/// Symbol library for a single given SWF.
#[derive(Collect)]
#[collect(no_drop)]
pub struct MovieLibrary<'gc> {
    swf: SwfMovie<'gc>,
    characters: HashMap<CharacterId, Character<'gc>>,
    gpu_cache_characters: Vec<CharacterId>,
    export_characters: Avm1PropertyMap<'gc, CharacterId>,
    imported_assets: HashMap<AvmString<'gc>, CharacterId>,
    jpeg_tables: Option<Vec<u8>>,
    fonts: FontMap<'gc>,
    avm2_domain: Option<Avm2Domain<'gc>>,
    #[collect(require_static)]
    first_symbol_class: Option<Box<str>>,
}

impl<'gc> MovieLibrary<'gc> {
    pub fn new(swf: SwfMovie<'gc>) -> Self {
        Self {
            swf,
            characters: HashMap::new(),
            gpu_cache_characters: Vec::new(),
            imported_assets: HashMap::new(),
            export_characters: Avm1PropertyMap::new(),
            jpeg_tables: None,
            fonts: Default::default(),
            avm2_domain: None,
            first_symbol_class: None,
        }
    }

    /// Registers a character; returns `true` if successful, or `false` if a character with
    /// the given ID already exists.
    pub fn register_character(&mut self, id: CharacterId, character: Character<'gc>) -> bool {
        use std::collections::hash_map::Entry;
        match self.characters.entry(id) {
            Entry::Vacant(e) => {
                if let Character::Font(font) = character {
                    self.fonts.register(font);
                }
                if matches!(character, Character::Graphic(_) | Character::Bitmap(_) | Character::Font(_)) {
                    self.gpu_cache_characters.push(id);
                }
                e.insert(character);
                true
            }
            Entry::Occupied(_) => {
                tracing::error!("Character ID collision: Tried to register ID {} twice", id);
                false
            }
        }
    }

    /// Registers an export name for a given character ID.
    /// This character will then be instantiable from AVM1.
    pub fn register_export(&mut self, id: CharacterId, export_name: AvmString<'gc>) {
        let character_exists = self.contains_character(id);
        debug_assert!(character_exists);
        if !character_exists {
            tracing::error!(
                "Tried to register export '{export_name}' for a non-existent character {id}"
            );
            return;
        }

        self.export_characters.insert(export_name, id, false);
    }

    pub fn register_font_name(&mut self, character_id: u16, font_name: &str) {
        let Some(Character::Font(font)) = self.character_by_id(character_id) else {
            return;
        };

        let descriptor = FontDescriptor::from_parts(
            font_name,
            font.descriptor().bold(),
            font.descriptor().italic(),
        );
        self.fonts.register_with_descriptor(font, &descriptor);
    }

    pub fn characters(&self) -> &HashMap<CharacterId, Character<'gc>> {
        &self.characters
    }

    pub fn export_characters(&self) -> &PropertyMap<'gc, CharacterId> {
        &self.export_characters
    }

    pub(crate) fn record_first_symbol_class(&mut self, name: &WStr) {
        if self.first_symbol_class.is_none()
            && self.swf.url().contains(DYNAMIC_MOVIE_MARKER)
            && !name.is_empty()
        {
            self.first_symbol_class = Some(name.to_utf8_lossy().into_owned().into_boxed_str());
        }
    }

    fn retention_url_key(&self) -> String {
        let mut key = movie_url_key(self.swf.url());
        if key.contains(DYNAMIC_MOVIE_MARKER) {
            key.push_str("::");
            if let Some(name) = self.first_symbol_class.as_deref() {
                key.push_str(name);
            } else if let Some((name, _)) = self.export_characters.iter().filter(|(name, _)| !name.is_empty()).last() {
                // The AVM1 iteration order is newest first.
                key.push_str(&name.to_utf8_lossy());
            } else {
                key.push_str("<no-export>");
            }
        }
        key
    }

    pub fn contains_character(&self, id: CharacterId) -> bool {
        self.characters.contains_key(&id)
    }

    pub fn character_by_id(&self, id: CharacterId) -> Option<Character<'gc>> {
        self.characters.get(&id).copied()
    }

    pub fn character_by_export_name(&self, name: &WStr) -> Option<(CharacterId, Character<'gc>)> {
        if let Some(id) = self.export_characters.get(name, false)
            && let Some(character) = self.characters.get(id)
        {
            return Some((*id, *character));
        }
        None
    }

    pub fn character_id_by_import_name(&self, name: &WStr) -> Option<CharacterId> {
        self.imported_assets.get(name).copied()
    }

    pub fn register_import(&mut self, name: AvmString<'gc>, id: CharacterId) {
        self.imported_assets.insert(name, id);
    }

    /// Instantiates the library item with the given character ID into a display object.
    /// The object must then be post-instantiated before being used.
    pub fn instantiate_by_id(
        &self,
        id: CharacterId,
        mc: &Mutation<'gc>,
    ) -> Option<DisplayObject<'gc>> {
        if let Some(&character) = self.characters.get(&id) {
            self.instantiate_display_object(id, character, mc)
        } else {
            tracing::error!("Tried to instantiate a non-registered character ID {id}");
            None
        }
    }

    /// Instantiates the library item with the given export name into a display object.
    /// The object must then be post-instantiated before being used.
    pub fn instantiate_by_export_name(
        &self,
        export_name: &WStr,
        mc: &Mutation<'gc>,
    ) -> Option<DisplayObject<'gc>> {
        if let Some((id, character)) = self.character_by_export_name(export_name) {
            self.instantiate_display_object(id, character, mc)
        } else {
            tracing::error!("Tried to instantiate a non-registered character {export_name}");
            None
        }
    }

    /// Instantiates the given character into a display object.
    /// The object must then be post-instantiated before being used.
    fn instantiate_display_object(
        &self,
        id: CharacterId,
        character: Character<'gc>,
        mc: &Mutation<'gc>,
    ) -> Option<DisplayObject<'gc>> {
        match character {
            Character::Bitmap(bitmap) => {
                let avm2_class = bitmap.avm2_class();
                let bitmap = bitmap.compressed().decode().unwrap();
                let bitmap = Bitmap::new(mc, id, bitmap, self.swf);
                bitmap.set_avm2_bitmapdata_class(mc, avm2_class);
                Some(bitmap.instantiate(mc).into())
            }
            Character::EditText(edit_text) => Some(edit_text.instantiate(mc).into()),
            Character::Graphic(graphic) => Some(graphic.instantiate(mc).into()),
            Character::MorphShape(morph_shape) => Some(morph_shape.instantiate(mc).into()),
            Character::MovieClip(movie_clip) => Some(movie_clip.instantiate(mc).into()),
            Character::Avm1Button(button) => Some(button.instantiate(mc).into()),
            Character::Avm2Button(button) => Some(button.instantiate(mc).into()),
            Character::Text(text) => Some(text.instantiate(mc).into()),
            Character::Video(video) => Some(video.instantiate(mc).into()),
            _ => {
                // Cannot instantiate non-display object
                None
            }
        }
    }

    pub fn get_font(&self, id: CharacterId) -> Option<Font<'gc>> {
        if let Some(&Character::Font(font)) = self.characters.get(&id) {
            Some(font)
        } else {
            None
        }
    }

    pub fn embedded_fonts(&self) -> Vec<Font<'gc>> {
        self.fonts.all()
    }

    /// Returns the `Graphic` with the given character ID.
    /// Returns `None` if the ID does not exist or is not a `Graphic`.
    pub fn get_graphic(&self, id: CharacterId) -> Option<Graphic<'gc>> {
        if let Some(&Character::Graphic(graphic)) = self.characters.get(&id) {
            Some(graphic)
        } else {
            None
        }
    }

    /// Returns the `MorphShape` with the given character ID.
    /// Returns `None` if the ID does not exist or is not a `MorphShape`.
    pub fn get_morph_shape(&self, id: CharacterId) -> Option<MorphShape<'gc>> {
        if let Some(&Character::MorphShape(morph_shape)) = self.characters.get(&id) {
            Some(morph_shape)
        } else {
            None
        }
    }

    pub fn get_sound(&self, id: CharacterId) -> Option<SoundHandle> {
        if let Some(Character::Sound(sound)) = self.characters.get(&id) {
            Some(sound.handle)
        } else {
            None
        }
    }

    /// Returns the `Text` with the given character ID.
    /// Returns `None` if the ID does not exist or is not a `Text`.
    pub fn get_text(&self, id: CharacterId) -> Option<Text<'gc>> {
        if let Some(&Character::Text(text)) = self.characters.get(&id) {
            Some(text)
        } else {
            None
        }
    }

    pub fn set_jpeg_tables(&mut self, data: &[u8]) {
        if self.jpeg_tables.is_some() {
            // SWF spec says there should only be one JPEGTables tag.
            // TODO: What is the behavior when there are multiples?
            tracing::warn!("SWF contains multiple JPEGTables tags");
            return;
        }
        // Some SWFs have a JPEGTables tag with 0 length; ignore these.
        // (Does this happen when there is only a single DefineBits tag?)
        self.jpeg_tables = if data.is_empty() {
            None
        } else {
            Some(remove_invalid_jpeg_data(data).to_vec())
        }
    }

    pub fn jpeg_tables(&self) -> Option<&[u8]> {
        self.jpeg_tables.as_ref().map(|data| &data[..])
    }

    pub fn set_avm2_domain(&mut self, avm2_domain: Avm2Domain<'gc>) {
        self.avm2_domain = Some(avm2_domain);
    }

    /// Get the AVM2 domain this movie runs under.
    ///
    /// Note that the presence of an AVM2 domain does *not* indicate that this
    /// movie provides AVM2 code. For example, a movie may have been loaded by
    /// AVM2 code into a particular domain, even though it turned out to be
    /// an AVM1 movie, and thus this domain is unused.
    pub fn avm2_domain(&self) -> Avm2Domain<'gc> {
        self.avm2_domain.unwrap()
    }

    pub fn try_avm2_domain(&self) -> Option<Avm2Domain<'gc>> {
        self.avm2_domain
    }
}

pub struct MovieLibrarySource<'a, 'gc> {
    pub library: &'a MovieLibrary<'gc>,
}

impl ruffle_render::bitmap::BitmapSource for MovieLibrarySource<'_, '_> {
    fn bitmap_size(&self, id: u16) -> Option<ruffle_render::bitmap::BitmapSize> {
        if let Some(Character::Bitmap(bitmap)) = self.library.characters.get(&id) {
            Some(bitmap.compressed().size())
        } else {
            None
        }
    }

    fn bitmap_handle(&self, id: u16, backend: &mut dyn RenderBackend) -> Option<BitmapHandle> {
        let Some(Character::Bitmap(bitmap)) = self.library.characters.get(&id) else {
            return None;
        };

        match bitmap.bitmap_handle(backend) {
            Ok(handle) => Some(handle),
            Err(e) => {
                tracing::error!("Failed to register bitmap character {id}: {e}");
                None
            }
        }
    }
}

#[derive(Collect)]
#[collect(no_drop)]
struct MovieLibraryEntry<'gc> {
    movie: SwfMovieWeak<'gc>,
    instance_id: u64,
    loader_info: Option<LoaderInfoObjectWeak<'gc>>,
    // This handle is anchored in movie.library_roots(), not in the player root.
    #[collect(require_static)]
    library: DynamicRoot<Rootable![RefLock<MovieLibrary<'_>>]>,
    created_cycle: u64,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct MovieLibraryInventory {
    pub movies: usize,
    pub bytes: usize,
    pub characters: usize,
    pub uploaded_bitmaps: usize,
    pub mesh_entries: usize,
    pub created: u64,
    pub removed: u64,
    pub maintenance_ns: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MovieRetentionGroup {
    pub url_key: String,
    pub instances: usize,
    pub stage_domain_rooted: usize,
    pub total_bytes: usize,
    pub total_characters: usize,
    pub uploaded_bitmaps: usize,
    pub mesh_entries: usize,
    pub max_age_cycles: u64,
}

#[derive(Clone, Debug)]
pub struct MovieRetentionListener {
    pub name: String,
    pub method: String,
    pub receiver_class: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MovieLoaderRetention {
    pub url_key: String,
    pub instance_id: u64,
    pub age_cycles: u64,
    pub domain_group: Option<usize>,
    pub domain_id: Option<u64>,
    pub loader_info_state: &'static str,
    pub loader_class: Option<String>,
    pub loader_has_parent: bool,
    pub active_load: bool,
    pub loader_info_listeners: Vec<MovieRetentionListener>,
    pub stage_listeners: Vec<MovieRetentionListener>,
    pub external_callbacks: Vec<MovieRetentionListener>,
}

/// A post-collection inventory grouped by resource URL. Contains no GC handles.
#[derive(Clone, Debug, Default)]
pub struct KnownMoviesBreakdown {
    pub completed_cycle: u64,
    pub total_movies: usize,
    pub unique_url_keys: usize,
    pub duplicate_url_instances: usize,
    pub stage_domain_rooted_movies: usize,
    pub stage_domain_rooted_bytes: usize,
    pub non_domain_rooted_movies: usize,
    pub non_domain_rooted_bytes: usize,
    pub top_by_instances: Vec<MovieRetentionGroup>,
    pub top_by_bytes: Vec<MovieRetentionGroup>,
    pub pet_groups: Vec<MovieRetentionGroup>,
    pub loader_retention: Vec<MovieLoaderRetention>,
}

pub(crate) fn movie_retain_diag_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| match std::env::var("AOLA_MOVIE_RETAIN_DIAG") {
        Ok(value) => value == "1",
        Err(_) => std::env::var("AOLA_WX_TOOLS").as_deref() == Ok("1")
            && std::env::var("AOLA_OPTIMIZE_BACKPACK").as_deref() == Ok("1"),
    })
}

fn pet_group(key: &str) -> bool {
    ["::mmo.pet.totebag.", "::mmo.petpackage.", "::mmo.petwarehouse.", "::mmo.peticon.",
        "::mmo.play.activity.gq.gqpetinfotips.", "/play/pet/newpetpackage.swf",
        "/play/pet/petwarehouse.swf", "/play/totebag/"].iter().any(|s| key.contains(s))
}

fn retention_dispatch<'gc>(object: Object<'gc>) -> Option<DispatchObject<'gc>> {
    object.get_slot(dispatcher_slots::DISPATCH_LIST).as_object()?.as_dispatch_object()
}

fn describes_movie<'gc>(function: FunctionObject<'gc>, movie: SwfMovie<'gc>) -> bool {
    let executable = function.executable();
    SwfMovie::ptr_eq(&executable.as_method().owner_movie(), &movie)
        || executable.bound_receiver().and_then(|receiver| receiver.as_object())
            .and_then(Object::as_display_object)
            .is_some_and(|display| SwfMovie::ptr_eq(&display.movie(), &movie))
}

fn retention_listener<'gc>(mc: &Mutation<'gc>, name: &str, function: FunctionObject<'gc>) -> MovieRetentionListener {
    let executable = function.executable();
    MovieRetentionListener {
        name: name.chars().take(96).collect(),
        method: executable.as_method().profile_name().to_owned(),
        receiver_class: executable.bound_receiver().and_then(|receiver| receiver.as_object())
            .map(|receiver| receiver.instance_class().name().to_qualified_name(mc).to_utf8_lossy().chars().take(128).collect()),
    }
}

fn movie_url_key(url: &str) -> String {
    // Queries and fragments are not part of the resource identity in this inventory.
    let url = url.split(['?', '#']).next().unwrap_or_default();
    if url.is_empty() {
        return "<empty>".into();
    }
    if let Some((base, version)) = url.strip_suffix(".swf").and_then(|path| path.rsplit_once('~')) {
        let digits = version.strip_prefix('v').unwrap_or(version);
        if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return format!("{base}.swf");
        }
    }
    url.into()
}

#[derive(Collect)]
#[collect(no_drop)]
struct MovieLibraries<'gc> {
    entries: HashMap<usize, MovieLibraryEntry<'gc>>,
    order: Vec<usize>,
    #[collect(require_static)]
    inventory: MovieLibraryInventory,
    current_cycle: u64,
    #[collect(require_static)]
    last_breakdown: Option<KnownMoviesBreakdown>,
}

impl<'gc> MovieLibraries<'gc> {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: Vec::new(),
            inventory: MovieLibraryInventory::default(),
            current_cycle: 0,
            last_breakdown: None,
        }
    }

    fn get(&self, movie: SwfMovie<'gc>) -> Option<Ref<'gc, MovieLibrary<'gc>>> {
        self.entries.get(&(movie.as_ptr() as usize))
            .map(|entry| movie.library_roots().fetch(&entry.library).borrow())
    }

    fn get_or_insert_mut(&mut self, movie: SwfMovie<'gc>, mc: &Mutation<'gc>) -> RefMut<'gc, MovieLibrary<'gc>> {
        let key = movie.as_ptr() as usize;
        let entry = self.entries.entry(key).or_insert_with(|| {
            self.order.push(key);
            self.inventory.created += 1;
            let library = Gc::new(mc, RefLock::new(MovieLibrary::new(movie)));
            MovieLibraryEntry {
                movie: movie.downgrade(),
                instance_id: self.inventory.created,
                loader_info: None,
                library: movie.library_roots().stash(mc, library),
                created_cycle: self.current_cycle,
            }
        });
        movie.library_roots().fetch(&entry.library).borrow_mut(mc)
    }

    // Enumerating weak movies upgrades them. Do not use this during marking for
    // diagnostics or maintenance: that would revive otherwise unused libraries.
    fn known_movies(&self, mc: &'gc Mutation<'gc>) -> impl Iterator<Item = SwfMovie<'gc>> + '_ {
        self.entries.values().filter_map(move |entry| entry.movie.upgrade(mc))
    }

    fn after_collection(
        &mut self,
        mc: &'gc Mutation<'gc>,
        completed_cycle: u64,
        stage_domain_movies: Option<&HashSet<usize>>,
    ) {
        self.current_cycle = completed_cycle;
        let started = web_time::Instant::now();
        let before = self.entries.len();
        self.entries.retain(|_, entry| !entry.movie.is_dropped());
        self.order.retain(|key| self.entries.contains_key(key));
        let mut inventory = MovieLibraryInventory {
            created: self.inventory.created,
            removed: self.inventory.removed + (before - self.entries.len()) as u64,
            maintenance_ns: self.inventory.maintenance_ns,
            ..Default::default()
        };
        let mut attribution = stage_domain_movies.map(|rooted| {
            let groups = HashMap::<String, MovieRetentionGroup>::new();
            let breakdown = KnownMoviesBreakdown { completed_cycle, ..Default::default() };
            (rooted, groups, breakdown)
        });
        for (key, entry) in &self.entries {
            let Some(movie) = entry.movie.upgrade(mc) else { continue };
            let library = movie.library_roots().fetch(&entry.library).borrow();
            let bytes = movie.data().len();
            let characters = library.characters.len();
            let mut uploaded_bitmaps = 0;
            let mut mesh_entries = 0;
            for character in library.characters.values() {
                match character {
                    Character::Bitmap(bitmap) => uploaded_bitmaps += usize::from(bitmap.has_gpu_handle()),
                    Character::Graphic(graphic) => mesh_entries += graphic.cached_mesh_count(),
                    _ => {}
                }
            }
            inventory.movies += 1;
            inventory.bytes += bytes;
            inventory.characters += characters;
            inventory.uploaded_bitmaps += uploaded_bitmaps;
            inventory.mesh_entries += mesh_entries;
            if let Some((rooted, groups, breakdown)) = &mut attribution {
                let group = groups.entry(library.retention_url_key()).or_default();
                group.instances += 1;
                group.total_bytes += bytes;
                group.total_characters += characters;
                group.uploaded_bitmaps += uploaded_bitmaps;
                group.mesh_entries += mesh_entries;
                group.max_age_cycles = group.max_age_cycles.max(completed_cycle.saturating_sub(entry.created_cycle));
                if rooted.contains(key) {
                    group.stage_domain_rooted += 1;
                    breakdown.stage_domain_rooted_movies += 1;
                    breakdown.stage_domain_rooted_bytes += bytes;
                }
            }
        }
        if let Some((_, groups, mut breakdown)) = attribution {
            const TOP_LIMIT: usize = 20;
            breakdown.total_movies = inventory.movies;
            breakdown.unique_url_keys = groups.len();
            breakdown.duplicate_url_instances = inventory.movies.saturating_sub(groups.len());
            breakdown.non_domain_rooted_movies = inventory.movies - breakdown.stage_domain_rooted_movies;
            breakdown.non_domain_rooted_bytes = inventory.bytes - breakdown.stage_domain_rooted_bytes;
            let mut groups: Vec<_> = groups.into_iter().map(|(url_key, mut group)| {
                group.url_key = url_key;
                group
            }).collect();
            groups.sort_unstable_by(|a, b| b.instances.cmp(&a.instances).then_with(|| a.url_key.cmp(&b.url_key)));
            breakdown.top_by_instances = groups.iter().take(TOP_LIMIT).cloned().collect();
            if movie_retain_diag_enabled() {
                breakdown.pet_groups = groups.iter().filter(|g| pet_group(&g.url_key))
                    .take(12).cloned().collect();
            }
            groups.sort_unstable_by(|a, b| b.total_bytes.cmp(&a.total_bytes).then_with(|| a.url_key.cmp(&b.url_key)));
            breakdown.top_by_bytes = groups.iter().take(TOP_LIMIT).cloned().collect();
            self.last_breakdown = Some(breakdown);
        }
        inventory.maintenance_ns += started.elapsed().as_nanos() as u64;
        self.inventory = inventory;
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct GpuCacheSweep {
    movie: usize,
    character: usize,
    movie_glyph: usize,
    font: usize,
    glyph: usize,
    pub checks: u64,
    pub mesh_entries_released: u64,
    pub font_meshes_released: u64,
    pub bitmaps_released: u64,
    pub total_ns: u64,
}

/// Symbol library for multiple movies.
#[derive(Collect)]
#[collect(no_drop)]
pub struct Library<'gc> {
    /// All the movie libraries.
    movie_libraries: MovieLibraries<'gc>,
    #[collect(require_static)]
    gpu_cache_sweep: GpuCacheSweep,

    /// A cache of seen device fonts.
    // TODO: Descriptors shouldn't be stored in fonts. Fonts should be a list that we iterate and ask "do you match". A font can have zero or many names.
    device_fonts: FontMap<'gc>,

    /// "Global" embedded fonts, registered through AVM2 `Font.registerFont`.
    /// These should be checked before any Movie-specific library's own fonts.
    global_fonts: FontMap<'gc>,

    /// A set of which fonts we've asked from the backend already, to help with negative caching.
    /// If we've asked for a specific font, record it here and don't ask again.
    font_lookup_cache: FnvHashSet<FontQuery>,

    /// Cached font sort queries.
    font_sort_cache: FnvHashMap<FontQuery, Vec<Font<'gc>>>,

    /// The implementation names of each default font.
    default_font_names: FnvHashMap<DefaultFont, Vec<String>>,

    /// The cached list of implementations per default font.
    default_font_cache: FnvHashMap<(DefaultFont, bool, bool), Vec<Font<'gc>>>,

    /// A list of the symbols associated with specific AVM2 constructor
    /// prototypes.
    avm2_class_registry: Avm2ClassRegistry,
}

impl<'gc> Library<'gc> {
    pub fn empty() -> Self {
        Self {
            movie_libraries: MovieLibraries::new(),
            gpu_cache_sweep: GpuCacheSweep::default(),
            device_fonts: Default::default(),
            global_fonts: Default::default(),
            font_lookup_cache: Default::default(),
            font_sort_cache: Default::default(),
            default_font_names: Default::default(),
            default_font_cache: Default::default(),
            avm2_class_registry: Default::default(),
        }
    }

    /// GPU cache work on fonts and movie-owned symbols. The movie index is weak.
    pub fn gpu_cache_sweep_stats(&self) -> GpuCacheSweep { self.gpu_cache_sweep }

    /// Drop only idle, reproducible GPU owners. Symbols/compressed SWF data stay.
    /// Bounded visits and a 250us cooperative budget avoid scanning all libraries per frame.
    pub fn sweep_gpu_caches(&mut self, mc: &Mutation<'gc>) {
        self.sweep_gpu_caches_at(mc, web_time::Instant::now());
    }

    fn sweep_gpu_caches_at(&mut self, mc: &Mutation<'gc>, now: web_time::Instant) {
        const TIME_LIMIT: web_time::Duration = web_time::Duration::from_micros(250);
        const VISIT_LIMIT: usize = 256;
        const SHARED_FONT_LIMIT: usize = VISIT_LIMIT / 4;
        const GLYPH_BATCH: usize = 8;
        let started = web_time::Instant::now();
        let sweep = &mut self.gpu_cache_sweep;
        // Leave room for movie symbols even if a device font has thousands of glyphs.
        // Only store indices across frames, never a handle to a weakly indexed movie.
        let device = &self.device_fonts.ordered;
        let global = &self.global_fonts.ordered;
        let mut visits = 0;
        while visits < SHARED_FONT_LIMIT && started.elapsed() < TIME_LIMIT {
            let font = if sweep.font < device.len() {
                device[sweep.font]
            } else if let Some(font) = global.get(sweep.font - device.len()) {
                *font
            } else {
                sweep.font = 0;
                break;
            };
            let budget = GLYPH_BATCH.min(SHARED_FONT_LIMIT - visits);
            let (checked, released) = font.expire_gpu_cache_step(&mut sweep.glyph, budget, now);
            sweep.checks += checked as u64;
            sweep.font_meshes_released += released as u64;
            visits += checked.max(1);
            if sweep.glyph == 0 { sweep.font += 1; }
        }
        while visits < VISIT_LIMIT && started.elapsed() < TIME_LIMIT {
            if sweep.movie >= self.movie_libraries.order.len() {
                sweep.movie = 0;
                sweep.character = 0;
                sweep.movie_glyph = 0;
                break;
            }
            let key = self.movie_libraries.order[sweep.movie];
            let entry = &self.movie_libraries.entries[&key];
            let Some(movie) = entry.movie.upgrade(mc) else {
                visits += 1;
                sweep.movie += 1;
                sweep.character = 0;
                sweep.movie_glyph = 0;
                continue;
            };
            let library = movie.library_roots().fetch(&entry.library).borrow();
            if sweep.character >= library.gpu_cache_characters.len() {
                visits += 1;
                sweep.movie += 1;
                sweep.character = 0;
                sweep.movie_glyph = 0;
            } else {
                let id = library.gpu_cache_characters[sweep.character];
                let checked = match library.characters[&id] {
                    Character::Graphic(graphic) => {
                        sweep.mesh_entries_released += graphic.expire_gpu_cache(now) as u64;
                        1
                    }
                    Character::Bitmap(bitmap) => {
                        sweep.bitmaps_released += u64::from(bitmap.expire_gpu_cache(now));
                        1
                    }
                    Character::Font(font) => {
                        let budget = GLYPH_BATCH.min(VISIT_LIMIT - visits);
                        let (count, released) = font.expire_gpu_cache_step(&mut sweep.movie_glyph, budget, now);
                        sweep.font_meshes_released += released as u64;
                        count
                    }
                    _ => unreachable!(),
                };
                visits += checked.max(1);
                sweep.checks += checked as u64;
                if sweep.movie_glyph == 0 { sweep.character += 1; }
            }
        }
        sweep.total_ns += started.elapsed().as_nanos() as u64;
    }

    pub fn movie_inventory(&self) -> MovieLibraryInventory { self.movie_libraries.inventory }

    pub fn known_movies_breakdown(&self) -> Option<KnownMoviesBreakdown> {
        self.movie_libraries.last_breakdown.clone()
    }

    // Copy metadata only. Upgrading additional weak handles during marking changes liveness.
    pub(crate) fn movie_diagnostic_id(&self, movie: SwfMovie<'gc>) -> Option<u64> {
        self.movie_libraries.entries.get(&(movie.as_ptr() as usize)).map(|entry| entry.instance_id)
    }

    pub(crate) fn track_movie_loader(&mut self, movie: SwfMovie<'gc>, info: LoaderInfoObject<'gc>) {
        if movie_retain_diag_enabled()
            && let Some(entry) = self.movie_libraries.entries.get_mut(&(movie.as_ptr() as usize))
        {
            entry.loader_info = Some(LoaderInfoObjectWeak(Gc::downgrade(info.0)));
        }
    }

    /// Inspect known edges after GC, without keeping a LoaderInfo or callback alive.
    pub(crate) fn sample_retained_movie_loaders(
        &mut self,
        mc: &'gc Mutation<'gc>,
        rooted: &HashSet<usize>,
        stage: Option<Object<'gc>>,
        external: &ExternalInterface<'gc>,
    ) {
        let libraries = &mut self.movie_libraries;
        let Some(snapshot) = &mut libraries.last_breakdown else { return };
        let mut remaining: HashMap<_, _> = snapshot.top_by_bytes.iter().chain(&snapshot.top_by_instances)
            .chain(&snapshot.pet_groups)
            .filter(|group| group.stage_domain_rooted < group.instances
                && (snapshot.non_domain_rooted_movies > 100 || (group.instances >= 3 && group.max_age_cycles > 10)))
            .map(|group| (group.url_key.as_str(), 2))
            .collect();
        if remaining.is_empty() { return; }
        let stage = stage.and_then(retention_dispatch).map(DispatchObject::dispatch);
        let callbacks: Vec<_> = external.avm2_callbacks().take(256).collect();
        let mut domains = HashMap::new();
        for key in &libraries.order {
            let entry = &libraries.entries[key];
            let age_cycles = snapshot.completed_cycle.saturating_sub(entry.created_cycle);
            if rooted.contains(key) || (snapshot.non_domain_rooted_movies <= 100 && age_cycles <= 10) { continue; }
            let Some(movie) = entry.movie.upgrade(mc) else { continue };
            let library = movie.library_roots().fetch(&entry.library).borrow();
            let url_key = library.retention_url_key();
            let Some(limit) = remaining.get_mut(url_key.as_str()) else { continue };
            if *limit == 0 { continue; }
            *limit -= 1;
            let domain = library.try_avm2_domain();
            let domain_group = domain.map(|domain| {
                let next = domains.len() + 1;
                *domains.entry(domain.as_ptr()).or_insert(next)
            });
            let (loader_info_state, info) = match entry.loader_info {
                None => ("unobserved", None),
                Some(weak) => match weak.0.upgrade(mc).map(LoaderInfoObject) {
                    None => ("collected", None),
                    Some(info) if SwfMovie::ptr_eq(&info.loader_stream().movie(), &movie) => ("current", Some(info)),
                    Some(_) => ("reused-or-unloaded", None),
                },
            };
            let loader = info.and_then(LoaderInfoObject::loader);
            let loader_info_listeners = info.and_then(|info| retention_dispatch(info.into()))
                .map(|dispatch| dispatch.dispatch().retention_listeners().take(8)
                    .map(|(event, function)| retention_listener(mc, &event.to_utf8_lossy(), function)).collect())
                .unwrap_or_default();
            let stage_listeners = stage.as_ref().map(|dispatch| dispatch.retention_listeners().take(256)
                .filter(|&(_, function)| describes_movie(function, movie)).take(8)
                .map(|(event, function)| retention_listener(mc, &event.to_utf8_lossy(), function)).collect())
                .unwrap_or_default();
            let external_callbacks = callbacks.iter().filter(|&&(_, function)| describes_movie(function, movie)).take(8)
                .map(|&(name, function)| retention_listener(mc, name, function)).collect();
            snapshot.loader_retention.push(MovieLoaderRetention {
                instance_id: entry.instance_id,
                url_key, age_cycles, domain_group, loader_info_state,
                domain_id: domain.map(Avm2Domain::id),
                loader_class: loader.map(|loader| loader.instance_class().name().to_qualified_name(mc).to_utf8_lossy().into_owned()),
                loader_has_parent: loader.is_some_and(|loader| loader.display_object().parent().is_some()),
                active_load: info.is_some_and(|info| info.active_load().is_some()),
                loader_info_listeners, stage_listeners, external_callbacks,
            });
            if snapshot.loader_retention.len() == 32 { break; }
        }
    }

    /// Count current registrations without upgrading the weak movie handles.
    pub(crate) fn registered_movie_count(&self) -> usize { self.movie_libraries.entries.len() }

    /// Called immediately after a completed collection, before starting another
    /// mark pass. Inventory/cleanup must not resurrect weakly indexed movies.
    pub fn after_collection(
        &mut self,
        mc: &'gc Mutation<'gc>,
        completed_cycle: u64,
        stage_domain_movies: Option<&HashSet<usize>>,
    ) {
        let next = self.movie_libraries.order.get(self.gpu_cache_sweep.movie).copied();
        self.movie_libraries.after_collection(mc, completed_cycle, stage_domain_movies);
        if let Some(index) = next.and_then(|key| self.movie_libraries.order.iter().position(|candidate| *candidate == key)) {
            self.gpu_cache_sweep.movie = index;
        } else {
            self.gpu_cache_sweep.movie = 0;
            self.gpu_cache_sweep.character = 0;
            self.gpu_cache_sweep.movie_glyph = 0;
        }
    }

    pub fn library_for_movie(&self, movie: SwfMovie<'gc>) -> Option<Ref<'gc, MovieLibrary<'gc>>> {
        self.movie_libraries.get(movie)
    }

    pub fn library_for_movie_mut(&mut self, movie: SwfMovie<'gc>, mc: &Mutation<'gc>) -> RefMut<'gc, MovieLibrary<'gc>> {
        self.movie_libraries.get_or_insert_mut(movie, mc)
    }

    pub fn known_movies(&self, mc: &'gc Mutation<'gc>) -> impl Iterator<Item = SwfMovie<'gc>> + '_ {
        self.movie_libraries.known_movies(mc)
    }

    /// Returns the default Font implementations behind the built in names (ie `_sans`)
    pub fn default_font(
        &mut self,
        name: DefaultFont,
        is_bold: bool,
        is_italic: bool,
        ui: &dyn UiBackend,
        renderer: &mut dyn RenderBackend,
        gc_context: &Mutation<'gc>,
    ) -> Vec<Font<'gc>> {
        // Can't use entry api here as we want to use self for `load_device_font`.
        // Cache the value as this will be looked up a lot, and font lookup by name can be expensive if lots of fonts exist.
        if let Some(cache) = self.default_font_cache.get(&(name, is_bold, is_italic)) {
            return cache.clone();
        }

        let mut result = vec![];
        // First try to find any exactly matching fonts.
        for name in self.default_font_names.entry(name).or_default().clone() {
            let query = FontQuery::new(FontType::Device, name, is_bold, is_italic);
            if let Some(font) = self.get_or_load_exact_device_font(&query, ui, renderer, gc_context)
            {
                result.push(font);
                break; // TODO: Return multiple fonts when it's needed.
            }
        }

        // Nothing found, try a compatible font.
        if result.is_empty() {
            for name in self.default_font_names.entry(name).or_default().clone() {
                let query = FontQuery::new(FontType::Device, name, is_bold, is_italic);
                if let Some(font) = self.device_fonts.find(&query) {
                    result.push(font);
                    break; // TODO: Return multiple fonts when it's needed.
                }
            }
        }

        self.default_font_cache
            .insert((name, is_bold, is_italic), result.clone());
        result
    }

    /// Returns the device font exactly matching the requested options.
    fn get_or_load_exact_device_font(
        &mut self,
        query: &FontQuery,
        ui: &dyn UiBackend,
        renderer: &mut dyn RenderBackend,
        gc_context: &Mutation<'gc>,
    ) -> Option<Font<'gc>> {
        // If we have the exact matching font already, use that
        // TODO: We should instead ask each font if it matches a given name. Partial matches are allowed, and fonts may have any amount of names.
        if let Some(font) = self.device_fonts.get(query) {
            return Some(font);
        }

        // We don't have this font already. Did we ask for it before?
        let new_request = self.font_lookup_cache.insert(query.clone());
        if new_request {
            // First time asking for this font, see if our backend can provide anything relevant
            ui.load_device_font(query, &mut |definition| {
                self.register_device_font(gc_context, renderer, definition)
            });

            // Check again. A backend may or may not have provided some new fonts,
            // and they may or may not be relevant to the one we're asking for.
            if let Some(font) = self.device_fonts.get(query) {
                return Some(font);
            }

            let name = &query.name;
            let is_bold = query.is_bold;
            let is_italic = query.is_italic;
            warn!("Unknown device font \"{name}\" (bold: {is_bold}, italic: {is_italic})");
        }

        None
    }

    /// Returns the device font compatible with the requested options.
    pub fn get_or_load_device_font(
        &mut self,
        name: &str,
        is_bold: bool,
        is_italic: bool,
        ui: &dyn UiBackend,
        renderer: &mut dyn RenderBackend,
        gc_context: &Mutation<'gc>,
    ) -> Option<Font<'gc>> {
        let query = FontQuery::new(FontType::Device, name.to_owned(), is_bold, is_italic);

        // Try to find an exactly matching font.
        if let Some(font) = self.get_or_load_exact_device_font(&query, ui, renderer, gc_context) {
            return Some(font);
        }

        // Fallback: Try to find an existing font to re-use instead of giving up.
        self.device_fonts.find(&query)
    }

    fn sort_device_fonts(
        &mut self,
        query: &FontQuery,
        ui: &dyn UiBackend,
        renderer: &mut dyn RenderBackend,
        gc_context: &Mutation<'gc>,
    ) -> Vec<Font<'gc>> {
        // First, ask the backend to sort the fonts for us.
        let fonts = ui.sort_device_fonts(query, &mut |definition| {
            self.register_device_font(gc_context, renderer, definition)
        });

        let fonts: Vec<Font<'gc>> = fonts
            .iter()
            .filter_map(|font_query| self.device_fonts.get(font_query))
            .collect();

        if !fonts.is_empty() {
            return fonts;
        }

        // When the backend failed (or doesn't support sorting fonts), fall back
        // to loading one font only without sorting.
        let font = self.get_or_load_device_font(
            &query.name,
            query.is_bold,
            query.is_italic,
            ui,
            renderer,
            gc_context,
        );
        font.map(|font| vec![font]).unwrap_or_default()
    }

    pub fn get_or_sort_device_fonts(
        &mut self,
        name: &str,
        is_bold: bool,
        is_italic: bool,
        ui: &dyn UiBackend,
        renderer: &mut dyn RenderBackend,
        gc_context: &Mutation<'gc>,
    ) -> Vec<Font<'gc>> {
        // TODO We should be able to return a &Vec here, but (1) the borrow
        //   checker is too strict and doesn't allow if branching, and
        //   (2) there's no way to insert a value and get a reference to
        //   it at the same time.
        let query = FontQuery::new(FontType::Device, name.to_owned(), is_bold, is_italic);
        if let Some(fonts) = self.font_sort_cache.get(&query) {
            return fonts.clone();
        }

        let fonts = self.sort_device_fonts(&query, ui, renderer, gc_context);
        self.font_sort_cache.insert(query, fonts.clone());
        fonts
    }

    pub fn set_default_font(&mut self, font: DefaultFont, names: Vec<String>) {
        self.default_font_names.insert(font, names);
        self.default_font_cache.clear();
    }

    pub fn register_device_font(
        &mut self,
        gc_context: &Mutation<'gc>,
        renderer: &mut dyn RenderBackend,
        definition: FontDefinition<'_>,
    ) {
        match definition {
            FontDefinition::SwfTag(tag, encoding) => {
                let font =
                    Font::from_swf_tag(gc_context, renderer, tag, encoding, FontType::Device);
                let name = font.descriptor().name().to_owned();
                let is_bold = font.descriptor().bold();
                let is_italic = font.descriptor().italic();
                tracing::debug!(
                    "Loaded new device font \"{name}\" (bold: {is_bold}, italic: {is_italic}) from swf tag"
                );
                self.device_fonts.register(font);
            }
            FontDefinition::FontFile {
                name,
                is_bold,
                is_italic,
                data,
                index,
            } => {
                let descriptor = FontDescriptor::from_parts(&name, is_bold, is_italic);
                if let Ok(font) =
                    Font::from_font_file(gc_context, descriptor, data, index, FontType::Device)
                {
                    let name = font.descriptor().name().to_owned();
                    tracing::debug!(
                        "Loaded new device font \"{name}\" (bold: {is_bold}, italic: {is_italic}) from file"
                    );
                    self.device_fonts.register(font);
                } else {
                    warn!("Failed to load device font from file");
                }
            }
            FontDefinition::ExternalRenderer {
                name,
                is_bold,
                is_italic,
                font_renderer,
            } => {
                let descriptor = FontDescriptor::from_parts(&name, is_bold, is_italic);
                let font = Font::from_renderer(gc_context, descriptor, font_renderer);
                tracing::debug!(
                    "Loaded new externally rendered font \"{name}\" (bold: {is_bold}, italic: {is_italic})"
                );
                self.device_fonts.register(font);
            }
        }
        self.default_font_cache.clear();
    }

    /// Find a font by its name and parameters.
    pub fn get_embedded_font_by_name(
        &self,
        name: &str,
        font_type: FontType,
        is_bold: bool,
        is_italic: bool,
        movie: Option<SwfMovie<'gc>>,
    ) -> Option<Font<'gc>> {
        let query = FontQuery::new(font_type, name.to_owned(), is_bold, is_italic);
        if let Some(font) = self.global_fonts.find(&query) {
            return Some(font);
        }
        if let Some(movie) = movie
            && let Some(library) = self.library_for_movie(movie)
        {
            if let Some((_, font)) = library.character_by_export_name(&WString::from_utf8(name)) {
                // Exporting a font seems to override font lookup completely.
                return if let Character::Font(font) = font {
                    Some(font)
                } else {
                    None
                };
            }
            if let Some(font) = library.fonts.find(&query) {
                return Some(font);
            }
        }
        None
    }

    pub fn global_fonts(&self) -> Vec<Font<'gc>> {
        self.global_fonts.all()
    }

    pub fn register_global_font(&mut self, font: Font<'gc>) {
        self.global_fonts.register(font);
    }

    /// Get the AVM2 class registry.
    pub fn avm2_class_registry(&self) -> &Avm2ClassRegistry {
        &self.avm2_class_registry
    }

    /// Mutate the AVM2 class registry.
    pub fn avm2_class_registry_mut(&mut self) -> &mut Avm2ClassRegistry {
        &mut self.avm2_class_registry
    }

    /// Evicts cached font resources that haven't been used, across all device
    /// fonts. Meant to be called once per rendered frame.
    pub fn sweep_font_caches(&self) {
        for font in self.device_fonts.iter_all() {
            font.sweep_caches();
        }
    }
}

#[derive(Collect, Default)]
#[collect(no_drop)]
struct FontMap<'gc> {
    by_query: FnvHashMap<FontQuery, usize>,
    // Stable O(1) traversal for the cooperative sweep, even after a map resize.
    ordered: Vec<Font<'gc>>,
}

impl<'gc> FontMap<'gc> {
    pub fn register(&mut self, font: Font<'gc>) {
        self.register_with_descriptor(font, font.descriptor());
    }

    pub fn register_with_descriptor(&mut self, font: Font<'gc>, descriptor: &FontDescriptor) {
        let query = FontQuery::from_descriptor(font.font_type(), descriptor);
        self.by_query.entry(query).or_insert_with(|| {
            self.ordered.push(font);
            self.ordered.len() - 1
        });
    }

    pub fn get(&self, font_query: &FontQuery) -> Option<Font<'gc>> {
        self.by_query.get(font_query).map(|&i| self.ordered[i])
    }

    pub fn find(&self, font_query: &FontQuery) -> Option<Font<'gc>> {
        // The order here is specific, and tested in `tests/swfs/fonts/embed_matching/fallback_preferences`

        // Exact match
        if let Some(font) = self.get(font_query) {
            return Some(font);
        }

        let is_italic = font_query.is_italic;
        let is_bold = font_query.is_bold;

        let mut fallback_query = font_query.clone();
        if is_italic ^ is_bold {
            // If one is set (but not both), then try upgrading to bold italic...
            fallback_query.is_bold = true;
            fallback_query.is_italic = true;
            if let Some(font) = self.get(&fallback_query) {
                return Some(font);
            }

            // and then downgrading to regular
            fallback_query.is_bold = false;
            fallback_query.is_italic = false;
            if let Some(font) = self.get(&fallback_query) {
                return Some(font);
            }

            // and then finally whichever one we don't have set
            fallback_query.is_bold = !is_bold;
            fallback_query.is_italic = !is_italic;
            if let Some(font) = self.get(&fallback_query) {
                return Some(font);
            }
        } else {
            // We don't have an exact match and we were either looking for regular or bold-italic

            if is_italic && is_bold {
                // Do we have regular? (unless we already looked for it)
                fallback_query.is_bold = false;
                fallback_query.is_italic = false;
                if let Some(font) = self.get(&fallback_query) {
                    return Some(font);
                }
            }

            // Do we have bold?
            fallback_query.is_bold = true;
            fallback_query.is_italic = false;
            if let Some(font) = self.get(&fallback_query) {
                return Some(font);
            }

            // Do we have italic?
            fallback_query.is_bold = false;
            fallback_query.is_italic = true;
            if let Some(font) = self.get(&fallback_query) {
                return Some(font);
            }

            if !is_bold && !is_italic {
                // Do we have bold italic? (unless we already looked for it)
                fallback_query.is_bold = true;
                fallback_query.is_italic = true;
                if let Some(font) = self.get(&fallback_query) {
                    return Some(font);
                }
            }
        }

        None
    }

    pub fn all(&self) -> Vec<Font<'gc>> {
        self.iter_all().collect()
    }

    pub fn iter_all(&self) -> impl Iterator<Item = Font<'gc>> {
        self.by_query.values().map(|&i| self.ordered[i])
    }
}
