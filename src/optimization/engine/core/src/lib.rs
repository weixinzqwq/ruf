// This lint is helpful, but right now we have too many instances of it.
// TODO: Remove this once all instances are fixed.
#![allow(clippy::needless_pass_by_ref_mut)]
// This lint is good in theory, but in AVMs we often need to do `let x = args.get(0); let y = args.get(1);` etc.
// It'd make those much less readable and consistent.
#![allow(clippy::get_first)]

#[macro_use]
mod display_object;
pub use display_object::{StageAlign, StageDisplayState, StageScaleMode};

#[macro_use]
extern crate num_derive;

#[macro_use]
mod avm1;
mod avm2;
pub mod avm2_hot_cache;
pub use avm2::hot_method::{HotMethodStats, hot_method_stats};
pub(crate) mod aola_bitmap_gpu_cache;
pub use aola_bitmap_gpu_cache::{BitmapDataGpuCacheStats, bitmap_data_gpu_cache_stats};
pub use bitmap::bitmap_data::{BitmapDataCpuStats, bitmap_data_cpu_stats};
pub mod aola_h5_pet;
pub mod aola_memory;
pub mod aola_spine;
mod avm_rng;
mod binary_data;
pub mod bitmap;
mod character;
pub mod context;
pub mod context_menu;
mod drawing;
mod ecma_conversions;
pub mod events;
pub mod focus_tracker;
pub mod font;
mod frame_lifecycle;
pub mod frame_profile;
pub mod tick_profile;
pub mod fte;
mod html;
mod input;
mod library;
pub mod limits;
pub mod loader;
mod local_connection;
mod net_connection;
mod orphan_manager;
pub mod orphan_census;
pub mod pixel_bender;
mod player;
mod prelude;
pub mod socket;
pub mod socket_tap;
mod streams;
pub mod string;
mod system_properties;
pub mod tag_utils;
mod tessellation_cache;
pub mod timer;
mod types;
mod vminterface;

pub mod backend;
pub mod compatibility_rules;
pub mod config;
#[cfg(feature = "egui")]
pub mod debug_ui;
pub mod external;
pub mod i18n;
pub mod stub;

pub use context_menu::ContextMenuItem;
pub use events::PlayerEvent;
pub use indexmap;
pub use loader::LoadBehavior;
pub use player::{PerformanceStats, Player, PlayerBuilder, PlayerMode, PlayerRuntime, StaticCallstack};
pub use library::{MovieLoaderRetention, MovieRetentionListener};
pub use ruffle_common::duration::FloatDuration;
pub use ruffle_common::aoqi_work;
pub use ruffle_render::backend::ViewportDimensions;
pub use swf;
pub use swf::Color;
pub use ttf_parser;

/// The newest Flash Player version known to Ruffle.
pub const NEWEST_PLAYER_VERSION: u8 = 51;

/// The default Flash Player version that Ruffle will emulate.
pub const DEFAULT_PLAYER_VERSION: u8 = 32;

/// Path to the raw playerglobal ABC, for use as an `asc.jar` import library.
pub const PLAYERGLOBAL_ABC_PATH: &str = env!("RUFFLE_PLAYERGLOBAL_ABC_PATH");

#[cfg(test)]
mod stage3_worker_tests {
    #[test]
    fn stage3_resource_work_runs_outside_the_caller_thread() {
        let caller = std::thread::current().id();
        let worker = futures::executor::block_on(crate::aoqi_work::blocking(|| std::thread::current().id())).unwrap();
        assert_ne!(caller, worker);
    }
}

#[cfg(test)]
mod stage3_regressions;

pub mod pet_detail_profile;
pub mod pet_switch_frame;
pub mod goto_profile;
pub mod aola_panel_diagnostics;
pub mod wx_observer;
